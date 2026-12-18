use kdl::{KdlDocument, KdlEntry, KdlNode};

/// Supported CLI coding agents whose sessions can be restored via `--resume`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentKind {
    Claude,
    Agy,
}

impl AgentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Agy => "agy",
        }
    }
}

/// What happens after a restored agent pane exits.
/// - `Default`: bare command pane (`pane command="claude" { args "--resume" ... }`),
///   which shows Zellij's Press ENTER/ESC banner on exit (preserves legacy behavior).
/// - `Shell`: wrap in the user's shell (`pane command="<shell>" { args "-ic" "<agent> ...; exec <shell>" }`)
///   so exiting the agent drops cleanly into an interactive shell.
/// - `CloseOnExit`: add `close_on_exit true` on the agent pane so it closes automatically.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ExitBehavior {
    #[default]
    Default,
    Shell,
    CloseOnExit,
}

impl ExitBehavior {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "shell" | "shell-on-exit" | "shell_on_exit" => Self::Shell,
            "close" | "close-on-exit" | "close_on_exit" => Self::CloseOnExit,
            _ => Self::Default,
        }
    }
}

/// Per-pane enrichment outcome recorded in [`EnrichStats::panes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneStatus {
    Enriched,
    AlreadyPinned,
    MissingMarker,
}

impl PaneStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enriched => "enriched",
            Self::AlreadyPinned => "already_pinned",
            Self::MissingMarker => "missing_marker",
        }
    }
}

/// Per-pane detail captured during enrichment for post-snap reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnrichedPane {
    pub agent: AgentKind,
    pub cwd: String,
    pub session_id: Option<String>,
    pub status: PaneStatus,
}

/// Injected session-marker lookup (Claude-only, backwards-compatible): given an
/// absolute cwd, returns the Claude session UUID for that directory, or `None`
/// if no marker is present.
#[cfg_attr(not(test), allow(dead_code))]
pub type SessionResolver<'a> = dyn Fn(&str) -> Option<String> + 'a;

/// Injected multi-agent session-marker lookup: given an [`AgentKind`] and an
/// absolute cwd, returns the session/conversation UUID for that agent and
/// directory, or `None` if no marker is present.
/// In production (`main.rs`) this dispatches to `/tmp/claude-sessions` for
/// [`AgentKind::Claude`] and `/tmp/agy-sessions` for [`AgentKind::Agy`].
pub type AgentSessionResolver<'a> = dyn Fn(AgentKind, &str) -> Option<String> + 'a;

/// What `enrich_layout` / `enrich_layout_with_agents` did — a summary the caller
/// can surface to the user so a snapshot isn't just a silent "a file appeared".
/// Counts are over the *live* (non-template, interactive) agent panes only.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EnrichStats {
    /// Agent panes given a fresh `--resume <uuid>` this run.
    pub enriched: usize,
    /// Agent panes that already carried a resume/session flag (left as-is).
    pub already_pinned: usize,
    /// Agent panes whose session UUID could not be resolved (no marker / no cwd)
    /// — left bare, so they start a new chat on restore.
    pub missing_marker: usize,
    /// True if the KDL failed to parse and the raw layout was saved unchanged.
    pub parse_failed: bool,
    /// Detailed per-pane records for post-snap reporting.
    pub panes: Vec<EnrichedPane>,
}

/// Tunables for enrichment.
/// - `auto_enter`: drop `start_suspended` on pinned agent panes so they resume
///   without ENTER (see [`enrich_layout_with_agents`]).
/// - `claude_command`: the command **basename** treated as Claude. Defaults to
///   `"claude"`; override when the binary is renamed/symlinked (e.g. `claude-code`).
/// - `agy_command`: the command **basename** treated as Antigravity CLI (`agy`).
///   Defaults to `"agy"`.
///   Matched by basename only — a wrapper that runs an agent as an *argument*
///   (e.g. `npx claude`) is not detected.
/// - `exit_behavior`: controls what happens when a restored agent exits
///   (`Default`, `Shell`, or `CloseOnExit`).
/// - `shell`: shell binary/path used when `exit_behavior == ExitBehavior::Shell`
///   (defaults to `"bash"` if empty).
#[derive(Debug, Clone)]
pub struct EnrichConfig<'a> {
    pub auto_enter: bool,
    pub claude_command: &'a str,
    pub agy_command: &'a str,
    pub exit_behavior: ExitBehavior,
    pub shell: &'a str,
}

impl Default for EnrichConfig<'_> {
    fn default() -> Self {
        Self {
            auto_enter: false,
            claude_command: "claude",
            agy_command: "agy",
            exit_behavior: ExitBehavior::Default,
            shell: "bash",
        }
    }
}

/// Backwards-compatible convenience wrapper: enrich Claude panes with default
/// config (no auto-enter, command `claude`) and discard the stats. This is the
/// long-standing pure API the regression suite pins; the plugin calls
/// [`enrich_layout_with_agents`] directly.
#[cfg_attr(not(test), allow(dead_code))]
pub fn enrich_claude_panes(kdl: &str, resolve: &SessionResolver<'_>) -> String {
    enrich_layout(kdl, resolve, &EnrichConfig::default()).0
}

/// Backwards-compatible Claude-only layout enricher. Delegates to
/// [`enrich_layout_with_agents`] with `agy` matching disabled so callers using
/// a Claude-only [`SessionResolver`] see unchanged behavior and stats.
#[cfg_attr(not(test), allow(dead_code))]
pub fn enrich_layout(
    kdl: &str,
    resolve: &SessionResolver<'_>,
    cfg: &EnrichConfig<'_>,
) -> (String, EnrichStats) {
    let claude_only_cfg = EnrichConfig {
        auto_enter: cfg.auto_enter,
        claude_command: cfg.claude_command,
        agy_command: "",
        exit_behavior: cfg.exit_behavior,
        shell: cfg.shell,
    };
    enrich_layout_with_agents(
        kdl,
        &|agent, cwd| match agent {
            AgentKind::Claude => resolve(cwd),
            AgentKind::Agy => None,
        },
        &claude_only_cfg,
    )
}

/// Parse the dumped layout KDL, inject `args "--resume" "<uuid>"` into every
/// restorable interactive agent pane (`claude` or `agy`) whose session UUID can
/// be resolved via `resolve`, and return the re-serialized KDL plus an
/// [`EnrichStats`] summary. On any parse failure the original KDL is returned
/// unchanged (with `parse_failed = true`) so the snapshot is still saved (just
/// without enrichment).
///
/// When `cfg.auto_enter` is true, panes that end up with a resume id also have their
/// `start_suspended` child dropped, so `<agent> --resume …` launches automatically
/// on restore instead of waiting for ENTER. Only panes we recognize as an
/// interactive agent AND can pin get auto-launched — every other command pane
/// keeps the safe suspended default, so restore never auto-runs an arbitrary command.
pub fn enrich_layout_with_agents(
    kdl: &str,
    resolve: &AgentSessionResolver<'_>,
    cfg: &EnrichConfig<'_>,
) -> (String, EnrichStats) {
    // zellij dumps KDL v1 syntax (it uses the kdl v4 crate), so parse and
    // re-serialize as v1 — a v2 round-trip would produce a layout zellij can't read.
    let mut doc = match KdlDocument::parse_v1(kdl) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!(
                "[zellij-claude-restore] KDL parse failed, saving raw layout: {}",
                e
            );
            return (
                kdl.to_string(),
                EnrichStats {
                    parse_failed: true,
                    ..EnrichStats::default()
                },
            );
        }
    };
    let mut stats = EnrichStats::default();
    enrich_nodes(doc.nodes_mut(), None, false, cfg, resolve, &mut stats);
    doc.ensure_v1();
    (doc.to_string(), stats)
}

/// Names whose subtrees are *templates*, not captured session state. Panes inside
/// them describe what to spawn for a brand-new tab, so they must NOT be pinned to
/// a specific (old) session id.
pub(crate) fn is_template_node(name: &str) -> bool {
    matches!(
        name,
        "new_tab_template" | "tab_template" | "swap_tiled_layout" | "swap_floating_layout"
    )
}

/// Recursively walk the layout tree, enriching interactive agent panes that hold
/// live state. `inherited_base` is the nearest ancestor `cwd "…"` value, used to
/// resolve relative pane `cwd` properties to absolute paths.
pub(crate) fn enrich_nodes(
    nodes: &mut [KdlNode],
    inherited_base: Option<String>,
    in_template: bool,
    cfg: &EnrichConfig<'_>,
    resolve: &AgentSessionResolver<'_>,
    stats: &mut EnrichStats,
) {
    // A `cwd "…"` child node sets the base cwd for this scope (e.g. the top-level
    // `layout { cwd "/home/user" … }`). Pane `cwd` properties are relative to it.
    let scope_base = nodes
        .iter()
        .find(|n| n.name().value() == "cwd")
        .and_then(|n| n.entries().first())
        .and_then(|e| e.value().as_string())
        .map(|s| s.to_string())
        .or(inherited_base);

    for node in nodes.iter_mut() {
        let name = node.name().value().to_string();
        let entering_template = in_template || is_template_node(&name);

        if !entering_template
            && name == "pane"
            && !neutralize_snap_pane(node)
            && !neutralize_stdio_pane(node)
        {
            maybe_enrich_pane(node, scope_base.as_deref(), cfg, resolve, stats);
        }

        if let Some(children) = node.children_mut().as_mut() {
            enrich_nodes(
                children.nodes_mut(),
                scope_base.clone(),
                entering_template,
                cfg,
                resolve,
                stats,
            );
        }
    }
}

