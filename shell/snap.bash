# zellij-claude-restore shell helpers (bash).
#
# Install: source this file from ~/.bashrc, e.g.
#     echo 'source /path/to/zellij-claude-restore/shell/snap.bash' >> ~/.bashrc
# (install.sh does this for you.)
#
# Override $ZCS_PLUGIN if you deploy the plugin somewhere else.

: "${ZCS_PLUGIN:=$HOME/.config/zellij/plugins/zellij-claude-restore.wasm}"

# Save a Zellij + Claude/agy workspace snapshot.
# Usage: snap [--manual|-m] [--shell-on-exit|--close-on-exit|--keep-banner] <name>
#   --manual / -m   : restore agent panes suspended (wait for ENTER) instead of
#                     auto-launching them. Also enabled by setting $ZCS_NO_AUTO_ENTER.
#   --shell-on-exit : drop into an interactive shell when a restored agent exits (default).
#   --close-on-exit : close the pane automatically when a restored agent exits.
#   --keep-banner   : keep Zellij's default Press ENTER/ESC banner on exit.
#   Env: ZCS_EXIT_BEHAVIOR=shell|close|default (default: shell).
snap() {
    local manual=""
    local exit_behavior="${ZCS_EXIT_BEHAVIOR:-shell}"
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --manual|-m)
                manual=1
                shift
                ;;
            --shell-on-exit)
                exit_behavior="shell"
                shift
                ;;
            --close-on-exit)
                exit_behavior="close"
                shift
                ;;
            --keep-banner)
                exit_behavior="default"
                shift
                ;;
            --)
                shift
                break
                ;;
            -*)
                echo "Usage: snap [--manual] [--shell-on-exit|--close-on-exit|--keep-banner] <name>"
                return 1
                ;;
            *)
                break
                ;;
        esac
    done
    if [ "$#" -eq 0 ]; then
        echo "Usage: snap [--manual] [--shell-on-exit|--close-on-exit|--keep-banner] <name>"
        return 1
    fi
    local name="$1"
    if [ ! -f "$ZCS_PLUGIN" ]; then
        echo "✗ plugin not found at $ZCS_PLUGIN — build it and deploy there (or set \$ZCS_PLUGIN)"
        return 1
    fi

    # Collect key=value pairs into a single comma-separated --args value.
    local kv=""
    if [ -n "$manual" ] || [ -n "${ZCS_NO_AUTO_ENTER:-}" ]; then
        kv="auto_enter=false"
    fi
    if [ -n "$exit_behavior" ]; then
        kv="${kv:+$kv,}exit_behavior=$exit_behavior"
    fi
    local snap_shell="${SHELL:-bash}"
    if [ -n "$snap_shell" ]; then
        kv="${kv:+$kv,}shell=$snap_shell"
    fi
    # Treat a renamed/symlinked claude binary as claude (e.g. ZCS_CLAUDE_CMD=claude-code).
    if [ -n "${ZCS_CLAUDE_CMD:-}" ]; then
        kv="${kv:+$kv,}claude_command=$ZCS_CLAUDE_CMD"
    fi
    # Treat a renamed/symlinked agy binary as agy (e.g. ZCS_AGY_CMD=agy-dev).
    if [ -n "${ZCS_AGY_CMD:-}" ]; then
        kv="${kv:+$kv,}agy_command=$ZCS_AGY_CMD"
    fi
    local pipe_args=()
    [ -n "$kv" ] && pipe_args=(--args "$kv")

    # The plugin writes a one-line JSON status here (guest /tmp/claude-sessions maps
    # to host $ZELLIJ_TMP_DIR = /tmp/zellij-<uid>). Clear stale status before saving.
    local tmp_dir="${ZELLIJ_TMP_DIR:-/tmp/zellij-$(id -u)}"
    local status_file="$tmp_dir/claude-sessions/.last-save.json"
    rm -f "$status_file" 2>/dev/null

    # `zellij pipe` stays blocked waiting for plugin output that never arrives,
    # but the dump→enrich→save inside the plugin is synchronous and finishes well
    # within this timeout. We confirm success by the snapshot file, not the exit code.
    timeout 3 zellij pipe --plugin "file:$ZCS_PLUGIN" --name save "${pipe_args[@]}" -- "$name" >/dev/null 2>&1

    if [ -f "$HOME/.config/zellij/layouts/$name.kdl" ]; then
        echo "✓ saved snapshot: $name"
        __snap_report "$status_file" "$name"
    else
        echo "✗ snapshot failed: $name (plugin permitted? run inside a Zellij session?)"
        return 1
    fi
}

