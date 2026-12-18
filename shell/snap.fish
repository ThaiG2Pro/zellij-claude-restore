# zellij-claude-restore shell helpers (fish).
#
# Install: symlink or copy this file into ~/.config/fish/conf.d/ so fish
# auto-sources it at startup:
#     ln -s (pwd)/shell/snap.fish ~/.config/fish/conf.d/zellij-claude-restore.fish
#
# Assumes the built plugin lives at the path in $ZCS_PLUGIN (override in your
# environment if you deploy it elsewhere).

set -q ZCS_PLUGIN; or set -g ZCS_PLUGIN ~/.config/zellij/plugins/zellij-claude-restore.wasm

function snap --description 'Save a Zellij + Claude/agy workspace snapshot'
    # Usage: snap [--manual|-m] [--shell-on-exit|--close-on-exit|--keep-banner] <name>
    argparse m/manual shell-on-exit close-on-exit keep-banner -- $argv
    or return 1
    if test (count $argv) -eq 0
        echo "Usage: snap [--manual] [--shell-on-exit|--close-on-exit|--keep-banner] <name>"
        return 1
    end
    set -l name $argv[1]
    if not test -f $ZCS_PLUGIN
        echo "✗ plugin not found at $ZCS_PLUGIN — build it and deploy there (or set \$ZCS_PLUGIN)"
        return 1
    end

    set -l exit_behavior shell
    if set -q ZCS_EXIT_BEHAVIOR; and test -n "$ZCS_EXIT_BEHAVIOR"
        set exit_behavior $ZCS_EXIT_BEHAVIOR
    end
    if set -q _flag_shell_on_exit
        set exit_behavior shell
    else if set -q _flag_close_on_exit
        set exit_behavior close
    else if set -q _flag_keep_banner
        set exit_behavior default
    end

    # Collect key=value pairs into a single comma-separated --args value.
    set -l kv
    if set -q _flag_manual; or set -q ZCS_NO_AUTO_ENTER
        set -a kv auto_enter=false
    end
    if test -n "$exit_behavior"
        set -a kv exit_behavior=$exit_behavior
    end
    set -l snap_shell fish
    if set -q SHELL; and test -n "$SHELL"
        set snap_shell $SHELL
    end
    set -a kv shell=$snap_shell
    # Treat a renamed/symlinked claude binary as claude (e.g. ZCS_CLAUDE_CMD=claude-code).
    if set -q ZCS_CLAUDE_CMD; and test -n "$ZCS_CLAUDE_CMD"
        set -a kv claude_command=$ZCS_CLAUDE_CMD
    end
    # Treat a renamed/symlinked agy binary as agy (e.g. ZCS_AGY_CMD=agy-dev).
    if set -q ZCS_AGY_CMD; and test -n "$ZCS_AGY_CMD"
        set -a kv agy_command=$ZCS_AGY_CMD
    end
    set -l pipe_args
    if test (count $kv) -gt 0
        set pipe_args --args (string join ',' $kv)
    end

    # The plugin writes a one-line JSON status here (guest /tmp/claude-sessions maps
    # to host $ZELLIJ_TMP_DIR = /tmp/zellij-<uid>). Clear stale status before saving.
    set -l tmp_dir (set -q ZELLIJ_TMP_DIR; and echo $ZELLIJ_TMP_DIR; or echo /tmp/zellij-(id -u))
    set -l status_file $tmp_dir/claude-sessions/.last-save.json
    rm -f $status_file 2>/dev/null

    # `zellij pipe` stays blocked waiting for plugin output that never arrives,
    # but the dump→enrich→save inside the plugin is synchronous and finishes well
    # within this timeout. We confirm success by the snapshot file, not the exit code.
    timeout 3 zellij pipe --plugin file:$ZCS_PLUGIN --name save $pipe_args -- $name >/dev/null 2>&1

    if test -f ~/.config/zellij/layouts/$name.kdl
        echo "✓ saved snapshot: $name"
        __snap_report $status_file $name
    else
        echo "✗ snapshot failed: $name (plugin permitted? run inside a Zellij session?)"
        return 1
    end
end

# Print the detailed per-pane enrichment report from the plugin's status file.
function __snap_report --argument-names status_file snap_name
    if not test -f "$status_file"
        test -n "$snap_name"; and echo "→ Restore: snap-restore $snap_name"
        return 0
    end
    if command -q python3
        python3 -c '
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
name = snap_name or data.get("name") or ""
if name:
    print(f"→ Restore: snap-restore {name}")