/// A pane that was running the `snap` command itself (`zellij pipe … --name save`,
/// optionally wrapped in `timeout`) gets captured verbatim by the dump and would
/// re-run the save on restore — hanging on the never-closed CLI pipe and
/// re-overwriting the snapshot mid-restore. Detect it and strip its `command`/`args`
/// so it restores as a plain shell pane (cwd/size/focus preserved). Returns true if
/// the pane was neutralized.
pub(crate) fn neutralize_snap_pane(node: &mut KdlNode) -> bool {
    let is_wrapper = node
        .entry("command")
        .and_then(|e| e.value().as_string())
        .map(|c| matches!(basename(c), "zellij" | "timeout"))
        .unwrap_or(false);
    if !is_wrapper {
        return false;
    }
    let args: Vec<String> = node
        .children()
        .and_then(|doc| doc.nodes().iter().find(|n| n.name().value() == "args"))
        .map(|n| {
            n.entries()
                .iter()
                .filter_map(|e| e.value().as_string().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let joined = args.join(" ");
    let is_snap = args.iter().any(|a| a == "save")
        && (joined.contains("pipe") || joined.contains("zellij-claude"));
    if !is_snap {
        return false;
    }
    strip_command_pane(node);
    true
}

/// Zellij determines a dumped pane's `command` by inspecting the pane's *current
/// foreground process*, not the command the user originally typed. A pane whose
/// real purpose is an interactive shell (`cd`, `ls`, `git status`, …) can get
/// captured mid-dump running a transient MCP/LSP subprocess an editor or agent
/// spawned in it — e.g. `npm exec figma-developer-mcp --stdio` or
/// `node …/typescript-language-server --stdio`. Such processes speak JSON-RPC over
/// stdio to one specific parent and can never be meaningfully resumed from a bare
/// terminal replay, so treat them like the snap pane: strip `command`/`args` back
/// to a plain shell. Detected by the literal `--stdio` arg — a flag specific to
/// this class of process; ordinary interactive commands don't take it. Returns
/// true if the pane was neutralized.
pub(crate) fn neutralize_stdio_pane(node: &mut KdlNode) -> bool {
    if node.entry("command").is_none() {
        return false;
    }
    let has_stdio_flag = node
        .children()
        .and_then(|doc| doc.nodes().iter().find(|n| n.name().value() == "args"))
        .map(|n| {
            n.entries()
                .iter()
                .any(|e| e.value().as_string() == Some("--stdio"))
        })
        .unwrap_or(false);
    if !has_stdio_flag {
        return false;
    }
    strip_command_pane(node);
    true
}

/// Drop `command` and every property/child that is only valid alongside a command
/// (zellij rejects e.g. `start_suspended` on a command-less pane), leaving the
/// pane's `cwd`/`size`/`focus` etc. intact so it restores as a plain shell.
fn strip_command_pane(node: &mut KdlNode) {
    node.entries_mut().retain(|e| {
        !matches!(
            e.name().map(|n| n.value()),
            Some("command") | Some("start_suspended") | Some("close_on_exit")
        )
    });
    if let Some(children) = node.children_mut().as_mut() {
        children.nodes_mut().retain(|n| {
            !matches!(
                n.name().value(),
                "args" | "start_suspended" | "close_on_exit"
            )
        });
    }
}

/// Subcommands of `agy` that do not run an interactive chat session and must
/// never receive `--resume` or have `start_suspended` dropped.
const AGY_NON_INTERACTIVE_SUBCOMMANDS: &[&str] = &[
    "acp",
    "agent",
    "agents",
    "agentview",
    "changelog",
    "conversations",
    "help",
    "install",
    "login",
    "logout",
    "mcp",
    "mic-serve",
    "models",
    "plugin",
    "plugins",
    "remote-control",
    "server",
    "update",
    "usage",
];

fn detect_agent(node: &KdlNode, cfg: &EnrichConfig<'_>) -> Option<AgentKind> {
    let cmd = node.entry("command")?.value().as_string()?;
    let base = basename(cmd);
    if !cfg.claude_command.is_empty() && base == cfg.claude_command {
        Some(AgentKind::Claude)
    } else if !cfg.agy_command.is_empty() && base == cfg.agy_command {
        Some(AgentKind::Agy)
    } else {
        None
    }
}

/// Returns true if an `agy` pane is running a non-interactive subcommand or
/// headless/print/hub flag (`-p`, `--print`, `--prompt`, `--hub`, or `=` forms).
pub(crate) fn is_non_interactive_agy(node: &KdlNode) -> bool {
    let args: Vec<&str> = node
        .children()
        .and_then(|doc| doc.nodes().iter().find(|n| n.name().value() == "args"))
        .map(|n| {
            n.entries()
                .iter()
                .filter_map(|e| e.value().as_string())
                .collect()
        })
        .unwrap_or_default();

    if args
        .first()
        .is_some_and(|first| AGY_NON_INTERACTIVE_SUBCOMMANDS.contains(first))
    {
        return true;
    }

    args.iter().any(|arg| {
        matches!(*arg, "-p" | "--print" | "--prompt" | "--hub")
            || arg.starts_with("-p=")
            || arg.starts_with("--print=")
            || arg.starts_with("--prompt=")
            || arg.starts_with("--hub=")
    })
}

fn maybe_enrich_pane(
    node: &mut KdlNode,
    base_cwd: Option<&str>,
    cfg: &EnrichConfig<'_>,
    resolve: &AgentSessionResolver<'_>,
    stats: &mut EnrichStats,
) {
    let pane_cwd = node.entry("cwd").and_then(|e| e.value().as_string());
    let resolved_cwd = resolve_cwd(pane_cwd, base_cwd);

    // Check if this pane is already a shell-wrapped agent pane from a previous
    // `ExitBehavior::Shell` snapshot (e.g. `bash -ic "agy --resume <uuid>; exec bash"`).
    // Preserve it without double-wrapping, count as already_pinned, and honor auto_enter.
    if let Some((agent, session_id)) = detect_shell_wrapped_agent(node, cfg) {
        stats.already_pinned += 1;
        stats.panes.push(EnrichedPane {
            agent,
            cwd: resolved_cwd.unwrap_or_default(),
            session_id,
            status: PaneStatus::AlreadyPinned,
        });
        if cfg.auto_enter {
            drop_start_suspended(node);
        }
        if cfg.exit_behavior == ExitBehavior::CloseOnExit {
            ensure_close_on_exit(node);
        }
        return;
    }

    let agent = match detect_agent(node, cfg) {
        Some(a) => a,
        None => return,
    };

    // Non-interactive `agy` invocations (subcommands like `server`/`acp`/
    // `conversations` or `-p`/`--print`/`--prompt`/`--hub`) are left untouched
    // and excluded from stats.
    if agent == AgentKind::Agy && is_non_interactive_agy(node) {
        return;
    }

    // Don't clobber a pane that already carries an explicit resume/session flag.
    // It's already resumable, so honor auto-enter and exit_behavior for it too.
    if pane_has_session_id(node) {
        let session_id = extract_pane_session_id(node);
        stats.already_pinned += 1;
        stats.panes.push(EnrichedPane {
            agent,
            cwd: resolved_cwd.unwrap_or_default(),
            session_id,
            status: PaneStatus::AlreadyPinned,
        });
        if cfg.auto_enter {
            drop_start_suspended(node);
        }
        apply_exit_behavior(node, cfg);
        return;
    }

    let full_cwd = match resolved_cwd {
        Some(cwd) => cwd,
        None => {
            stats.missing_marker += 1;
            stats.panes.push(EnrichedPane {
                agent,
                cwd: String::new(),
                session_id: None,
                status: PaneStatus::MissingMarker,
            });
            return;
        }
    };

    match resolve(agent, &full_cwd) {
        Some(uuid) => {
            inject_session_id(node, &uuid);
            stats.enriched += 1;
            stats.panes.push(EnrichedPane {
                agent,
                cwd: full_cwd,
                session_id: Some(uuid),
                status: PaneStatus::Enriched,
            });
            // Auto-launch on restore ONLY for panes we could actually pin — a bare
            // agent with start_suspended dropped would auto-start a *new* chat.
            if cfg.auto_enter {
                drop_start_suspended(node);
            }
            apply_exit_behavior(node, cfg);
        }
        None => {
            stats.missing_marker += 1;
            stats.panes.push(EnrichedPane {
                agent,
                cwd: full_cwd,
                session_id: None,
                status: PaneStatus::MissingMarker,
            });
        }
    }
}

fn apply_exit_behavior(node: &mut KdlNode, cfg: &EnrichConfig<'_>) {
    match cfg.exit_behavior {
        ExitBehavior::Default => {}
        ExitBehavior::Shell => wrap_pane_in_shell(node, cfg.shell),
        ExitBehavior::CloseOnExit => ensure_close_on_exit(node),
    }
}

/// Add `close_on_exit true` child node if not already set on the pane.
fn ensure_close_on_exit(node: &mut KdlNode) {
    let has_entry = node.entry("close_on_exit").is_some();
    let has_child = node.children().is_some_and(|doc| {
        doc.nodes()
            .iter()
            .any(|n| n.name().value() == "close_on_exit")
    });
    if !has_entry && !has_child {
        let mut child = KdlNode::new("close_on_exit");
        child.push(KdlEntry::new(true));
        node.ensure_children().nodes_mut().push(child);
    }
}

/// Wrap an agent command pane in the user's shell so exiting the agent drops
/// cleanly into an interactive shell instead of Zellij's Press ENTER/ESC banner:
/// `pane command="<shell>" { args "-ic" "<agent> <args...>; exec <shell>" }`.
fn wrap_pane_in_shell(node: &mut KdlNode, shell_cfg: &str) {
    let shell = if shell_cfg.trim().is_empty() {
        "bash"
    } else {
        shell_cfg.trim()
    };

    let orig_cmd = match node.entry("command").and_then(|e| e.value().as_string()) {
        Some(c) => c.to_string(),
        None => return,
    };

    let orig_args: Vec<String> = node
        .children()
        .and_then(|doc| doc.nodes().iter().find(|n| n.name().value() == "args"))
        .map(|n| {
            n.entries()
                .iter()
                .filter_map(|e| e.value().as_string().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let mut cmd_parts = Vec::with_capacity(1 + orig_args.len());
    cmd_parts.push(shell_quote(&orig_cmd));
    for arg in &orig_args {
        cmd_parts.push(shell_quote(arg));
    }
    let script = format!("{}; exec {}", cmd_parts.join(" "), shell_quote(shell));

    // Update the `command` property to the shell.
    if let Some(entry) = node
        .entries_mut()
        .iter_mut()
        .find(|e| e.name().map(|n| n.value()) == Some("command"))
    {
        *entry = KdlEntry::new_prop("command", shell.to_string());
    }

    // Replace (or insert) the `args` child node with `args "-ic" "<script>"`.
    let children = node.ensure_children();
    if let Some(args) = children
        .nodes_mut()
        .iter_mut()
        .find(|n| n.name().value() == "args")
    {
        args.entries_mut().clear();
        args.push(KdlEntry::new("-ic"));
        args.push(KdlEntry::new(script));
    } else {
        let mut args = KdlNode::new("args");
        args.push(KdlEntry::new("-ic"));
        args.push(KdlEntry::new(script));
        children.nodes_mut().push(args);
    }
}

/// Shell-quote a token safely for bash/zsh/sh/fish. Safe bare characters pass
/// through unquoted for readability; anything else is wrapped in single quotes.
pub(crate) fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'.' | b'/' | b'-' | b':' | b'@' | b'+' | b'=')
        })
    {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Recognize an already shell-wrapped agent pane (e.g. from a previous snap with
/// `ExitBehavior::Shell`): `command="bash"` (or `zsh`/`fish`/`sh`/configured shell)
/// with `args "-ic"` or `"-c"` whose command runs `<agent> ... --resume <uuid> ...`.
fn detect_shell_wrapped_agent(
    node: &KdlNode,
    cfg: &EnrichConfig<'_>,
) -> Option<(AgentKind, Option<String>)> {
    let cmd = node.entry("command")?.value().as_string()?;
    let cmd_base = basename(cmd);
    let cfg_shell_base = basename(cfg.shell.trim());
    let is_shell = matches!(cmd_base, "bash" | "zsh" | "fish" | "sh" | "dash" | "ksh")
        || (!cfg_shell_base.is_empty() && cmd_base == cfg_shell_base);
    if !is_shell {
        return None;
    }

    let args: Vec<&str> = node
        .children()?
        .nodes()
        .iter()
        .find(|n| n.name().value() == "args")?
        .entries()
        .iter()
        .filter_map(|e| e.value().as_string())
        .collect();

    // Find `-ic` or `-c` followed by the script string.
    let script = args
        .windows(2)
        .find(|w| matches!(w[0], "-ic" | "-c"))
        .map(|w| w[1])?;

    let tokens = tokenize_first_command(script);
    let first = tokens.first()?;
    let agent_base = basename(first);
    let agent = if !cfg.claude_command.is_empty() && agent_base == cfg.claude_command {
        AgentKind::Claude
    } else if !cfg.agy_command.is_empty() && agent_base == cfg.agy_command {
        AgentKind::Agy
    } else {
        return None;
    };

    let arg_refs: Vec<&str> = tokens[1..].iter().map(|s| s.as_str()).collect();
    if !args_have_session_flag(&arg_refs) {
        return None;
    }
    let session_id = extract_session_id_from_args(&arg_refs);
    Some((agent, session_id))
}

/// Tokenize the first command (up to `;`, `&&`, `||`) of a shell command string,
/// respecting single and double quotes.
fn tokenize_first_command(script: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = script.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '\\' => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ';' | '&' | '|' => break,
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn args_have_session_flag(args: &[&str]) -> bool {
    args.iter().any(|arg| {
        matches!(*arg, "--resume" | "--session-id" | "--conversation" | "-r")
            || arg.starts_with("--resume=")
            || arg.starts_with("--session-id=")
            || arg.starts_with("--conversation=")
            || arg.starts_with("-r=")
    })
}

fn extract_session_id_from_args(args: &[&str]) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if matches!(*arg, "--resume" | "--session-id" | "--conversation" | "-r") {
            return iter.next().map(|s| (*s).to_string());
        }
        for prefix in ["--resume=", "--session-id=", "--conversation=", "-r="] {
            if let Some(val) = arg.strip_prefix(prefix) {
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn extract_pane_session_id(node: &KdlNode) -> Option<String> {
    let args: Vec<&str> = node
        .children()?
        .nodes()
        .iter()
        .find(|n| n.name().value() == "args")?
        .entries()
        .iter()
        .filter_map(|e| e.value().as_string())
        .collect();
    extract_session_id_from_args(&args)
}

/// Format `.last-save.json` payload containing both backward-compatible top-level
/// counters and the detailed `panes` array.
#[cfg_attr(not(test), allow(dead_code))]
pub fn format_status_json(name: &str, stats: &EnrichStats, ok: bool) -> String {
    let mut panes_json = String::from("[");
    for (idx, p) in stats.panes.iter().enumerate() {
        if idx > 0 {
            panes_json.push(',');
        }
        let sid = match &p.session_id {
            Some(id) => format!("\"{}\"", json_escape(id)),
            None => "null".to_string(),
        };
        panes_json.push_str(&format!(
            "{{\"agent\":\"{}\",\"cwd\":\"{}\",\"session_id\":{},\"status\":\"{}\"}}",
            p.agent.as_str(),
            json_escape(&p.cwd),
            sid,
            p.status.as_str()
        ));
    }
    panes_json.push(']');
    format!(
        "{{\"ok\":{},\"name\":\"{}\",\"enriched\":{},\"already_pinned\":{},\"missing_marker\":{},\"parse_failed\":{},\"panes\":{}}}\n",
        ok,
        json_escape(name),
        stats.enriched,
        stats.already_pinned,
        stats.missing_marker,
        stats.parse_failed,
        panes_json
    )
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Drop the `start_suspended` child node so the pane's command runs immediately on
/// restore instead of waiting for ENTER. Applied only to panes we pin (see
/// `maybe_enrich_pane`), so restore never auto-runs an unrecognized command.
fn drop_start_suspended(node: &mut KdlNode) {
    if let Some(children) = node.children_mut().as_mut() {
        children
            .nodes_mut()
            .retain(|n| n.name().value() != "start_suspended");
    }
}

/// Resolve a pane's `cwd` property to an absolute path. Absolute values pass
/// through; relative values are joined onto the inherited base cwd; a pane with no
/// `cwd` inherits the base directly.
pub(crate) fn resolve_cwd(pane_cwd: Option<&str>, base_cwd: Option<&str>) -> Option<String> {
    match pane_cwd {
        Some(cwd) if cwd.starts_with('/') => Some(cwd.to_string()),
        Some(cwd) => base_cwd.map(|base| format!("{}/{}", base.trim_end_matches('/'), cwd)),
        None => base_cwd.map(|base| base.to_string()),
    }
}

pub(crate) fn pane_has_session_id(node: &KdlNode) -> bool {
    node.children()
        .map(|doc| {
            doc.nodes().iter().any(|n| {
                n.name().value() == "args"
                    && n.entries().iter().any(|e| {
                        e.value().as_string().is_some_and(|arg| {
                            matches!(arg, "--resume" | "--session-id" | "--conversation" | "-r")
                                || arg.starts_with("--resume=")
                                || arg.starts_with("--session-id=")
                                || arg.starts_with("--conversation=")
                                || arg.starts_with("-r=")
                        })
                    })
            })
        })
        .unwrap_or(false)
}

pub(crate) fn inject_session_id(node: &mut KdlNode, uuid: &str) {
    let children = node.ensure_children();
    if let Some(args) = children
        .nodes_mut()
        .iter_mut()
        .find(|n| n.name().value() == "args")
    {
        // Prepend so --resume leads any user-provided args.
        args.entries_mut()
            .insert(0, KdlEntry::new(uuid.to_string()));
        args.entries_mut().insert(0, KdlEntry::new("--resume"));
    } else {
        let mut args = KdlNode::new("args");
        args.push(KdlEntry::new("--resume"));
        args.push(KdlEntry::new(uuid.to_string()));
        children.nodes_mut().push(args);
    }
}

pub(crate) fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    // -------------------------------------------------------------------------
    // Placeholder UUID used across all fixtures (R-SEC-001: never a real session id)
    // -------------------------------------------------------------------------
    const UUID: &str = "00000000-0000-0000-0000-000000000000";
    const UUID2: &str = "11111111-1111-1111-1111-111111111111";

    // Resolver stubs
    fn resolver_some() -> impl Fn(&str) -> Option<String> {
        |_| Some(UUID.to_string())
    }
    fn resolver_none() -> impl Fn(&str) -> Option<String> {
        |_| None
    }

    // EnrichConfig with the given auto_enter and default commands ("claude", "agy").
    fn cfg(auto_enter: bool) -> EnrichConfig<'static> {
        EnrichConfig {
            auto_enter,
            ..EnrichConfig::default()
        }
    }

    // -------------------------------------------------------------------------
    // AC-tests-008: unparseable KDL → raw returned unchanged
    // -------------------------------------------------------------------------
    #[test]
    fn parse_failure_returns_raw_unchanged_ac_tests_008() {
        let bad = "this { is not valid kdl !!!";
        let result = enrich_claude_panes(bad, &resolver_none());
        assert_eq!(
            result, bad,
            "AC-tests-008: parse failure must return raw input"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-009: empty / whitespace-only input does not panic
    // -------------------------------------------------------------------------
    #[test]
    fn empty_input_no_panic_ac_tests_009() {
        // Empty KDL is valid v1 — parses to an empty document, serializes back to "".
        let result = enrich_claude_panes("", &resolver_none());
        assert_eq!(
            result, "",
            "AC-tests-009: empty input must round-trip to empty string"
        );
    }

    #[test]
    fn whitespace_only_input_no_panic_ac_tests_009() {
        // Whitespace-only is valid v1 (empty document with whitespace prefix).
        // ensure_v1() + to_string() returns the original document text unchanged
        // because there are no nodes to re-emit.
        let result = enrich_claude_panes("   \n\t  ", &resolver_none());
        assert_eq!(
            result, "   \n\t  ",
            "AC-tests-009: whitespace-only input must round-trip to the same whitespace"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-007: parity — representative claude-pane layout, resolver returns UUID.
    // Byte-identical comparison against the exact KDL v1 serialization (ADR-004).
    // Expected string derived from the fixture + the injection rule:
    //   inject_session_id prepends args "--resume" UUID as a child node; the KDL v1
    //   serializer escapes '/' in string values (\/), emits the injected args node
    //   without indentation (inserted at index 0 before the formatter runs), and
    //   terminates the args line with a semicolon.
    // -------------------------------------------------------------------------
    const PARITY_INPUT: &str = "layout {\n    cwd \"/home/user\"\n    pane command=\"claude\" {\n        start_suspended true\n    }\n}\n";
    const PARITY_EXPECTED: &str = "layout {\n    cwd \"\\/home\\/user\"\n    pane command=\"claude\" {\n        start_suspended true\nargs \"--resume\" \"00000000-0000-0000-0000-000000000000\";\n    }\n}\n";

    #[test]
    fn parity_claude_pane_enriched_with_resume_ac_tests_007() {
        // Minimal KDL v1 layout with one claude pane; resolver returns UUID.
        // PARITY_EXPECTED is the byte-identical output the KDL v1 serializer produces
        // after injecting args "--resume" UUID (BR-tests-002, AC-tests-007).
        let result = enrich_claude_panes(PARITY_INPUT, &resolver_some());
        assert_eq!(
            result, PARITY_EXPECTED,
            "AC-tests-007: enriched output must be byte-identical to PARITY_EXPECTED"
        );
        // Explicit negative: --session-id must NOT be used (AC-tests-006 / BR-tests-005)
        assert!(
            !result.contains("\"--session-id\""),
            "AC-tests-006: must use --resume not --session-id"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-007 (negative): resolver returns None → pane left bare (no args injected)
    // -------------------------------------------------------------------------
    #[test]
    fn parity_no_marker_pane_left_bare_ac_tests_007_neg() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="claude" {
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_none());
        assert!(
            !result.contains("\"--resume\""),
            "AC-tests-007(neg): no marker means no --resume injected"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-015: idempotent — applying enrichment twice is stable
    // -------------------------------------------------------------------------
    #[test]
    fn idempotent_double_enrichment_ac_tests_015() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="claude" {
        start_suspended true
    }
}
"#;
        let first = enrich_claude_panes(input, &resolver_some());
        let second = enrich_claude_panes(&first, &resolver_some());
        assert_eq!(first, second, "AC-tests-015: enrichment must be idempotent");
    }

    // -------------------------------------------------------------------------
    // AC-tests-010: snap-pane (timeout) has command, args, start_suspended, close_on_exit
    // child nodes ALL stripped — the Jun 29 regression
    // -------------------------------------------------------------------------
    #[test]
    fn snap_pane_timeout_all_children_stripped_ac_tests_010() {
        // Fixture: a pane running `timeout 3 zellij pipe --plugin … --name save -- snap`
        // with start_suspended and close_on_exit child nodes (as dumped by zellij)
        let input = r#"layout {
    pane command="timeout" {
        args "3" "zellij" "pipe" "--plugin" "file:/path/to/zellij-claude-restore.wasm" "--name" "save" "--" "snap"
        start_suspended true
        close_on_exit true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        // The snap pane should have no command, no args, no start_suspended, no close_on_exit
        assert!(
            !result.contains("command=\"timeout\""),
            "AC-tests-010: snap pane command must be stripped"
        );
        assert!(
            !result.contains("start_suspended"),
            "AC-tests-010: start_suspended child node must be stripped"
        );
        assert!(
            !result.contains("close_on_exit"),
            "AC-tests-010: close_on_exit child node must be stripped"
        );
        // No --resume injected into the neutralized snap pane
        assert!(
            !result.contains("\"--resume\""),
            "AC-tests-010: neutralized snap pane must not get --resume"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-011: snap-pane detected via `zellij` basename (not timeout)
    // -------------------------------------------------------------------------
    #[test]
    fn snap_pane_zellij_basename_neutralized_ac_tests_011() {
        let input = r#"layout {
    pane command="zellij" {
        args "pipe" "--plugin" "file:/path/zellij-claude-restore.wasm" "--name" "save" "--" "mysnap"
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            !result.contains("command=\"zellij\""),
            "AC-tests-011: snap pane with zellij basename must be neutralized"
        );
        assert!(
            !result.contains("start_suspended"),
            "AC-tests-011: start_suspended must be stripped from snap pane"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-012: non-snap zellij pane (no save args) is NOT neutralized
    // -------------------------------------------------------------------------
    #[test]
    fn non_snap_zellij_pane_left_intact_ac_tests_012() {
        // command="zellij" but args do NOT contain "save" + pipe
        let input = r#"layout {
    pane command="zellij" {
        args "attach" "mysession"
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        // command should be retained
        assert!(
            result.contains("command=\"zellij\""),
            "AC-tests-012: non-snap zellij pane must keep its command"
        );
        assert!(
            result.contains("start_suspended"),
            "AC-tests-012: non-snap zellij pane must keep start_suspended"
        );
    }

    // -------------------------------------------------------------------------
    // Stray MCP/LSP stdio pane neutralization — Jul 6 regression. Zellij captures
    // a dumped pane's `command` from its *current foreground process*, so a pane
    // whose real purpose is a plain interactive shell can be dumped mid-snapshot
    // running a transient `--stdio` subprocess spawned in it. Fixtures below are
    // the exact blocks from a real user snapshot (npm exec figma-developer-mcp,
    // node typescript-language-server).
    // -------------------------------------------------------------------------
    #[test]
    fn npm_exec_stdio_pane_neutralized_to_plain_shell() {
        let input = r#"layout {
    pane command="npm" cwd="portal" size="51%" {
        args "exec" "figma-developer-mcp" "--stdio"
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            !result.contains("command=\"npm\""),
            "stray npm --stdio pane must have its command stripped"
        );
        assert!(
            !result.contains("figma-developer-mcp"),
            "stray npm --stdio pane must have its args stripped"
        );
        assert!(
            !result.contains("start_suspended"),
            "stray npm --stdio pane must have start_suspended stripped (command-less panes reject it)"
        );
        assert!(
            result.contains("cwd=\"portal\""),
            "cwd/size must survive neutralization"
        );
    }

    #[test]
    fn node_language_server_stdio_pane_neutralized_to_plain_shell() {
        let input = r#"layout {
    pane command="node" cwd="kiro-sdlc-kit" {
        args "/home/thaivro/.local/share/mise/installs/node/24.15.0/bin/typescript-language-server" "--stdio"
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            !result.contains("command=\"node\""),
            "stray node --stdio pane must have its command stripped"
        );
        assert!(
            !result.contains("typescript-language-server"),
            "stray node --stdio pane must have its args stripped"
        );
    }

    #[test]
    fn command_pane_without_stdio_flag_is_untouched() {
        // Same shape, but no `--stdio` arg — a real, legitimately-restorable command
        // pane must NOT be neutralized just because it happens to be command="node".
        let input = r#"layout {
    pane command="node" cwd="api" {
        args "server.js"
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            result.contains("command=\"node\""),
            "a command pane with no --stdio flag must keep its command"
        );
        assert!(
            result.contains("start_suspended"),
            "a command pane with no --stdio flag must keep start_suspended"
        );
    }

    #[test]
    fn stray_stdio_pane_inside_template_is_left_alone() {
        // Template subtrees describe what to spawn for a brand-new tab — never
        // rewrite them, even if a pane inside looks like a stray stdio process.
        let input = r#"layout {
    new_tab_template {
        pane command="npm" {
            args "exec" "figma-developer-mcp" "--stdio"
            start_suspended true
        }
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            result.contains("command=\"npm\""),
            "stdio pane inside a template subtree must not be neutralized"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-013: pane with existing --resume is NOT double-injected
    // -------------------------------------------------------------------------
    #[test]
    fn existing_resume_not_double_injected_ac_tests_013() {
        let input = format!(
            r#"layout {{
    cwd "/home/user"
    pane command="claude" {{
        args "--resume" "{uuid}"
        start_suspended true
    }}
}}
"#,
            uuid = UUID
        );
        let result = enrich_claude_panes(&input, &resolver_some());
        // Count occurrences of "--resume" — should be exactly 1
        let count = result.matches("\"--resume\"").count();
        assert_eq!(
            count, 1,
            "AC-tests-013: --resume must appear exactly once, not doubled"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-014: pane with existing --session-id is left pinned (not enriched)
    // -------------------------------------------------------------------------
    #[test]
    fn existing_session_id_left_pinned_ac_tests_014() {
        let input = format!(
            r#"layout {{
    cwd "/home/user"
    pane command="claude" {{
        args "--session-id" "{uuid}"
        start_suspended true
    }}
}}
"#,
            uuid = UUID2
        );
        let result = enrich_claude_panes(&input, &resolver_some());
        // --session-id must still be there, no --resume prepended
        assert!(
            result.contains("\"--session-id\""),
            "AC-tests-014: --session-id must be preserved"
        );
        assert!(
            !result.contains("\"--resume\""),
            "AC-tests-014: no --resume should be injected into an already-pinned pane"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-016: claude pane INSIDE a template subtree is NOT enriched
    // -------------------------------------------------------------------------
    #[test]
    fn claude_pane_in_template_not_enriched_ac_tests_016() {
        let input = r#"layout {
    cwd "/home/user"
    new_tab_template {
        pane command="claude" {
            start_suspended true
        }
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            !result.contains("\"--resume\""),
            "AC-tests-016: claude pane inside new_tab_template must NOT be enriched"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-017: same pane OUTSIDE template IS enriched (contrast)
    // -------------------------------------------------------------------------
    #[test]
    fn claude_pane_outside_template_is_enriched_ac_tests_017() {
        let input = r#"layout {
    cwd "/home/user"
    tab {
        pane command="claude" {
            start_suspended true
        }
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            result.contains("\"--resume\""),
            "AC-tests-017: claude pane outside template must be enriched"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-016 extended: all four template node types are skipped
    // -------------------------------------------------------------------------
    #[test]
    fn all_template_node_types_skipped_ac_tests_016_extended() {
        for template_name in &[
            "new_tab_template",
            "tab_template",
            "swap_tiled_layout",
            "swap_floating_layout",
        ] {
            let input = format!(
                r#"layout {{
    cwd "/home/user"
    {template} {{
        pane command="claude" {{
            start_suspended true
        }}
    }}
}}
"#,
                template = template_name
            );
            let result = enrich_claude_panes(&input, &resolver_some());
            assert!(
                !result.contains("\"--resume\""),
                "AC-tests-016: claude pane inside {} must NOT be enriched",
                template_name
            );
        }
    }

    // -------------------------------------------------------------------------
    // AC-tests-018: relative cwd joined onto base (trailing slash trimmed)
    // -------------------------------------------------------------------------
    #[test]
    fn resolve_cwd_relative_joined_onto_base_ac_tests_018() {
        assert_eq!(
            resolve_cwd(Some("api"), Some("/home/u")),
            Some("/home/u/api".to_string()),
            "AC-tests-018: relative cwd must be joined onto base"
        );
        // trailing slash on base trimmed
        assert_eq!(
            resolve_cwd(Some("api"), Some("/home/u/")),
            Some("/home/u/api".to_string()),
            "AC-tests-018: trailing slash on base must be trimmed"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-019: absolute pane cwd passes through unchanged
    // -------------------------------------------------------------------------
    #[test]
    fn resolve_cwd_absolute_passes_through_ac_tests_019() {
        assert_eq!(
            resolve_cwd(Some("/srv/x"), Some("/home/u")),
            Some("/srv/x".to_string()),
            "AC-tests-019: absolute cwd must pass through unchanged"
        );
        assert_eq!(
            resolve_cwd(Some("/srv/x"), None),
            Some("/srv/x".to_string()),
            "AC-tests-019: absolute cwd passes through with no base"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-020: no pane cwd → inherits base
    // -------------------------------------------------------------------------
    #[test]
    fn resolve_cwd_no_pane_cwd_inherits_base_ac_tests_020() {
        assert_eq!(
            resolve_cwd(None, Some("/home/u")),
            Some("/home/u".to_string()),
            "AC-tests-020: no pane cwd must inherit base"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-021: no cwd and no base → None → pane left bare (no panic)
    // -------------------------------------------------------------------------
    #[test]
    fn resolve_cwd_none_none_returns_none_ac_tests_021() {
        assert_eq!(
            resolve_cwd(None, None),
            None,
            "AC-tests-021: no cwd + no base must return None"
        );
    }

    #[test]
    fn pane_no_cwd_no_base_left_bare_no_panic_ac_tests_021() {
        // No layout-level cwd, no pane-level cwd → pane left bare, no panic
        let input = r#"layout {
    pane command="claude" {
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        // No cwd at all → can't resolve → pane left without --resume
        assert!(
            !result.contains("\"--resume\""),
            "AC-tests-021: claude pane with no resolvable cwd must be left bare"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-022: inject_session_id prepends --resume preserving existing args
    // -------------------------------------------------------------------------
    #[test]
    fn inject_prepends_resume_preserving_existing_args_ac_tests_022() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="claude" {
        args "my-prompt"
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        // --resume and UUID must appear before "my-prompt"
        let resume_pos = result
            .find("\"--resume\"")
            .expect("--resume must be present");
        let prompt_pos = result
            .find("\"my-prompt\"")
            .expect("my-prompt must be present");
        assert!(
            resume_pos < prompt_pos,
            "AC-tests-022: --resume must be prepended before existing args"
        );
        assert!(
            result.contains(&format!("\"{}\"", UUID)),
            "AC-tests-022: UUID must be present"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-023: inject_session_id creates args block when none exists
    // -------------------------------------------------------------------------
    #[test]
    fn inject_creates_args_block_when_none_ac_tests_023() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="claude" {
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            result.contains("\"--resume\""),
            "AC-tests-023: args block must be created with --resume when none existed"
        );
        assert!(
            result.contains(&format!("\"{}\"", UUID)),
            "AC-tests-023: args block must contain the UUID"
        );
    }

    // -------------------------------------------------------------------------
    // AC-tests-024: basename on /usr/bin/claude → claude (matches); vim → not enriched
    // -------------------------------------------------------------------------
    #[test]
    fn basename_full_path_extracts_name_ac_tests_024() {
        assert_eq!(
            basename("/usr/bin/claude"),
            "claude",
            "AC-tests-024: basename must extract 'claude' from full path"
        );
        assert_eq!(
            basename("claude"),
            "claude",
            "AC-tests-024: bare name passes through"
        );
        assert_eq!(
            basename("/usr/bin/vim"),
            "vim",
            "AC-tests-024: basename extracts vim correctly"
        );
    }

    #[test]
    fn path_qualified_claude_is_enriched_ac_tests_024() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="/usr/bin/claude" {
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            result.contains("\"--resume\""),
            "AC-tests-024: /usr/bin/claude must be enriched (basename matches)"
        );
    }

    #[test]
    fn vim_pane_not_enriched_ac_tests_024() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="vim" {
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver_some());
        assert!(
            !result.contains("\"--resume\""),
            "AC-tests-024: vim pane must NOT be enriched"
        );
    }

    // -------------------------------------------------------------------------
    // is_template_node unit tests (AC-tests-016/017)
    // -------------------------------------------------------------------------
    #[test]
    fn is_template_node_recognizes_all_four_ac_tests_016() {
        assert!(
            is_template_node("new_tab_template"),
            "AC-tests-016: new_tab_template is a template"
        );
        assert!(
            is_template_node("tab_template"),
            "AC-tests-016: tab_template is a template"
        );
        assert!(
            is_template_node("swap_tiled_layout"),
            "AC-tests-016: swap_tiled_layout is a template"
        );
        assert!(
            is_template_node("swap_floating_layout"),
            "AC-tests-016: swap_floating_layout is a template"
        );
        assert!(
            !is_template_node("tab"),
            "AC-tests-017: tab is NOT a template"
        );
        assert!(
            !is_template_node("pane"),
            "AC-tests-017: pane is NOT a template"
        );
        assert!(
            !is_template_node("layout"),
            "AC-tests-017: layout is NOT a template"
        );
    }

    // -------------------------------------------------------------------------
    // pane_has_session_id unit tests (AC-tests-013/014)
    // -------------------------------------------------------------------------
    #[test]
    fn pane_has_session_id_detects_resume_ac_tests_013() {
        // Build a node with --resume in args
        let kdl = format!(
            r#"pane command="claude" {{
    args "--resume" "{uuid}"
}}"#,
            uuid = UUID
        );
        let doc = KdlDocument::parse_v1(&kdl).unwrap();
        let node = &doc.nodes()[0];
        assert!(
            pane_has_session_id(node),
            "AC-tests-013: --resume must be detected as pinned"
        );
    }

    #[test]
    fn pane_has_session_id_detects_session_id_ac_tests_014() {
        let kdl = format!(
            r#"pane command="claude" {{
    args "--session-id" "{uuid}"
}}"#,
            uuid = UUID
        );
        let doc = KdlDocument::parse_v1(&kdl).unwrap();
        let node = &doc.nodes()[0];
        assert!(
            pane_has_session_id(node),
            "AC-tests-014: --session-id must be detected as pinned"
        );
    }

    #[test]
    fn pane_has_session_id_returns_false_for_plain_args_ac_tests_013() {
        let kdl = r#"pane command="claude" {
    args "my-prompt"
}"#;
        let doc = KdlDocument::parse_v1(kdl).unwrap();
        let node = &doc.nodes()[0];
        assert!(
            !pane_has_session_id(node),
            "plain args must not be detected as pinned"
        );
    }

    // -------------------------------------------------------------------------
    // neutralize_snap_pane unit tests (AC-tests-010/011/012)
    // -------------------------------------------------------------------------
    #[test]
    fn neutralize_snap_pane_strips_all_child_nodes_ac_tests_010() {
        let kdl = r#"pane command="timeout" {
    args "3" "zellij" "pipe" "--name" "save" "--" "snap"
    start_suspended true
    close_on_exit true
}"#;
        let mut doc = KdlDocument::parse_v1(kdl).unwrap();
        let node = &mut doc.nodes_mut()[0];
        let neutralized = neutralize_snap_pane(node);
        assert!(neutralized, "AC-tests-010: snap pane must be neutralized");
        // command entry must be gone
        assert!(
            node.entry("command").is_none(),
            "AC-tests-010: command entry must be stripped"
        );
        // no start_suspended or close_on_exit or args children
        if let Some(children) = node.children() {
            for child in children.nodes() {
                let cn = child.name().value();
                assert!(
                    !matches!(cn, "start_suspended" | "close_on_exit" | "args"),
                    "AC-tests-010: child node '{}' must be stripped",
                    cn
                );
            }
        }
    }

    #[test]
    fn neutralize_snap_pane_returns_false_for_non_snap_ac_tests_012() {
        // A zellij pane but without save args
        let kdl = r#"pane command="zellij" {
    args "attach" "mysession"
    start_suspended true
}"#;
        let mut doc = KdlDocument::parse_v1(kdl).unwrap();
        let node = &mut doc.nodes_mut()[0];
        let neutralized = neutralize_snap_pane(node);
        assert!(
            !neutralized,
            "AC-tests-012: non-snap pane must NOT be neutralized"
        );
        // command must still be there
        assert!(
            node.entry("command").is_some(),
            "AC-tests-012: command must be preserved"
        );
    }

    #[test]
    fn neutralize_snap_pane_returns_false_for_claude_pane_ac_tests_012() {
        let kdl = format!(
            r#"pane command="claude" {{
    args "--resume" "{uuid}"
    start_suspended true
}}"#,
            uuid = UUID
        );
        let mut doc = KdlDocument::parse_v1(&kdl).unwrap();
        let node = &mut doc.nodes_mut()[0];
        let neutralized = neutralize_snap_pane(node);
        assert!(
            !neutralized,
            "AC-tests-012: claude pane must NOT be neutralized"
        );
    }

    // -------------------------------------------------------------------------
    // Regression: cwd resolution in full enrichment pipeline (integration of
    // resolve_cwd + inject through enrich_claude_panes) — covers the relative-cwd
    // join case end-to-end (BR-tests-008: relative-vs-absolute cwd resolution)
    // -------------------------------------------------------------------------
    #[test]
    fn relative_cwd_resolved_and_enriched_br_tests_008() {
        // Resolver tracks what cwd it was called with so we can assert the join
        use std::cell::RefCell;
        let called_with: RefCell<Vec<String>> = RefCell::new(vec![]);
        let resolver = |cwd: &str| -> Option<String> {
            called_with.borrow_mut().push(cwd.to_string());
            Some(UUID.to_string())
        };

        let input = r#"layout {
    cwd "/home/user"
    pane command="claude" cwd="projects" {
        start_suspended true
    }
}
"#;
        let result = enrich_claude_panes(input, &resolver);
        let calls = called_with.borrow();
        assert_eq!(
            calls.as_slice(),
            ["/home/user/projects"],
            "BR-tests-008: resolver must be called with the joined absolute cwd"
        );
        assert!(
            result.contains("\"--resume\""),
            "BR-tests-008: enrichment must inject --resume"
        );
    }

    #[test]
    fn absolute_cwd_passthrough_enriched_br_tests_008() {
        use std::cell::RefCell;
        let called_with: RefCell<Vec<String>> = RefCell::new(vec![]);
        let resolver = |cwd: &str| -> Option<String> {
            called_with.borrow_mut().push(cwd.to_string());
            Some(UUID.to_string())
        };

        let input = r#"layout {
    cwd "/home/user"
    pane command="claude" cwd="/srv/api" {
        start_suspended true
    }
}
"#;
        let _result = enrich_claude_panes(input, &resolver);
        let calls = called_with.borrow();
        assert_eq!(
            calls.as_slice(),
            ["/srv/api"],
            "BR-tests-008: absolute cwd must pass through to resolver unchanged"
        );
    }

    // =========================================================================
    // enrich_layout: auto-enter flag + EnrichStats (v0.2 features)
    // =========================================================================

    const CLAUDE_LAYOUT: &str = "layout {\n    cwd \"/home/user\"\n    pane command=\"claude\" {\n        start_suspended true\n    }\n}\n";

    #[test]
    fn auto_enter_off_preserves_start_suspended() {
        // Default/back-compat behavior: with auto_enter=false the enriched claude
        // pane keeps `start_suspended`, so it waits for ENTER on restore.
        let (result, _stats) = enrich_layout(CLAUDE_LAYOUT, &resolver_some(), &cfg(false));
        assert!(
            result.contains("--resume"),
            "auto_enter=false must still inject --resume"
        );
        assert!(
            result.contains("start_suspended"),
            "auto_enter=false must preserve start_suspended"
        );
    }

    #[test]
    fn auto_enter_on_drops_start_suspended_on_enriched_pane() {
        // With auto_enter=true a pane we pin loses `start_suspended`, so
        // `claude --resume …` launches automatically on restore.
        let (result, stats) = enrich_layout(CLAUDE_LAYOUT, &resolver_some(), &cfg(true));
        assert!(
            result.contains("--resume"),
            "auto_enter=true must inject --resume"
        );
        assert!(
            !result.contains("start_suspended"),
            "auto_enter=true must drop start_suspended on the enriched pane"
        );
        assert_eq!(stats.enriched, 1, "one claude pane enriched");
    }

    #[test]
    fn auto_enter_on_leaves_unresolved_pane_suspended() {
        // Safety guarantee: a claude pane we CAN'T pin (no marker) keeps
        // start_suspended even with auto_enter=true — otherwise a bare `claude`
        // would auto-start a NEW chat on restore.
        let (result, stats) = enrich_layout(CLAUDE_LAYOUT, &resolver_none(), &cfg(true));
        assert!(!result.contains("--resume"), "no marker → no --resume");
        assert!(
            result.contains("start_suspended"),
            "auto_enter must NOT drop start_suspended on an unpinned pane"
        );
        assert_eq!(stats.missing_marker, 1, "one claude pane had no marker");
        assert_eq!(stats.enriched, 0);
    }

    #[test]
    fn auto_enter_does_not_touch_non_claude_command_panes() {
        // A non-claude command pane must keep start_suspended regardless of
        // auto_enter — we never auto-run arbitrary commands on restore.
        let input = "layout {\n    cwd \"/home/user\"\n    pane command=\"vim\" {\n        start_suspended true\n    }\n    pane command=\"claude\" {\n        start_suspended true\n    }\n}\n";
        let (result, stats) = enrich_layout(input, &resolver_some(), &cfg(true));
        assert!(
            result.contains("command=\"vim\""),
            "vim pane must still be present"
        );
        // The vim pane's start_suspended must survive; only the claude one is dropped.
        let suspended_count = result.matches("start_suspended").count();
        assert_eq!(
            suspended_count, 1,
            "only the vim pane keeps start_suspended (claude's is dropped)"
        );
        assert_eq!(stats.enriched, 1, "only the claude pane is enriched");
    }

    #[test]
    fn stats_count_already_pinned() {
        // A pane already carrying --resume is counted as already_pinned, not enriched.
        let input = "layout {\n    cwd \"/home/user\"\n    pane command=\"claude\" {\n        args \"--resume\" \"deadbeef\"\n        start_suspended true\n    }\n}\n";
        let (_result, stats) = enrich_layout(input, &resolver_some(), &cfg(false));
        assert_eq!(stats.already_pinned, 1);
        assert_eq!(stats.enriched, 0);
    }

    #[test]
    fn stats_parse_failed_flag_set_on_bad_kdl() {
        let (result, stats) = enrich_layout("not { valid kdl !!!", &resolver_some(), &cfg(true));
        assert!(stats.parse_failed, "parse_failed must be set on bad KDL");
        assert_eq!(
            result, "not { valid kdl !!!",
            "raw input returned unchanged"
        );
        assert_eq!(stats.enriched, 0);
    }

    #[test]
    fn auto_enter_on_pins_and_launches_already_pinned_pane() {
        // An already-pinned pane also gets start_suspended dropped under auto_enter,
        // so re-snapping a resumable layout keeps it auto-launching.
        let input = "layout {\n    cwd \"/home/user\"\n    pane command=\"claude\" {\n        args \"--resume\" \"deadbeef\"\n        start_suspended true\n    }\n}\n";
        let (result, stats) = enrich_layout(input, &resolver_some(), &cfg(true));
        assert!(
            !result.contains("start_suspended"),
            "auto_enter must drop start_suspended on an already-pinned pane too"
        );
        assert_eq!(stats.already_pinned, 1);
    }

    #[test]
    fn custom_claude_command_is_enriched() {
        // A renamed/symlinked binary (e.g. claude-code) is enriched when configured.
        let input = "layout {\n    cwd \"/home/user\"\n    pane command=\"claude-code\" {\n        start_suspended true\n    }\n}\n";
        let cfg = EnrichConfig {
            auto_enter: false,
            claude_command: "claude-code",
            ..EnrichConfig::default()
        };
        let (result, stats) = enrich_layout(input, &resolver_some(), &cfg);
        assert!(
            result.contains("--resume"),
            "configured command basename must be enriched"
        );
        assert_eq!(stats.enriched, 1);
    }

    #[test]
    fn default_command_ignores_renamed_binary() {
        // With the default config, a renamed binary is NOT treated as claude.
        let input = "layout {\n    cwd \"/home/user\"\n    pane command=\"claude-code\" {\n        start_suspended true\n    }\n}\n";
        let (result, stats) = enrich_layout(input, &resolver_some(), &EnrichConfig::default());
        assert!(
            !result.contains("--resume"),
            "default command 'claude' must not match 'claude-code'"
        );
        assert_eq!(stats.enriched, 0);
    }

    #[test]
    fn custom_command_absolute_path_matches_by_basename() {
        // Basename match still applies to the configured command.
        let input = "layout {\n    cwd \"/home/user\"\n    pane command=\"/opt/bin/claude-code\" {\n        start_suspended true\n    }\n}\n";
        let cfg = EnrichConfig {
            auto_enter: true,
            claude_command: "claude-code",
            ..EnrichConfig::default()
        };
        let (result, stats) = enrich_layout(input, &resolver_some(), &cfg);
        assert!(result.contains("--resume"));
        assert!(
            !result.contains("start_suspended"),
            "auto_enter applies to the configured command too"
        );
        assert_eq!(stats.enriched, 1);
    }

    // =========================================================================
    // Multi-agent (agy + claude) enrichment tests (AC-001, AC-002, AC-003)
    // =========================================================================

    const AGY_UUID: &str = "22222222-2222-2222-2222-222222222222";

    fn agent_resolver_both() -> impl Fn(AgentKind, &str) -> Option<String> {
        |agent, _cwd| match agent {
            AgentKind::Claude => Some(UUID.to_string()),
            AgentKind::Agy => Some(AGY_UUID.to_string()),
        }
    }

    #[test]
    fn test_ac_001_mixed_claude_and_agy_same_cwd_no_collision() {
        let input = r#"layout {
    cwd "/home/user/project"
    pane command="claude" {
        start_suspended true
    }
    pane command="agy" {
        start_suspended true
    }
    pane command="vim" {
        start_suspended true
    }
}
"#;
        let (result, stats) = enrich_layout_with_agents(input, &agent_resolver_both(), &cfg(true));
        assert_eq!(stats.enriched, 2);
        assert_eq!(stats.already_pinned, 0);
        assert_eq!(stats.missing_marker, 0);
        assert!(!stats.parse_failed);

        let doc = KdlDocument::parse_v1(&result).expect("output must be valid KDL v1");
        let layout = doc.nodes().first().unwrap().children().unwrap();
        let panes: Vec<&KdlNode> = layout
            .nodes()
            .iter()
            .filter(|n| n.name().value() == "pane")
            .collect();
        assert_eq!(panes.len(), 3);

        // claude pane gets claude UUID and drops start_suspended
        let claude_args: Vec<&str> = panes[0]
            .children()
            .unwrap()
            .nodes()
            .iter()
            .find(|n| n.name().value() == "args")
            .unwrap()
            .entries()
            .iter()
            .filter_map(|e| e.value().as_string())
            .collect();
        assert_eq!(claude_args, vec!["--resume", UUID]);
        assert!(
            panes[0]
                .children()
                .unwrap()
                .nodes()
                .iter()
                .all(|n| n.name().value() != "start_suspended")
        );

        // agy pane gets agy UUID (different namespace) and drops start_suspended
        let agy_args: Vec<&str> = panes[1]
            .children()
            .unwrap()
            .nodes()
            .iter()
            .find(|n| n.name().value() == "args")
            .unwrap()
            .entries()
            .iter()
            .filter_map(|e| e.value().as_string())
            .collect();
        assert_eq!(agy_args, vec!["--resume", AGY_UUID]);
        assert!(
            panes[1]
                .children()
                .unwrap()
                .nodes()
                .iter()
                .all(|n| n.name().value() != "start_suspended")
        );

        // vim pane keeps start_suspended and is untouched
        assert!(
            panes[2]
                .children()
                .unwrap()
                .nodes()
                .iter()
                .any(|n| n.name().value() == "start_suspended")
        );
    }

    #[test]
    fn test_ac_001_agy_missing_marker_keeps_start_suspended() {
        let input = r#"layout {
    cwd "/home/user/project"
    pane command="agy" {
        start_suspended true
    }
}
"#;
        let resolver = |agent: AgentKind, _cwd: &str| match agent {
            AgentKind::Claude => Some(UUID.to_string()),
            AgentKind::Agy => None,
        };
        let (result, stats) = enrich_layout_with_agents(input, &resolver, &cfg(true));
        assert_eq!(stats.enriched, 0);
        assert_eq!(stats.missing_marker, 1);
        assert!(!result.contains("--resume"));
        assert!(
            result.contains("start_suspended"),
            "AC-001: unpinned agy pane must keep start_suspended even under auto_enter"
        );
    }

    #[test]
    fn test_ac_001_agy_in_template_not_enriched() {
        for template_name in &[
            "new_tab_template",
            "tab_template",
            "swap_tiled_layout",
            "swap_floating_layout",
        ] {
            let input = format!(
                r#"layout {{
    cwd "/home/user"
    {template} {{
        pane command="agy" {{
            start_suspended true
        }}
    }}
}}
"#,
                template = template_name
            );
            let (result, stats) =
                enrich_layout_with_agents(&input, &agent_resolver_both(), &cfg(true));
            assert!(
                !result.contains("--resume"),
                "AC-001: agy pane inside {} must not be enriched",
                template_name
            );
            assert_eq!(stats.enriched, 0);
            assert_eq!(stats.missing_marker, 0);
        }
    }

    #[test]
    fn test_ac_001_agy_relative_cwd_and_idempotent() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="agy" cwd="app" {
        start_suspended true
    }
}
"#;
        let resolver = |agent: AgentKind, cwd: &str| {
            if agent == AgentKind::Agy && cwd == "/home/user/app" {
                Some(AGY_UUID.to_string())
            } else {
                None
            }
        };
        let (first, stats1) = enrich_layout_with_agents(input, &resolver, &cfg(false));
        assert_eq!(stats1.enriched, 1);
        assert!(first.contains(AGY_UUID));

        let (second, stats2) = enrich_layout_with_agents(&first, &resolver, &cfg(false));
        assert_eq!(first, second, "AC-001: agy enrichment must be idempotent");
        assert_eq!(stats2.already_pinned, 1);
        assert_eq!(stats2.enriched, 0);
    }

    #[test]
    fn test_ac_002_agy_already_pinned_all_flag_forms() {
        let cases = [
            r#"args "--resume" "existing-id""#,
            r#"args "--conversation" "existing-id""#,
            r#"args "-r" "existing-id""#,
            r#"args "--resume=existing-id""#,
            r#"args "--conversation=existing-id""#,
            r#"args "-r=existing-id""#,
        ];
        for args_line in &cases {
            let input = format!(
                r#"layout {{
    cwd "/home/user"
    pane command="agy" {{
        {args}
        start_suspended true
    }}
}}
"#,
                args = args_line
            );
            let (result, stats) =
                enrich_layout_with_agents(&input, &agent_resolver_both(), &cfg(true));
            assert_eq!(
                stats.already_pinned, 1,
                "AC-002: {} must be counted as already_pinned",
                args_line
            );
            assert_eq!(
                stats.enriched, 0,
                "AC-002: {} must not be double-injected",
                args_line
            );
            assert!(
                !result.contains(AGY_UUID),
                "AC-002: {} must not inject marker UUID",
                args_line
            );
            assert!(
                !result.contains("start_suspended"),
                "AC-002: auto_enter must drop start_suspended on already-pinned agy pane ({})",
                args_line
            );
        }
    }

    #[test]
    fn test_ac_002_agy_non_interactive_subcommands_skipped() {
        let subcommands = [
            "acp",
            "agent",
            "agents",
            "agentview",
            "changelog",
            "conversations",
            "help",
            "install",
            "login",
            "logout",
            "mcp",
            "mic-serve",
            "models",
            "plugin",
            "plugins",
            "remote-control",
            "server",
            "update",
            "usage",
        ];
        for sub in &subcommands {
            let input = format!(
                r#"layout {{
    cwd "/home/user"
    pane command="agy" {{
        args "{sub}"
        start_suspended true
    }}
}}
"#,
                sub = sub
            );
            let (result, stats) =
                enrich_layout_with_agents(&input, &agent_resolver_both(), &cfg(true));
            assert_eq!(
                stats,
                EnrichStats::default(),
                "AC-002: non-interactive subcommand '{}' must not be counted in stats",
                sub
            );
            assert!(
                !result.contains("--resume"),
                "AC-002: non-interactive subcommand '{}' must not receive --resume",
                sub
            );
            assert!(
                result.contains("start_suspended"),
                "AC-002: non-interactive subcommand '{}' must keep start_suspended",
                sub
            );
        }
    }

    #[test]
    fn test_ac_002_agy_print_and_hub_flags_skipped() {
        let flag_cases = [
            r#"args "-p" "summarize""#,
            r#"args "--print" "summarize""#,
            r#"args "--prompt" "summarize""#,
            r#"args "--hub""#,
            r#"args "-p=summarize""#,
            r#"args "--print=summarize""#,
            r#"args "--prompt=summarize""#,
            r#"args "--hub=true""#,
        ];
        for args_line in &flag_cases {
            let input = format!(
                r#"layout {{
    cwd "/home/user"
    pane command="agy" {{
        {args}
        start_suspended true
    }}
}}
"#,
                args = args_line
            );
            let (result, stats) =
                enrich_layout_with_agents(&input, &agent_resolver_both(), &cfg(true));
            assert_eq!(
                stats,
                EnrichStats::default(),
                "AC-002: {} must not be counted in stats",
                args_line
            );
            assert!(
                !result.contains("--resume"),
                "AC-002: {} must not receive --resume",
                args_line
            );
            assert!(
                result.contains("start_suspended"),
                "AC-002: {} must keep start_suspended",
                args_line
            );
        }
    }

    #[test]
    fn test_ac_003_custom_agy_command_and_backwards_compat() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="/opt/bin/agy-dev" {
        start_suspended true
    }
}
"#;
        // Default config ignores agy-dev
        let (default_res, default_stats) =
            enrich_layout_with_agents(input, &agent_resolver_both(), &EnrichConfig::default());
        assert_eq!(default_stats.enriched, 0);
        assert!(!default_res.contains("--resume"));

        // Custom agy_command matches basename
        let custom_cfg = EnrichConfig {
            auto_enter: true,
            agy_command: "agy-dev",
            ..EnrichConfig::default()
        };
        let (custom_res, custom_stats) =
            enrich_layout_with_agents(input, &agent_resolver_both(), &custom_cfg);
        assert_eq!(custom_stats.enriched, 1);
        assert!(custom_res.contains(AGY_UUID));
        assert!(!custom_res.contains("start_suspended"));

        // Backwards-compatible enrich_layout (Claude-only) ignores agy panes completely
        let agy_layout = r#"layout {
    cwd "/home/user"
    pane command="agy" {
        start_suspended true
    }
}
"#;
        let (compat_res, compat_stats) =
            enrich_layout(agy_layout, &resolver_some(), &EnrichConfig::default());
        assert_eq!(compat_stats, EnrichStats::default());
        assert!(!compat_res.contains("--resume"));
    }

    // -------------------------------------------------------------------------
    // AC-UI-002 & AC-UI-003: ExitBehavior (Shell / CloseOnExit), 2nd-snap
    // idempotency on wrapped panes, extra args quoting, and EnrichStats.panes
    // -------------------------------------------------------------------------
    #[test]
    fn test_ac_ui_002_exit_behavior_parse() {
        assert_eq!(ExitBehavior::parse("shell"), ExitBehavior::Shell);
        assert_eq!(ExitBehavior::parse("SHELL"), ExitBehavior::Shell);
        assert_eq!(ExitBehavior::parse("shell-on-exit"), ExitBehavior::Shell);
        assert_eq!(ExitBehavior::parse("close"), ExitBehavior::CloseOnExit);
        assert_eq!(
            ExitBehavior::parse("close-on-exit"),
            ExitBehavior::CloseOnExit
        );
        assert_eq!(
            ExitBehavior::parse("close_on_exit"),
            ExitBehavior::CloseOnExit
        );
        assert_eq!(ExitBehavior::parse("default"), ExitBehavior::Default);
        assert_eq!(ExitBehavior::parse("keep-banner"), ExitBehavior::Default);
        assert_eq!(ExitBehavior::parse("unknown"), ExitBehavior::Default);
    }

    #[test]
    fn test_ac_ui_002_shell_exit_behavior_wraps_agent_panes_and_quotes_args() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="agy" cwd="project-a" {
        start_suspended true
    }
    pane command="/usr/local/bin/claude" cwd="project-b" {
        args "--model" "sonnet 4" "--system-prompt" "don't panic"
        start_suspended true
    }
    pane command="vim" cwd="project-a" {
        start_suspended true
    }
}
"#;
        let shell_cfg = EnrichConfig {
            auto_enter: true,
            exit_behavior: ExitBehavior::Shell,
            shell: "/bin/zsh",
            ..EnrichConfig::default()
        };
        let (result, stats) =
            enrich_layout_with_agents(input, &agent_resolver_both(), &shell_cfg);

        assert_eq!(stats.enriched, 2);
        assert_eq!(stats.already_pinned, 0);
        assert_eq!(stats.missing_marker, 0);
        assert!(
            result.contains(r#"command="/bin/zsh""#),
            "enriched panes must be wrapped in configured shell:\n{}",
            result
        );
        assert!(
            result.contains(&format!(
                r#"args "-ic" "agy --resume {}; exec /bin/zsh""#,
                AGY_UUID
            )),
            "agy pane must be shell-wrapped with exec:\n{}",
            result
        );
        assert!(
            result.contains(&format!(
                r#"args "-ic" "/usr/local/bin/claude --resume {} --model 'sonnet 4' --system-prompt 'don'\\''t panic'; exec /bin/zsh""#,
                UUID
            )),
            "extra args with spaces and single quotes must be safely quoted:\n{}",
            result
        );
        // Non-agent pane (vim) must remain untouched with start_suspended
        assert!(result.contains(r#"command="vim""#));
        assert!(result.contains("start_suspended"));
        // Output must still be valid KDL v1
        assert!(KdlDocument::parse_v1(&result).is_ok());

        // Empty shell string defaults to "bash"
        let empty_shell_cfg = EnrichConfig {
            auto_enter: true,
            exit_behavior: ExitBehavior::Shell,
            shell: "",
            ..EnrichConfig::default()
        };
        let (bash_res, _) =
            enrich_layout_with_agents(input, &agent_resolver_both(), &empty_shell_cfg);
        assert!(bash_res.contains(r#"command="bash""#));
        assert!(bash_res.contains("; exec bash"));
    }

    #[test]
    fn test_ac_ui_002_second_snap_idempotency_on_shell_wrapped_panes() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="agy" cwd="project-a" {
        start_suspended true
    }
    pane command="claude" cwd="project-b" {
        args "--model" "opus"
        start_suspended true
    }
}
"#;
        let shell_cfg = EnrichConfig {
            auto_enter: true,
            exit_behavior: ExitBehavior::Shell,
            shell: "fish",
            ..EnrichConfig::default()
        };
        let (first_snap, first_stats) =
            enrich_layout_with_agents(input, &agent_resolver_both(), &shell_cfg);
        assert_eq!(first_stats.enriched, 2);

        // Simulate Zellij dumping the restored layout with start_suspended true added back
        let dumped_again = first_snap.replace(
            r#"; exec fish""#,
            "; exec fish\"\n        start_suspended true",
        );
        let (second_snap, second_stats) =
            enrich_layout_with_agents(&dumped_again, &agent_resolver_both(), &shell_cfg);

        assert_eq!(second_stats.enriched, 0);
        assert_eq!(second_stats.already_pinned, 2);
        assert_eq!(second_stats.missing_marker, 0);
        assert_eq!(second_stats.panes.len(), 2);
        assert_eq!(second_stats.panes[0].agent, AgentKind::Agy);
        assert_eq!(second_stats.panes[0].cwd, "/home/user/project-a");
        assert_eq!(
            second_stats.panes[0].session_id.as_deref(),
            Some(AGY_UUID)
        );
        assert_eq!(second_stats.panes[0].status, PaneStatus::AlreadyPinned);
        assert_eq!(second_stats.panes[1].agent, AgentKind::Claude);
        assert_eq!(second_stats.panes[1].cwd, "/home/user/project-b");
        assert_eq!(
            second_stats.panes[1].session_id.as_deref(),
            Some(UUID)
        );
        assert_eq!(second_stats.panes[1].status, PaneStatus::AlreadyPinned);

        // Must NOT double-wrap (`fish -ic "fish -ic ..."`)
        assert!(
            !second_snap.contains("fish -ic"),
            "must not double-wrap shell-wrapped pane:\n{}",
            second_snap
        );
        // Must honor auto_enter by dropping start_suspended
        assert!(
            !second_snap.contains("start_suspended"),
            "auto_enter must drop start_suspended on shell-wrapped pane:\n{}",
            second_snap
        );
    }

    #[test]
    fn test_ac_ui_002_close_on_exit_behavior() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="agy" cwd="project-a" {
        start_suspended true
    }
    pane command="claude" cwd="project-b" {
        args "--resume" "already-1111"
        start_suspended true
    }
    pane command="claude" cwd="no-marker-dir" {
        start_suspended true
    }
}
"#;
        let close_cfg = EnrichConfig {
            auto_enter: true,
            exit_behavior: ExitBehavior::CloseOnExit,
            ..EnrichConfig::default()
        };
        let resolver = |agent: AgentKind, cwd: &str| match (agent, cwd) {
            (AgentKind::Agy, "/home/user/project-a") => Some(AGY_UUID.to_string()),
            _ => None,
        };
        let (result, stats) = enrich_layout_with_agents(input, &resolver, &close_cfg);

        assert_eq!(stats.enriched, 1);
        assert_eq!(stats.already_pinned, 1);
        assert_eq!(stats.missing_marker, 1);
        // Enriched and already-pinned panes get `close_on_exit true` (2 occurrences)
        assert_eq!(
            result.matches("close_on_exit true").count(),
            2,
            "enriched and already-pinned panes must get close_on_exit true:\n{}",
            result
        );
        assert!(KdlDocument::parse_v1(&result).is_ok());
    }

    #[test]
    fn test_ac_ui_003_enrich_stats_panes_and_status_json() {
        let input = r#"layout {
    cwd "/home/user"
    pane command="agy" cwd="proj-a" {
        start_suspended true
    }
    pane command="claude" cwd="proj-b" {
        args "--resume" "pinned-9999-aaaa"
        start_suspended true
    }
    pane command="claude" cwd="proj-missing" {
        start_suspended true
    }
}
"#;
        let resolver = |agent: AgentKind, cwd: &str| match (agent, cwd) {
            (AgentKind::Agy, "/home/user/proj-a") => Some(AGY_UUID.to_string()),
            _ => None,
        };
        let (_, stats) = enrich_layout_with_agents(input, &resolver, &cfg(true));
        assert_eq!(stats.enriched, 1);
        assert_eq!(stats.already_pinned, 1);
        assert_eq!(stats.missing_marker, 1);
        assert_eq!(stats.panes.len(), 3);

        assert_eq!(
            stats.panes[0],
            EnrichedPane {
                agent: AgentKind::Agy,
                cwd: "/home/user/proj-a".to_string(),
                session_id: Some(AGY_UUID.to_string()),
                status: PaneStatus::Enriched,
            }
        );
        assert_eq!(
            stats.panes[1],
            EnrichedPane {
                agent: AgentKind::Claude,
                cwd: "/home/user/proj-b".to_string(),
                session_id: Some("pinned-9999-aaaa".to_string()),
                status: PaneStatus::AlreadyPinned,
            }
        );
        assert_eq!(
            stats.panes[2],
            EnrichedPane {
                agent: AgentKind::Claude,
                cwd: "/home/user/proj-missing".to_string(),
                session_id: None,
                status: PaneStatus::MissingMarker,
            }
        );

        let json = format_status_json("work-snap", &stats, true);
        assert!(json.contains(r#""ok":true"#));
        assert!(json.contains(r#""name":"work-snap""#));
        assert!(json.contains(r#""enriched":1"#));
        assert!(json.contains(r#""already_pinned":1"#));
        assert!(json.contains(r#""missing_marker":1"#));
        assert!(json.contains(r#""parse_failed":false"#));
        assert!(json.contains(r#""panes":["#));
        assert!(json.contains(r#""agent":"agy""#));
        assert!(json.contains(r#""cwd":"/home/user/proj-a""#));
        assert!(json.contains(r#""session_id":null"#));
        assert!(json.contains(r#""status":"missing_marker""#));
    }
}
