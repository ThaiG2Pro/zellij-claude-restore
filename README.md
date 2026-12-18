# zellij-claude-restore

[![CI](https://github.com/ThaiG2Pro/zellij-claude-restore/actions/workflows/ci.yml/badge.svg)](https://github.com/ThaiG2Pro/zellij-claude-restore/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
![Zellij 0.44.2](https://img.shields.io/badge/Zellij-0.44.2-blue)

Save a named **Zellij workspace snapshot** that captures the layout **plus the Claude Code
and Antigravity CLI (`agy`) chat sessions running in each pane** — so `zellij --layout <name>`
after a reboot brings back the exact panes *and* resumes the exact conversations.

> Think of it as the **Zellij counterpart to [`tmux-assistant-resurrect`](https://github.com/timvw/tmux-assistant-resurrect)**:
> same idea (a `SessionStart` hook records each session id; restore re-runs `claude --resume`),
> but built for Zellij — it enriches Zellij's own layout KDL instead of bolting a sidecar onto
> tmux-resurrect. See [Prior art](#prior-art).

```console
$ snap my-workspace
✓ saved snapshot: my-workspace
  • agy     ~/my-project/zellij-claude-restore  (5b860dac…)
  • claude  ~/my-project/api-server             (a1b2c3d4…)
→ Restore: snap-restore my-workspace

# ... reboot ...

$ snap-restore my-workspace     # panes restored; claude & agy chats resume automatically
```

> A short recorded demo can be produced with [`docs/record-demo.sh`](docs/record-demo.sh).

## The problem it solves

Zellij's resurrection replays each pane's command from `/proc/<pid>/cmdline`. A bare `claude`
(no session flag in its argv) therefore starts a **brand-new chat** on restore — your previous
conversation is lost. argv is immutable after `execve()`, so the running session ID can't be
recovered from the process afterward.

`zellij-claude-restore` fixes this by enriching the saved layout: for every pane running `claude`
it injects `args "--resume" "<session-uuid>"`, looked up from a per-cwd marker that a Claude
`SessionStart` hook writes. On restore each pane runs `claude --resume <uuid>` and re-opens the
right conversation.

## How it works

```
 Claude / agy session hooks          zellij-claude-restore.wasm (on `snap`)
 ──────────────────────────          ──────────────────────────────────────
 writes /tmp/zellij-<uid>/           dump layout KDL ─► for each `claude` / `agy` pane,
   claude-sessions/<cwd>.session ──► look up its agent's cwd marker ─► inject
   agy-sessions/<cwd>.session        args "--resume" "<uuid>" ─► save snapshot
```

- **`snap <name>`** triggers the plugin over `zellij pipe`, which dumps the current layout,
  enriches every interactive `claude` and `agy` pane, and writes `~/.config/zellij/layouts/<name>.kdl`.
- **`zellij --layout <name>`** restores it; each pinned agent pane resumes its conversation.

## Requirements

- **Zellij `0.44.x`** — plugin ABI is version-pinned (`zellij-tile = "=0.44.2"`). A prebuilt
  `.wasm` only works on a matching zellij; otherwise build from source against your version.
- **Claude Code** (with `SessionStart` hooks) and/or **Antigravity CLI (`agy`)** (with `SessionStart` + `PreInvocation` hooks).
- `python3` (for the hook), and `rustup` + `wasm32-wasip1` target *if* building from source.

## Install

```bash
git clone https://github.com/ThaiG2Pro/zellij-claude-restore.git zellij-claude-restore
cd zellij-claude-restore
./install.sh
```

`install.sh` is **hybrid**: it builds from source when `cargo` + the `wasm32-wasip1` target are
available, otherwise downloads a prebuilt release. Force either path:

```bash
ZCS_MODE=build ./install.sh                  # always compile locally
ZCS_REPO=user/zellij-claude-restore ZCS_MODE=download ./install.sh   # fetch a release .wasm
```

It will:
1. Install the plugin to `~/.config/zellij/plugins/zellij-claude-restore.wasm`
2. Pre-grant the plugin's permissions in `~/.cache/zellij/permissions.kdl`
3. Source the `snap` helpers for fish / bash / zsh
4. Copy the Claude hook to `~/.claude/hooks/` and the `agy` hook to `~/.gemini/config/hooks/`

### Manual steps (by design)

The installer never edits your `~/.claude/settings.json` or `~/.gemini/config/hooks.json`.

**1. Claude Code — register the hook in `~/.claude/settings.json`** (merge into `.hooks.SessionStart`, keeping any existing hooks):

```json
{
  "hooks": {
    "SessionStart": [
      { "hooks": [ { "type": "command",
          "command": "python3 /home/<you>/.claude/hooks/zellij-claude-session-marker.py" } ] }
    ]
  }
}
```

Verify: start a fresh `claude` somewhere, then check
`ls /tmp/zellij-$(id -u)/claude-sessions/` for a marker file.

**2. Antigravity CLI (`agy`) — register BOTH `SessionStart` and `PreInvocation` in `~/.gemini/config/hooks.json`** (merge into `.hooks`, keeping any existing hooks):

```json
{
  "hooks": {
    "SessionStart": [
      {
        "type": "command",
        "command": "python3 /home/<you>/.gemini/config/hooks/zellij-agy-session-marker.py"
      }
    ],
    "PreInvocation": [
      {
        "type": "command",
        "command": "python3 /home/<you>/.gemini/config/hooks/zellij-agy-session-marker.py"
      }
    ]
  }
}
```

Verify: start or resume `agy` somewhere, then check
`ls /tmp/zellij-$(id -u)/agy-sessions/` for a marker file.

**3. Open a new shell** (or re-`source` your rc) so `snap` is on your PATH.

## Usage

```bash
snap my-workspace                  # save the current Zellij + Claude/agy layout
snap --manual my-workspace         # restore panes suspended (wait for ENTER)
snap --close-on-exit my-workspace  # close agent panes automatically on exit
snap --keep-banner my-workspace    # keep Zellij's Press ENTER/ESC banner on exit
snap-restore my-workspace          # restore into fixed session 'my-workspace' (with conflict checks)
snap-restore                       # interactive snapshot picker (fzf or numbered menu)
snap-list                          # list snapshots — name · date · resumable panes
snap-doctor                        # verify plugin, permissions, hooks, markers & sessions
snap-rm my-workspace               # delete a snapshot (accepts multiple names)
snap-clean                         # delete ALL snapshots (prompts; -f to skip)
```

`snap` prints a per-pane summary of what it captured and how to restore it:

```
✓ saved snapshot: my-workspace
  • agy     ~/my-project/zellij-claude-restore  (5b860dac…)
  • claude  ~/my-project/api-server             (a1b2c3d4…)
→ Restore: snap-restore my-workspace
```

**Safe restore (`snap-restore`).** `snap-restore [<name>]` restores into a fixed-name session
(`zellij -s <name> --layout <name>`), automatically cleans up `EXITED` sessions of the same name,
prompts `[A] Attach / [K] Kill & restore / [N] Cancel` if the session is already running, and warns
before launching if another running `claude`/`agy` process already holds one of the snapshot's
session UUIDs. Run `snap-restore` with no arguments to pick a snapshot interactively via `fzf`
(with tab/pane/cwd preview) or a numbered shell menu fallback.

**Agent exit behavior (`--shell-on-exit` default).** By default, `snap` wraps resumed agent panes in
your shell (`<agent> --resume <uuid>; exec $SHELL`) so exiting Claude or `agy` drops cleanly into an
interactive shell instead of Zellij's `Press ENTER/ESC` banner. Override per-snapshot with
`--close-on-exit` or `--keep-banner`, or globally via `ZCS_EXIT_BEHAVIOR=shell|close|default`.

**Auto-enter (default).** On restore, panes running `claude` or `agy` that `snap` could pin
resume **automatically** — no keypress. Only recognized-and-pinned interactive agent panes
auto-launch; every other command pane (and non-interactive `agy` subcommands/flags like
`agy server`, `agy mcp`, `agy -p …`) keeps Zellij's safe suspended default
(`Press ENTER to run: …`), so restore never auto-runs an arbitrary command. Prefer
the old behavior? Use `snap --manual <name>` (or set `ZCS_NO_AUTO_ENTER=1`) and each
agent pane waits for ENTER too.

**One-key floating prompt.** Bind `Ctrl y` to launch `~/.config/zellij/plugins/snap-prompt.sh` in a
small floating pane that asks `Snapshot name [quicksnap]: `, defaults to `quicksnap` on Enter, prints
the report, and auto-closes — see [`layouts/keybind.kdl.example`](layouts/keybind.kdl.example) (also
includes a silent `MessagePlugin` preset on `Ctrl Alt y`).

**Diagnostics (`snap-doctor`).** Run `snap-doctor` any time to check your `.wasm` plugin, Zellij
`permissions.kdl`, Claude and `agy` hook files/registrations, active marker counts, and Zellij sessions.

**Renamed / symlinked binaries?** By default commands whose basename is `claude` or `agy`
are enriched. Override with `ZCS_CLAUDE_CMD=claude-code` and/or `ZCS_AGY_CMD=agy-dev`
(or, for the resident-plugin layout, `claude_command "claude-code"` / `agy_command "agy-dev"`
in the plugin block — see [`layouts/default.kdl.example`](layouts/default.kdl.example)).
A wrapper that runs an agent as an *argument* (`npx claude`) is not detected.

## Notes & limitations

- **One pane per agent per cwd.** Markers are namespaced per agent (`claude-sessions/` and
  `agy-sessions/`), so a `claude` pane and an `agy` pane can safely share the same cwd without
  colliding. Two panes of the *same* agent in the same cwd still share one marker — use distinct cwds.
- **`--resume`, not `--session-id`.** `claude --session-id <uuid>` only *assigns* an ID to a new
  session and errors if the UUID already exists; `--resume` is the flag that re-opens it.
- **Redeploying the plugin?** Zellij caches the compiled `.wasm` per session and won't pick up a
  rebuild until you purge the cache and start a fresh session — see `CLAUDE.md`.
- `snap` from a *separate* pane than your claude panes; the snap pane is auto-neutralized to a
  plain shell on restore.

## Prior art

Persisting AI-assistant sessions across a multiplexer restart isn't a new idea — but the existing
tools target **tmux** or **cmux**, not Zellij:

- [**tmux-assistant-resurrect**](https://github.com/timvw/tmux-assistant-resurrect) — the closest
  relative. Hooks tmux-resurrect's save/restore and rebuilds `claude --resume` (also OpenCode, Codex,
  Pi, Grok) from a `SessionStart` hook + a JSON sidecar. tmux only.
- [**tmux-claude-resurrect**](https://github.com/mikedyan/tmux-claude-resurrect) — resumes Claude into
  the matching tmux window by name. tmux only.
- [**cmux-session-manager**](https://github.com/ericblue/cmux-session-manager) — snapshot/restore cmux
  workspaces with Claude resumption. cmux only.

The Zellij plugins that mention Claude do something *different*:
[zellaude](https://github.com/ishefi/zellaude) and
[claude-code-zellij-status](https://github.com/thoo/claude-code-zellij-status) are status-bar/activity
indicators, and [zellij-claude](https://github.com/UrosNikolic/zellij-claude) switches between
*live* sessions — none restore conversations across a restart.

`zellij-claude-restore` fills that gap for Zellij, and does it *natively*: it enriches Zellij's own
layout KDL (so restore is just `zellij --layout <name>`) rather than wrapping an external
save/restore engine. The convergent design with tmux-assistant-resurrect — a `SessionStart` hook plus
`--resume` — is a good sign the approach is sound. (Upstream, Claude Code
[issue #34829](https://github.com/anthropics/claude-code/issues/34829) tracks the still-open request
to expose the session id for exactly this use case.)

## Building manually

```bash
cargo build --release --target wasm32-wasip1
# artifact: target/wasm32-wasip1/release/zellij-claude-restore.wasm
cp target/wasm32-wasip1/release/zellij-claude-restore.wasm ~/.config/zellij/plugins/
```

This is a **binary** crate (not a cdylib) — Zellij's loader needs the WASM `_start` export that
only a binary target emits. See `CLAUDE.md` for the full build/architecture notes and `HANDOFF.md`
(Vietnamese) for the design rationale.