# Print the detailed per-pane enrichment report from the plugin's status file.
__snap_report() {
    local status_file="$1"
    local snap_name="${2:-}"
    if [ ! -f "$status_file" ]; then
        [ -n "$snap_name" ] && echo "→ Restore: snap-restore $snap_name"
        return 0
    fi
    if command -v python3 >/dev/null 2>&1; then
        python3 - "$status_file" "$snap_name" <<'PY'
import json, os, sys

status_file, snap_name = sys.argv[1], sys.argv[2]
try:
    with open(status_file, "r", encoding="utf-8") as f:
        data = json.load(f)
except Exception:
    sys.exit(1)

home = os.path.expanduser("~")
panes = data.get("panes") or []
enriched = int(data.get("enriched", 0))
pinned = int(data.get("already_pinned", 0))
missing = int(data.get("missing_marker", 0))

def short_cwd(p):
    if not p:
        return "(unknown cwd)"
    if p == home:
        return "~"
    if p.startswith(home + "/"):
        return "~" + p[len(home):]
    return p

if panes:
    rows = []
    for p in panes:
        agent = str(p.get("agent") or "agent")
        cwd = short_cwd(str(p.get("cwd") or ""))
        sid = p.get("session_id")
        status = str(p.get("status") or "")
        if sid:
            short_sid = (sid[:8] + "…") if len(sid) > 8 else sid
            icon = "•"
            tail = f"({short_sid})"
        else:
            icon = "⚠"
            tail = "(no session marker)"
        rows.append((icon, agent, cwd, tail, status))
    max_agent = max(len(r[1]) for r in rows)
    max_cwd = max(len(r[2]) for r in rows)
    for icon, agent, cwd, tail, _ in rows:
        print(f"  {icon} {agent:<{max_agent}}  {cwd:<{max_cwd}}  {tail}")
else:
    print(f"  {enriched} agent pane(s) will resume · {pinned} already pinned · {missing} without a marker")

if missing > 0:
    print(f"  ⚠ {missing} agent pane(s) had no session marker — are the Claude/agy session hooks installed?")

name = snap_name or data.get("name") or ""
if name:
    print(f"→ Restore: snap-restore {name}")
PY
        [ "$?" -eq 0 ] && return 0
    fi
    local json enriched pinned missing
    json="$(cat "$status_file" 2>/dev/null)"
    enriched="$(printf '%s' "$json" | grep -o '"enriched":[0-9]*' | grep -o '[0-9]*')"
    pinned="$(printf '%s' "$json" | grep -o '"already_pinned":[0-9]*' | grep -o '[0-9]*')"
    missing="$(printf '%s' "$json" | grep -o '"missing_marker":[0-9]*' | grep -o '[0-9]*')"
    if [ -n "$enriched" ]; then
        echo "  $enriched agent pane(s) will resume · $pinned already pinned · $missing without a marker"
        if [ "${missing:-0}" -gt 0 ] 2>/dev/null; then
            echo "  ⚠ $missing agent pane(s) had no session marker — are the Claude/agy session hooks installed?"
        fi
    fi
    [ -n "$snap_name" ] && echo "→ Restore: snap-restore $snap_name"
}

# Helper: count resumable agent panes in a layout file (direct or shell-wrapped).
__snap_count_resumable() {
    local f="$1"
    grep -oE '("(--resume(=[^"]*)?|--conversation(=[^"]*)?|-r(=[^"]*)?)"|[[:space:]](--resume|--conversation)[[:space:]=][^[:space:]";]+)' "$f" 2>/dev/null | wc -l | tr -d ' '
}

