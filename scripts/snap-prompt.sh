#!/usr/bin/env bash
# Interactive floating-pane snapshot prompt for Zellij keybinds.
# Installed to ~/.config/zellij/plugins/snap-prompt.sh by install.sh.
#
# Usage (from Zellij config.kdl):
#   bind "Ctrl y" {
#       Run "/home/YOU/.config/zellij/plugins/snap-prompt.sh" {
#           floating true
#           close_on_exit true
#           x "25%"
#           y "30%"
#           width "50%"
#           height "30%"
#       }
#   }

set -u

trap 'echo ""; exit 0' INT TERM

: "${ZCS_PLUGIN:=$HOME/.config/zellij/plugins/zellij-claude-restore.wasm}"
: "${ZCS_PROMPT_SLEEP:=1.5}"

printf 'Snapshot name [quicksnap]: '
if ! IFS= read -r raw_name; then
    echo ""
    exit 0
fi

# Trim leading/trailing whitespace
name="$(printf '%s' "$raw_name" | sed -E 's/^[[:space:]]+//; s/[[:space:]]+$//')"
if [ -z "$name" ]; then
    name="quicksnap"
fi

if [ ! -f "$ZCS_PLUGIN" ]; then
    echo "✗ plugin not found at $ZCS_PLUGIN"
    sleep "$ZCS_PROMPT_SLEEP"
    exit 1
fi

exit_behavior="${ZCS_EXIT_BEHAVIOR:-shell}"
snap_shell="${SHELL:-bash}"

kv=""
if [ -n "${ZCS_NO_AUTO_ENTER:-}" ]; then
    kv="auto_enter=false"
fi
if [ -n "$exit_behavior" ]; then
    kv="${kv:+$kv,}exit_behavior=$exit_behavior"
fi
if [ -n "$snap_shell" ]; then
    kv="${kv:+$kv,}shell=$snap_shell"
fi
if [ -n "${ZCS_CLAUDE_CMD:-}" ]; then
    kv="${kv:+$kv,}claude_command=$ZCS_CLAUDE_CMD"
fi
if [ -n "${ZCS_AGY_CMD:-}" ]; then
    kv="${kv:+$kv,}agy_command=$ZCS_AGY_CMD"
fi

pipe_args=()
[ -n "$kv" ] && pipe_args=(--args "$kv")

tmp_dir="${ZELLIJ_TMP_DIR:-/tmp/zellij-$(id -u)}"
status_file="$tmp_dir/claude-sessions/.last-save.json"
rm -f "$status_file" 2>/dev/null

timeout 3 zellij pipe --plugin "file:$ZCS_PLUGIN" --name save "${pipe_args[@]}" -- "$name" >/dev/null 2>&1

rc=0
if [ -f "$HOME/.config/zellij/layouts/$name.kdl" ]; then
    echo "✓ saved snapshot: $name"
    if [ -f "$status_file" ] && command -v python3 >/dev/null 2>&1; then
        python3 - "$status_file" "$name" <<'PY'
import json, os, sys

status_file, snap_name = sys.argv[1], sys.argv[2]
try:
    with open(status_file, "r", encoding="utf-8") as f:
        data = json.load(f)
except Exception:
    sys.exit(0)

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
        if sid:
            short_sid = (sid[:8] + "…") if len(sid) > 8 else sid
            icon = "•"
            tail = f"({short_sid})"
        else:
            icon = "⚠"
            tail = "(no session marker)"
        rows.append((icon, agent, cwd, tail))
    max_agent = max(len(r[1]) for r in rows)
    max_cwd = max(len(r[2]) for r in rows)
    for icon, agent, cwd, tail in rows:
        print(f"  {icon} {agent:<{max_agent}}  {cwd:<{max_cwd}}  {tail}")
else:
    print(f"  {enriched} agent pane(s) will resume · {pinned} already pinned · {missing} without a marker")

if missing > 0:
    print(f"  ⚠ {missing} agent pane(s) had no session marker — are the Claude/agy session hooks installed?")

print(f"→ Restore: snap-restore {snap_name}")
PY
    else
        echo "→ Restore: snap-restore $name"
    fi
else
    echo "✗ snapshot failed: $name (plugin permitted? run inside a Zellij session?)"
    rc=1
fi

sleep "$ZCS_PROMPT_SLEEP"
exit "$rc"