' "$status_file" "$snap_name"
        and return 0
    end
    set -l json (cat $status_file 2>/dev/null)
    set -l enriched (string match -rg '"enriched":([0-9]+)' -- $json)
    set -l pinned (string match -rg '"already_pinned":([0-9]+)' -- $json)
    set -l missing (string match -rg '"missing_marker":([0-9]+)' -- $json)
    if test -n "$enriched"
        echo "  $enriched agent pane(s) will resume · $pinned already pinned · $missing without a marker"
        if test "$missing" -gt 0 2>/dev/null
            echo "  ⚠ $missing agent pane(s) had no session marker — are the Claude/agy session hooks installed?"
        end
    end
    test -n "$snap_name"; and echo "→ Restore: snap-restore $snap_name"
end

function __snap_count_resumable --argument-names f
    grep -oE '("(--resume(=[^"]*)?|--conversation(=[^"]*)?|-r(=[^"]*)?)"|[[:space:]](--resume|--conversation)[[:space:]=][^[:space:]";]+)' "$f" 2>/dev/null | wc -l | string trim
end

function snap-list --description 'List saved Zellij snapshots (name · date · resumable panes)'
    set -l dir ~/.config/zellij/layouts
    test -d $dir; or return 0
    set -l any 0
    for f in $dir/*.kdl
        test -e $f; or continue
        set any 1
        set -l nm (basename $f .kdl)
        set -l resumable (__snap_count_resumable $f)
        set -l when (date -r $f '+%Y-%m-%d %H:%M' 2>/dev/null; or echo '?')
        printf '%-24s %s  %s resumable\n' $nm $when $resumable
    end
    test $any -eq 1; or echo "(no snapshots yet — run `snap <name>`)"
end

function snap-restore --description 'Restore a saved snapshot into a fixed-name Zellij session'
    set -l dir ~/.config/zellij/layouts
    set -l name ""
    if test (count $argv) -gt 0
        set name $argv[1]
    end

    if test -z "$name"
        set -l files
        if test -d $dir
            for f in $dir/*.kdl
                test -e $f; and set -a files $f
            end
        end
        if test (count $files) -eq 0
            echo "(no snapshots yet — run 'snap <name>')"
            return 1
        end

        if command -q fzf
            set -l names
            for f in $files
                set -a names (basename $f .kdl)
            end
            set name (printf '%s\n' $names | fzf --prompt="Restore snapshot> " --height=60% --reverse --preview "grep -E '^[[:space:]]*(tab |pane |cwd )' \"$dir/\"{}.kdl 2>/dev/null | head -n 40")
            if test -z "$name"
                return 1
            end
        else
            echo "Select a snapshot to restore:"
            set -l i 1
            for f in $files
                set -l nm (basename $f .kdl)
                set -l resumable (__snap_count_resumable $f)
                set -l when (date -r $f '+%Y-%m-%d %H:%M' 2>/dev/null; or echo '?')
                printf '  %2d) %-24s (%s · %s resumable)\n' $i $nm $when $resumable
                set i (math $i + 1)
            end
            set -l total (count $files)
            read -l -P "Enter number [1-$total] (or q to cancel): " choice
            or begin
                echo "cancelled"
                return 1
            end
            if test -z "$choice"; or string match -qi 'q' -- "$choice"
                echo "cancelled"
                return 1
            end
            if not string match -qr '^[0-9]+$' -- "$choice"; or test "$choice" -lt 1; or test "$choice" -gt "$total"
                echo "✗ invalid selection: $choice"
                return 1
            end
            set name (basename $files[$choice] .kdl)
        end
    end

    set -l layout_file $dir/$name.kdl
    if not test -f $layout_file
        echo "✗ no such snapshot: $name"
        return 1
    end

    # 1. Check for existing Zellij session with the same name.
    set -l session_line ""
    for line in (zellij list-sessions --no-formatting 2>/dev/null | sed -E 's/\x1b\[[0-9;]*m//g')
        set -l first_word (string split ' ' -- $line)[1]
        if test "$first_word" = "$name"
            set session_line $line
            break
        end
    end

    if test -n "$session_line"
        if string match -q '*EXITED*' -- "$session_line"
            echo "ℹ removing exited session: $name"
            zellij delete-session $name --force >/dev/null 2>&1
        else
            echo "⚠ session '$name' is already running."
            read -l -P "[A] Attach / [K] Kill & restore / [N] Cancel: " action
            or set action N
            if string match -qi 'a' -- "$action"
                zellij attach $name
                return $status
            else if string match -qi 'k' -- "$action"
                zellij kill-session $name >/dev/null 2>&1
                zellij delete-session $name --force >/dev/null 2>&1
            else
                echo "cancelled"
                return 1
            end
        end
    end

    # 2. Check for running agy/claude processes holding any UUID from this snapshot.
    set -l claude_cmd claude
    set -q ZCS_CLAUDE_CMD; and test -n "$ZCS_CLAUDE_CMD"; and set claude_cmd $ZCS_CLAUDE_CMD
    set -l agy_cmd agy
    set -q ZCS_AGY_CMD; and test -n "$ZCS_AGY_CMD"; and set agy_cmd $ZCS_AGY_CMD

    set -l uuid_conflicts
    if command -q python3
        set uuid_conflicts (python3 -c '
import os, re, subprocess, sys
layout_file, claude_cmd, agy_cmd = sys.argv[1], sys.argv[2], sys.argv[3]
try:
    text = open(layout_file, "r", encoding="utf-8", errors="ignore").read()
except Exception:
    sys.exit(0)
uuids = set()
for m in re.finditer(r"\"(?:--resume|--session-id|--conversation|-r)\"\s+\"([^\"]+)\"", text):
    uuids.add(m.group(1))
for m in re.finditer(r"\"(?:--resume|--session-id|--conversation|-r)=([^\"]+)\"", text):
    uuids.add(m.group(1))
for m in re.finditer(r"(?:--resume|--session-id|--conversation|-r)(?:=|\s+)([A-Za-z0-9][A-Za-z0-9._-]{3,})", text):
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
' "$layout_file" "$claude_cmd" "$agy_cmd")
    end

    if test (count $uuid_conflicts) -gt 0
        echo "⚠ active agent process(es) already hold session UUID(s) from '$name':"
        for c in $uuid_conflicts
            echo $c
        end
        read -l -P "Continue restoring anyway? [y/N] " cont
        or set cont N
        if not string match -qi 'y*' -- "$cont"
            echo "cancelled"
            return 1
        end
    end

    zellij -s $name --layout $name
end

function snap-doctor --description 'Diagnose plugin, permissions, hooks, markers, and Zellij sessions'
    set -l ok_icon (printf '\033[32m✓\033[0m')
    set -l err_icon (printf '\033[31m✗\033[0m')
    set -l warn_icon (printf '\033[33m!\033[0m')
    set -l issues 0

    # 1. Plugin .wasm
    if test -f "$ZCS_PLUGIN"
        echo "$ok_icon plugin wasm: $ZCS_PLUGIN"
    else
        echo "$err_icon plugin wasm missing: $ZCS_PLUGIN"
        set issues (math $issues + 1)
    end

    # 2. Zellij permissions.kdl
    set -l perms_file ~/.cache/zellij/permissions.kdl
    if test -f $perms_file; and grep -q "zellij-claude-restore.wasm" $perms_file 2>/dev/null
        if grep -q "ReadApplicationState" $perms_file; and grep -q "ChangeApplicationState" $perms_file
            echo "$ok_icon zellij permissions: granted in $perms_file"
        else
            echo "$warn_icon zellij permissions: plugin listed in $perms_file but missing Read/ChangeApplicationState"
        end
    else
        echo "$warn_icon zellij permissions: plugin not pre-granted in $perms_file (Zellij will prompt on first run)"
    end

    # 3. Claude hook file + ~/.claude/settings.json
    set -l claude_hook ~/.claude/hooks/zellij-claude-session-marker.py
    set -l claude_hook_alt ~/.claude/hooks/zellij-session-marker.sh
    set -l claude_settings ~/.claude/settings.json
    if test -f $claude_hook
        echo "$ok_icon claude hook file: $claude_hook"
    else if test -f $claude_hook_alt
        echo "$ok_icon claude hook file: $claude_hook_alt"
    else
        echo "$err_icon claude hook file missing: $claude_hook"
        set issues (math $issues + 1)
    end
    if test -f $claude_settings; and grep -qE "zellij-(claude-)?session-marker" $claude_settings 2>/dev/null
        echo "$ok_icon claude settings: SessionStart hook registered in $claude_settings"
    else
        echo "$err_icon claude settings: SessionStart hook not registered in $claude_settings"
        set issues (math $issues + 1)
    end

    # 4. agy hook file + ~/.gemini/config/hooks.json
    set -l agy_hook ~/.gemini/config/hooks/zellij-agy-session-marker.py
    set -l agy_hook_alt ~/.gemini/hooks/zellij-agy-session-marker.py
    set -l agy_settings ~/.gemini/config/hooks.json
    if test -f $agy_hook
        echo "$ok_icon agy hook file: $agy_hook"
    else if test -f $agy_hook_alt
        echo "$ok_icon agy hook file: $agy_hook_alt"
    else
        echo "$err_icon agy hook file missing: $agy_hook"
        set issues (math $issues + 1)
    end
    if test -f $agy_settings
        set -l has_ss 0
        set -l has_pi 0
        grep -q "SessionStart" $agy_settings 2>/dev/null; and set has_ss 1
        grep -q "PreInvocation" $agy_settings 2>/dev/null; and set has_pi 1
        if test $has_ss -eq 1; and test $has_pi -eq 1; and grep -q "zellij-agy-session-marker" $agy_settings 2>/dev/null
            echo "$ok_icon agy hooks.json: SessionStart & PreInvocation registered in $agy_settings"
        else if grep -q "zellij-agy-session-marker" $agy_settings 2>/dev/null
            echo "$warn_icon agy hooks.json: partially registered in $agy_settings (need both SessionStart & PreInvocation)"
        else
            echo "$err_icon agy hooks.json: zellij-agy-session-marker not registered in $agy_settings"
            set issues (math $issues + 1)
        end
    else
        echo "$err_icon agy hooks.json missing: $agy_settings"
        set issues (math $issues + 1)
    end

    # 5. Active marker counts
    set -l tmp_dir (set -q ZELLIJ_TMP_DIR; and echo $ZELLIJ_TMP_DIR; or echo /tmp/zellij-(id -u))
    set -l claude_markers 0
    set -l agy_markers 0
    if test -d $tmp_dir/claude-sessions
        for f in $tmp_dir/claude-sessions/*.session
            test -e $f; and set claude_markers (math $claude_markers + 1)
        end
    end
    if test -d $tmp_dir/agy-sessions
        for f in $tmp_dir/agy-sessions/*.session
            test -e $f; and set agy_markers (math $agy_markers + 1)
        end
    end
    if test $claude_markers -gt 0; or test $agy_markers -gt 0
        echo "$ok_icon active markers: $claude_markers claude, $agy_markers agy (in $tmp_dir)"
    else
        echo "$warn_icon active markers: 0 claude, 0 agy (in $tmp_dir)"
    end

    # 6. Zellij sessions
    if command -q zellij
        set -l running 0
        set -l exited 0
        for line in (zellij list-sessions --no-formatting 2>/dev/null | sed -E 's/\x1b\[[0-9;]*m//g')
            test -z "$line"; and continue
            if string match -q '*EXITED*' -- "$line"
                set exited (math $exited + 1)
            else
                set running (math $running + 1)
            end
        end
        if test $running -gt 0; or test $exited -gt 0
            echo "$ok_icon zellij sessions: $running running, $exited exited"
        else
            echo "$warn_icon zellij sessions: 0 running, 0 exited"
        end
    else
        echo "$err_icon zellij binary not found in PATH"
        set issues (math $issues + 1)
    end

    test $issues -eq 0
end

function snap-rm --description 'Delete one or more saved snapshots'
    if test (count $argv) -eq 0
        echo "Usage: snap-rm <name>..."
        return 1
    end
    set -l dir ~/.config/zellij/layouts
    set -l rc 0
    for nm in $argv
        set -l f $dir/$nm.kdl
        if test -f $f
            rm -f $f; and echo "✓ removed: $nm"
        else
            echo "✗ no such snapshot: $nm"
            set rc 1
        end
    end
    return $rc
end

function snap-clean --description 'Delete ALL saved snapshots (use -f to skip the prompt)'
    set -l dir ~/.config/zellij/layouts
    test -d $dir; or return 0
    set -l files $dir/*.kdl
    if not test -e $files[1]
        echo "(nothing to clean)"
        return 0
    end
    if test "$argv[1]" != -f
        read -l -P "Remove "(count $files)" snapshot(s)? [y/N] " ans
        if not string match -qi 'y' -- $ans
            echo "aborted"
            return 1
        end
    end
    rm -f $files; and echo "✓ removed "(count $files)" snapshot(s)"
end

function snap-load --description 'Restore a snapshot as a new tab in the current Zellij session'
    if test (count $argv) -eq 0
        echo "Usage: snap-load <name>"
        return 1
    end
    zellij action new-tab --layout $argv[1]
end