# List saved Zellij snapshots (name · date · resumable panes).
snap-list() {
    local dir="$HOME/.config/zellij/layouts"
    [ -d "$dir" ] || return 0
    local f any=0
    for f in "$dir"/*.kdl; do
        [ -e "$f" ] || continue
        any=1
        local nm resumable when
        nm="$(basename "$f" .kdl)"
        resumable="$(__snap_count_resumable "$f")"
        when="$(date -r "$f" '+%Y-%m-%d %H:%M' 2>/dev/null || echo '?')"
        printf '%-24s %s  %s resumable\n' "$nm" "$when" "$resumable"
    done
    [ "$any" = 1 ] || echo "(no snapshots yet — run 'snap <name>')"
}

# Restore a saved snapshot into a fixed-name Zellij session with conflict checks.
# Usage: snap-restore [<name>]
snap-restore() {
    local dir="$HOME/.config/zellij/layouts"
    local name="${1:-}"

    if [ -z "$name" ]; then
        local files=() f
        if [ -d "$dir" ]; then
            for f in "$dir"/*.kdl; do
                [ -e "$f" ] && files+=("$f")
            done
        fi
        if [ "${#files[@]}" -eq 0 ]; then
            echo "(no snapshots yet — run 'snap <name>')"
            return 1
        fi

        if command -v fzf >/dev/null 2>&1; then
            local names=()
            for f in "${files[@]}"; do
                names+=("$(basename "$f" .kdl)")
            done
            name="$(printf '%s\n' "${names[@]}" | fzf --prompt="Restore snapshot> " --height=60% --reverse --preview "grep -E '^[[:space:]]*(tab |pane |cwd )' \"$dir/\"{}.kdl 2>/dev/null | head -n 40")"
            if [ -z "$name" ]; then
                return 1
            fi
        else
            echo "Select a snapshot to restore:"
            local i=1 nm when resumable
            for f in "${files[@]}"; do
                nm="$(basename "$f" .kdl)"
                resumable="$(__snap_count_resumable "$f")"
                when="$(date -r "$f" '+%Y-%m-%d %H:%M' 2>/dev/null || echo '?')"
                printf '  %2d) %-24s (%s · %s resumable)\n' "$i" "$nm" "$when" "$resumable"
                i=$((i + 1))
            done
            printf 'Enter number [1-%d] (or q to cancel): ' "${#files[@]}"
            local choice=""
            if ! read -r choice; then
                echo "cancelled"
                return 1
            fi
            case "$choice" in
                ""|q|Q)
                    echo "cancelled"
                    return 1
                    ;;
            esac
            if ! [[ "$choice" =~ ^[0-9]+$ ]] || [ "$choice" -lt 1 ] || [ "$choice" -gt "${#files[@]}" ]; then
                echo "✗ invalid selection: $choice"
                return 1
            fi
            name="$(basename "${files[$((choice - 1))]}" .kdl)"
        fi
    fi

    local layout_file="$dir/$name.kdl"
    if [ ! -f "$layout_file" ]; then
        echo "✗ no such snapshot: $name"
        return 1
    fi

    # 1. Check for existing Zellij session with the same name.
    local sessions_raw session_line=""
    sessions_raw="$(zellij list-sessions --no-formatting 2>/dev/null | sed -E 's/\x1b\[[0-9;]*m//g')"
    if [ -n "$sessions_raw" ]; then
        local line first_word
        while IFS= read -r line; do
            first_word="${line%% *}"
            if [ "$first_word" = "$name" ]; then
                session_line="$line"
                break
            fi
        done <<< "$sessions_raw"
    fi

    if [ -n "$session_line" ]; then
        if printf '%s' "$session_line" | grep -q 'EXITED'; then
            echo "ℹ removing exited session: $name"
            zellij delete-session "$name" --force >/dev/null 2>&1
        else
            echo "⚠ session '$name' is already running."
            printf '[A] Attach / [K] Kill & restore / [N] Cancel: '
            local action=""
            read -r action || action="N"
            case "$action" in
                a|A)
                    zellij attach "$name"
                    return $?
                    ;;
                k|K)
                    zellij kill-session "$name" >/dev/null 2>&1
                    zellij delete-session "$name" --force >/dev/null 2>&1
                    ;;
                *)
                    echo "cancelled"
                    return 1
                    ;;
            esac
        fi
    fi

    # 2. Check for running agy/claude processes holding any UUID from this snapshot.
    local uuid_conflicts=""
    if command -v python3 >/dev/null 2>&1; then
        uuid_conflicts="$(python3 - "$layout_file" "${ZCS_CLAUDE_CMD:-claude}" "${ZCS_AGY_CMD:-agy}" <<'PY'
import os, re, subprocess, sys

layout_file, claude_cmd, agy_cmd = sys.argv[1], sys.argv[2], sys.argv[3]
try:
    text = open(layout_file, "r", encoding="utf-8", errors="ignore").read()
except Exception:
    sys.exit(0)

uuids = set()
# Direct KDL args: args "--resume" "<uuid>" or "--resume=<uuid>"
for m in re.finditer(r'"(?:--resume|--session-id|--conversation|-r)"\s+"([^"]+)"', text):
    uuids.add(m.group(1))
for m in re.finditer(r'"(?:--resume|--session-id|--conversation|-r)=([^"]+)"', text):
    uuids.add(m.group(1))
# Shell-wrapped args: agy --resume <uuid> or --resume=<uuid>
for m in re.finditer(r'(?:--resume|--session-id|--conversation|-r)(?:=|\s+)([A-Za-z0-9][A-Za-z0-9._-]{3,})', text):
    uuids.add(m.group(1))

if not uuids:
    sys.exit(0)

try:
    ps_out = subprocess.check_output(["ps", "-eo", "pid=,args="], text=True, stderr=subprocess.DEVNULL)
except Exception:
    sys.exit(0)

agents = {claude_cmd, agy_cmd, "claude", "agy"}
self_pids = {str(os.getpid()), str(os.getppid())}
cur = str(os.getppid())
for _ in range(4):
    try:
        nxt = subprocess.check_output(["ps", "-o", "ppid=", "-p", cur], text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        break
    if not nxt.isdigit() or nxt in self_pids or nxt == "0":
        break
    self_pids.add(nxt)
    cur = nxt
for line in ps_out.splitlines():
    line = line.strip()
    if not line:
        continue
    parts = line.split(None, 1)
    if len(parts) < 2:
        continue
    pid, cmd = parts
    if pid in self_pids:
        continue
    if not any(a in cmd for a in agents if a):
        continue
    for u in sorted(uuids):
        if u in cmd:
            print(f"  PID {pid}  {cmd}")
            break
PY
)"
    fi

    if [ -n "$uuid_conflicts" ]; then
        echo "⚠ active agent process(es) already hold session UUID(s) from '$name':"
        printf '%s\n' "$uuid_conflicts"
        printf 'Continue restoring anyway? [y/N] '
        local cont=""
        read -r cont || cont="N"
        case "$cont" in
            [yY]*) ;;
            *)
                echo "cancelled"
                return 1
                ;;
        esac
    fi

    zellij -s "$name" --layout "$name"
}

# Diagnose plugin, permissions, hooks, markers, and Zellij sessions.
snap-doctor() {
    local ok_icon=$'\033[32m✓\033[0m'
    local err_icon=$'\033[31m✗\033[0m'
    local warn_icon=$'\033[33m!\033[0m'
    local issues=0

    # 1. Plugin .wasm
    if [ -f "$ZCS_PLUGIN" ]; then
        echo "$ok_icon plugin wasm: $ZCS_PLUGIN"
    else
        echo "$err_icon plugin wasm missing: $ZCS_PLUGIN"
        issues=$((issues + 1))
    fi

    # 2. Zellij permissions.kdl
    local perms_file="$HOME/.cache/zellij/permissions.kdl"
    if [ -f "$perms_file" ] && grep -q "zellij-claude-restore.wasm" "$perms_file" 2>/dev/null; then
        if grep -q "ReadApplicationState" "$perms_file" && grep -q "ChangeApplicationState" "$perms_file"; then
            echo "$ok_icon zellij permissions: granted in $perms_file"
        else
            echo "$warn_icon zellij permissions: plugin listed in $perms_file but missing Read/ChangeApplicationState"
        fi
    else
        echo "$warn_icon zellij permissions: plugin not pre-granted in $perms_file (Zellij will prompt on first run)"
    fi

    # 3. Claude hook file + ~/.claude/settings.json
    local claude_hook="$HOME/.claude/hooks/zellij-claude-session-marker.py"
    local claude_hook_alt="$HOME/.claude/hooks/zellij-session-marker.sh"
    local claude_settings="$HOME/.claude/settings.json"
    if [ -f "$claude_hook" ]; then
        echo "$ok_icon claude hook file: $claude_hook"
    elif [ -f "$claude_hook_alt" ]; then
        echo "$ok_icon claude hook file: $claude_hook_alt"
    else
        echo "$err_icon claude hook file missing: $claude_hook"
        issues=$((issues + 1))
    fi
    if [ -f "$claude_settings" ] && grep -qE "zellij-(claude-)?session-marker" "$claude_settings" 2>/dev/null; then
        echo "$ok_icon claude settings: SessionStart hook registered in $claude_settings"
    else
        echo "$err_icon claude settings: SessionStart hook not registered in $claude_settings"
        issues=$((issues + 1))
    fi

    # 4. agy hook file + ~/.gemini/config/hooks.json (SessionStart & PreInvocation)
    local agy_hook="$HOME/.gemini/config/hooks/zellij-agy-session-marker.py"
    local agy_hook_alt="$HOME/.gemini/hooks/zellij-agy-session-marker.py"
    local agy_settings="$HOME/.gemini/config/hooks.json"
    if [ -f "$agy_hook" ]; then
        echo "$ok_icon agy hook file: $agy_hook"
    elif [ -f "$agy_hook_alt" ]; then
        echo "$ok_icon agy hook file: $agy_hook_alt"
    else
        echo "$err_icon agy hook file missing: $agy_hook"
        issues=$((issues + 1))
    fi
    if [ -f "$agy_settings" ]; then
        local has_ss=0 has_pi=0
        grep -q "SessionStart" "$agy_settings" 2>/dev/null && has_ss=1
        grep -q "PreInvocation" "$agy_settings" 2>/dev/null && has_pi=1
        if [ "$has_ss" = 1 ] && [ "$has_pi" = 1 ] && grep -q "zellij-agy-session-marker" "$agy_settings" 2>/dev/null; then
            echo "$ok_icon agy hooks.json: SessionStart & PreInvocation registered in $agy_settings"
        elif grep -q "zellij-agy-session-marker" "$agy_settings" 2>/dev/null; then
            echo "$warn_icon agy hooks.json: partially registered in $agy_settings (need both SessionStart & PreInvocation)"
        else
            echo "$err_icon agy hooks.json: zellij-agy-session-marker not registered in $agy_settings"
            issues=$((issues + 1))
        fi
    else
        echo "$err_icon agy hooks.json missing: $agy_settings"
        issues=$((issues + 1))
    fi

    # 5. Active marker counts
    local tmp_dir="${ZELLIJ_TMP_DIR:-/tmp/zellij-$(id -u)}"
    local claude_markers=0 agy_markers=0 f
    if [ -d "$tmp_dir/claude-sessions" ]; then
        for f in "$tmp_dir/claude-sessions"/*.session; do
            [ -e "$f" ] && claude_markers=$((claude_markers + 1))
        done
    fi
    if [ -d "$tmp_dir/agy-sessions" ]; then
        for f in "$tmp_dir/agy-sessions"/*.session; do
            [ -e "$f" ] && agy_markers=$((agy_markers + 1))
        done
    fi
    if [ "$claude_markers" -gt 0 ] || [ "$agy_markers" -gt 0 ]; then
        echo "$ok_icon active markers: $claude_markers claude, $agy_markers agy (in $tmp_dir)"
    else
        echo "$warn_icon active markers: 0 claude, 0 agy (in $tmp_dir)"
    fi

    # 6. Zellij sessions
    if command -v zellij >/dev/null 2>&1; then
        local sessions_out running=0 exited=0 line
        sessions_out="$(zellij list-sessions --no-formatting 2>/dev/null | sed -E 's/\x1b\[[0-9;]*m//g')"
        if [ -n "$sessions_out" ]; then
            while IFS= read -r line; do
                [ -z "$line" ] && continue
                if printf '%s' "$line" | grep -q 'EXITED'; then
                    exited=$((exited + 1))
                else
                    running=$((running + 1))
                fi
            done <<< "$sessions_out"
        fi
        if [ "$running" -gt 0 ] || [ "$exited" -gt 0 ]; then
            echo "$ok_icon zellij sessions: $running running, $exited exited"
        else
            echo "$warn_icon zellij sessions: 0 running, 0 exited"
        fi
    else
        echo "$err_icon zellij binary not found in PATH"
        issues=$((issues + 1))
    fi

    [ "$issues" -eq 0 ]
}

# Delete one or more saved snapshots.
snap-rm() {
    if [ "$#" -eq 0 ]; then
        echo "Usage: snap-rm <name>..."
        return 1
    fi
    local dir="$HOME/.config/zellij/layouts" rc=0 nm
    for nm in "$@"; do
        if [ -f "$dir/$nm.kdl" ]; then
            rm -f "$dir/$nm.kdl" && echo "✓ removed: $nm"
        else
            echo "✗ no such snapshot: $nm"
            rc=1
        fi
    done
    return "$rc"
}

# Delete ALL saved snapshots (use -f to skip the prompt).
snap-clean() {
    local dir="$HOME/.config/zellij/layouts"
    [ -d "$dir" ] || return 0
    local files=() f
    for f in "$dir"/*.kdl; do [ -e "$f" ] && files+=("$f"); done
    if [ "${#files[@]}" -eq 0 ]; then
        echo "(nothing to clean)"
        return 0
    fi
    if [ "$1" != "-f" ]; then
        printf 'Remove %d snapshot(s)? [y/N] ' "${#files[@]}"
        local ans; read -r ans
        case "$ans" in
            [yY]*) ;;
            *) echo "aborted"; return 1 ;;
        esac
    fi
    rm -f "${files[@]}" && echo "✓ removed ${#files[@]} snapshot(s)"
}

# Restore a snapshot as a new tab in the current Zellij session.
snap-load() {
    if [ "$#" -eq 0 ]; then
        echo "Usage: snap-load <name>"
        return 1
    fi
    zellij action new-tab --layout "$1"
}
