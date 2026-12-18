import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SHELL_SCRIPTS = {
    "bash": REPO_ROOT / "shell" / "snap.bash",
    "zsh": REPO_ROOT / "shell" / "snap.zsh",
    "fish": REPO_ROOT / "shell" / "snap.fish",
}
PROMPT_SCRIPT = REPO_ROOT / "scripts" / "snap-prompt.sh"


def write_executable(path: Path, content: str) -> None:
    path.write_text(content, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def available_shells():
    return [sh for sh in ("bash", "zsh", "fish") if shutil.which(sh)]


class ShellHelpersTestCase(unittest.TestCase):
    def setUp(self) -> None:
        self.tmpdir = tempfile.TemporaryDirectory()
        self.root = Path(self.tmpdir.name)
        self.home = self.root / "home"
        self.home.mkdir()
        self.zellij_tmp = self.root / "zellij-tmp"
        (self.zellij_tmp / "claude-sessions").mkdir(parents=True)
        (self.zellij_tmp / "agy-sessions").mkdir(parents=True)
        self.layouts_dir = self.home / ".config" / "zellij" / "layouts"
        self.layouts_dir.mkdir(parents=True)
        self.plugin_path = self.home / ".config" / "zellij" / "plugins" / "zellij-claude-restore.wasm"
        self.plugin_path.parent.mkdir(parents=True)
        self.plugin_path.write_bytes(b"mock-wasm")

        self.mock_bin = self.root / "mock-bin"
        self.mock_bin.mkdir()
        # Symlink real Python interpreter so overridden HOME never breaks mise/pyenv shims.
        os.symlink(sys.executable, self.mock_bin / "python3")
        self.zellij_log = self.root / "zellij.log"

        # Mock zellij binary
        write_executable(
            self.mock_bin / "zellij",
            f"""#!{sys.executable}
import os, sys
from pathlib import Path

log_path = Path(os.environ["MOCK_ZELLIJ_LOG"])
with log_path.open("a", encoding="utf-8") as f:
    f.write(" ".join(sys.argv[1:]) + "\\n")

args = sys.argv[1:]
if args and args[0] == "list-sessions":
    out = os.environ.get("MOCK_SESSIONS", "")
    if out:
        print(out)
    sys.exit(0)

if args and args[0] == "pipe":
    if "--" in args:
        idx = args.index("--")
        if idx + 1 < len(args):
            name = args[idx + 1]
            layouts = Path(os.environ["HOME"]) / ".config" / "zellij" / "layouts"
            layouts.mkdir(parents=True, exist_ok=True)
            (layouts / f"{{name}}.kdl").write_text('layout {{\\n    pane\\n}}\\n', encoding="utf-8")
            status_json = os.environ.get("MOCK_STATUS_JSON")
            if status_json:
                sf = Path(os.environ["ZELLIJ_TMP_DIR"]) / "claude-sessions" / ".last-save.json"
                sf.parent.mkdir(parents=True, exist_ok=True)
                sf.write_text(status_json, encoding="utf-8")
    sys.exit(0)

sys.exit(0)
""",
        )

        # Mock ps binary
        write_executable(
            self.mock_bin / "ps",
            f"""#!{sys.executable}
import os, sys
out = os.environ.get("MOCK_PS_OUTPUT", "")
if out:
    print(out)
sys.exit(0)
""",
        )

        # Mock fzf binary (returns MOCK_FZF_CHOICE or first line of stdin)
        write_executable(
            self.mock_bin / "fzf",
            f"""#!{sys.executable}
import os, subprocess, sys
lines = [l.strip() for l in sys.stdin.read().splitlines() if l.strip()]
choice = os.environ.get("MOCK_FZF_CHOICE", "")
if choice == "__CANCEL__":
    sys.exit(130)
selected = choice if choice else (lines[0] if lines else "")
preview_out = os.environ.get("MOCK_FZF_PREVIEW_OUT", "")
if preview_out and selected:
    preview_cmd = ""
    args = sys.argv[1:]
    for i, a in enumerate(args):
        if a == "--preview" and i + 1 < len(args):
            preview_cmd = args[i + 1]
            break
        if a.startswith("--preview="):
            preview_cmd = a.split("=", 1)[1]
            break
    if preview_cmd:
        # Mimic exact fzf quoting: {{}} is replaced with single-quoted item
        quoted = "'" + selected.replace("'", "'\\\\''") + "'"
        expanded = preview_cmd.replace("{{}}", quoted)
        res = subprocess.run(["sh", "-c", expanded], capture_output=True, text=True)
        with open(preview_out, "w", encoding="utf-8") as f:
            f.write(res.stdout)
if selected:
    print(selected)
sys.exit(0)
""",
        )

    def tearDown(self) -> None:
        self.tmpdir.cleanup()

    def build_env(self, extra=None, exclude_fzf: bool = False) -> dict:
        env = os.environ.copy()
        env["HOME"] = str(self.home)
        env["ZELLIJ_TMP_DIR"] = str(self.zellij_tmp)
        env["ZCS_PLUGIN"] = str(self.plugin_path)
        env["MOCK_ZELLIJ_LOG"] = str(self.zellij_log)
        env["SHELL"] = "/bin/bash"
        if exclude_fzf:
            # Build a clean PATH directory without fzf
            no_fzf_bin = self.root / "no-fzf-bin"
            no_fzf_bin.mkdir(exist_ok=True)
            py_dst = no_fzf_bin / "python3"
            if not py_dst.exists():
                os.symlink(sys.executable, py_dst)
            for tool in (
                "bash",
                "zsh",
                "fish",
                "grep",
                "sed",
                "date",
                "wc",
                "tr",
                "basename",
                "id",
                "timeout",
                "rm",
                "cat",
                "sleep",
                "printf",
            ):
                src = shutil.which(tool)
                dst = no_fzf_bin / tool
                if src and not dst.exists():
                    os.symlink(src, dst)
            # Symlink mock zellij and ps (but NOT fzf)
            for m in ("zellij", "ps"):
                dst = no_fzf_bin / m
                if not dst.exists():
                    os.symlink(self.mock_bin / m, dst)
            env["PATH"] = str(no_fzf_bin)
        else:
            env["PATH"] = f"{self.mock_bin}:{env.get('PATH', '')}"
        if extra:
            env.update(extra)
        return env

    def run_in_shell(
        self, shell: str, cmd: str, stdin_text: str = "", extra_env=None, exclude_fzf: bool = False
    ) -> subprocess.CompletedProcess:
        script = SHELL_SCRIPTS[shell]
        env = self.build_env(extra=extra_env, exclude_fzf=exclude_fzf)
        if shell == "fish":
            full_cmd = f"source '{script}'; {cmd}"
            argv = [shell, "--no-config", "-c", full_cmd]
        else:
            full_cmd = f"source '{script}' && {cmd}"
            argv = [shell, "-c", full_cmd]
        return subprocess.run(
            argv,
            input=stdin_text,
            text=True,
            capture_output=True,
            env=env,
            timeout=15,
        )

    def read_zellij_log(self) -> list:
        if not self.zellij_log.exists():
            return []
        return [l for l in self.zellij_log.read_text(encoding="utf-8").splitlines() if l.strip()]

    def clear_zellij_log(self) -> None:
        if self.zellij_log.exists():
            self.zellij_log.unlink()

    # -------------------------------------------------------------------------
    # AC-UI-002: snap exit-behavior flags and ZCS_EXIT_BEHAVIOR env var
    # -------------------------------------------------------------------------
    def test_ac_ui_002_snap_flags_and_exit_behavior_forwarded(self) -> None:
        for shell in available_shells():
            with self.subTest(shell=shell):
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap work-default")
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()[-1]
                self.assertIn("exit_behavior=shell", log)
                self.assertIn("shell=/bin/bash", log)

                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap --manual --close-on-exit work-close")
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()[-1]
                self.assertIn("auto_enter=false", log)
                self.assertIn("exit_behavior=close", log)

                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap --keep-banner work-banner")
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()[-1]
                self.assertIn("exit_behavior=default", log)

                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    "snap work-env",
                    extra_env={"ZCS_EXIT_BEHAVIOR": "close"},
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()[-1]
                self.assertIn("exit_behavior=close", log)

    # -------------------------------------------------------------------------
    # AC-UI-003: Detailed per-pane post-snap report
    # -------------------------------------------------------------------------
    def test_ac_ui_003_snap_detailed_per_pane_report(self) -> None:
        status = {
            "ok": True,
            "name": "work",
            "enriched": 2,
            "already_pinned": 0,
            "missing_marker": 1,
            "parse_failed": False,
            "panes": [
                {
                    "agent": "agy",
                    "cwd": f"{self.home}/my-project/zellij-claude-restore",
                    "session_id": "5b860dac-1111-2222-3333-444444444444",
                    "status": "enriched",
                },
                {
                    "agent": "claude",
                    "cwd": f"{self.home}/my-project/api-server",
                    "session_id": "a1b2c3d4-5555-6666-7777-888888888888",
                    "status": "enriched",
                },
                {
                    "agent": "claude",
                    "cwd": f"{self.home}/scratch",
                    "session_id": None,
                    "status": "missing_marker",
                },
            ],
        }
        for shell in available_shells():
            with self.subTest(shell=shell):
                res = self.run_in_shell(
                    shell,
                    "snap work",
                    extra_env={"MOCK_STATUS_JSON": json.dumps(status)},
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                out = res.stdout
                self.assertIn("✓ saved snapshot: work", out)
                self.assertIn("• agy", out)
                self.assertIn("~/my-project/zellij-claude-restore", out)
                self.assertIn("(5b860dac…)", out)
                self.assertIn("• claude", out)
                self.assertIn("~/my-project/api-server", out)
                self.assertIn("(a1b2c3d4…)", out)
                self.assertIn("⚠", out)
                self.assertIn("→ Restore: snap-restore work", out)

    # -------------------------------------------------------------------------
    # AC-UI-002: snap-list counts shell-wrapped and direct --resume panes
    # -------------------------------------------------------------------------
    def test_ac_ui_002_snap_list_counts_direct_and_shell_wrapped_panes(self) -> None:
        (self.layouts_dir / "mixed.kdl").write_text(
            'layout {\n'
            '    pane command="claude" {\n'
            '        args "--resume" "a1b2c3d4-1111-2222-3333-444444444444"\n'
            '    }\n'
            '    pane command="/bin/bash" {\n'
            '        args "-ic" "agy --resume 5b860dac-1111-2222-3333-444444444444; exec /bin/bash"\n'
            '    }\n'
            '}\n',
            encoding="utf-8",
        )
        for shell in available_shells():
            with self.subTest(shell=shell):
                res = self.run_in_shell(shell, "snap-list")
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertIn("mixed", res.stdout)
                self.assertIn("2 resumable", res.stdout)

    # -------------------------------------------------------------------------
    # AC-UI-001: snap-restore fixed session, EXITED cleanup, live session A/K/N
    # -------------------------------------------------------------------------
    def test_ac_ui_001_snap_restore_fixed_session_and_exited_cleanup(self) -> None:
        (self.layouts_dir / "alpha.kdl").write_text("layout {\n    pane\n}\n", encoding="utf-8")
        for shell in available_shells():
            with self.subTest(shell=shell):
                # Clean restore (no existing session)
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap-restore alpha")
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertIn("-s alpha --layout alpha", self.read_zellij_log())

                # EXITED session is deleted automatically before restoring
                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    "snap-restore alpha",
                    extra_env={"MOCK_SESSIONS": "alpha [Created 1h ago] (EXITED - attach to resurrect)"},
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()
                self.assertIn("delete-session alpha --force", log)
                self.assertIn("-s alpha --layout alpha", log)

    def test_ac_ui_001_snap_restore_live_session_prompt_a_k_n(self) -> None:
        (self.layouts_dir / "live.kdl").write_text("layout {\n    pane\n}\n", encoding="utf-8")
        live_env = {"MOCK_SESSIONS": "live [Created 5m ago]"}
        for shell in available_shells():
            with self.subTest(shell=shell):
                # [A] Attach
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap-restore live", stdin_text="A\n", extra_env=live_env)
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()
                self.assertIn("attach live", log)
                self.assertNotIn("-s live --layout live", log)

                # [K] Kill & restore
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap-restore live", stdin_text="K\n", extra_env=live_env)
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                log = self.read_zellij_log()
                self.assertIn("kill-session live", log)
                self.assertIn("delete-session live --force", log)
                self.assertIn("-s live --layout live", log)

                # [N] Cancel
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap-restore live", stdin_text="N\n", extra_env=live_env)
                self.assertNotEqual(res.returncode, 0)
                log = self.read_zellij_log()
                self.assertNotIn("attach live", log)
                self.assertNotIn("-s live --layout live", log)

    # -------------------------------------------------------------------------
    # AC-UI-001: UUID conflict detection across direct & shell-wrapped layouts
    # -------------------------------------------------------------------------
    def test_ac_ui_001_snap_restore_uuid_conflict_warning(self) -> None:
        (self.layouts_dir / "busy.kdl").write_text(
            'layout {\n'
            '    pane command="/bin/bash" {\n'
            '        args "-ic" "agy --resume 5b860dac-1111-2222-3333-444444444444; exec /bin/bash"\n'
            '    }\n'
            '}\n',
            encoding="utf-8",
        )
        ps_env = {"MOCK_PS_OUTPUT": "  43210 agy --resume 5b860dac-1111-2222-3333-444444444444"}
        for shell in available_shells():
            with self.subTest(shell=shell):
                # Decline -> cancel
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap-restore busy", stdin_text="n\n", extra_env=ps_env)
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("43210", res.stdout)
                self.assertNotIn("-s busy --layout busy", self.read_zellij_log())

                # Confirm -> proceed
                self.clear_zellij_log()
                res = self.run_in_shell(shell, "snap-restore busy", stdin_text="y\n", extra_env=ps_env)
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertIn("43210", res.stdout)
                self.assertIn("-s busy --layout busy", self.read_zellij_log())

    def test_ac_ui_001_bug_02_uuid_scanner_no_self_match_with_real_ps(self) -> None:
        real_ps = shutil.which("ps")
        if not real_ps:
            self.skipTest("ps binary not available")
        uuid = "9f8e7d6c-1111-2222-3333-444444444444"
        snap_name = f"snap-{uuid}"
        (self.layouts_dir / f"{snap_name}.kdl").write_text(
            'layout {\n'
            '    pane command="/bin/bash" {\n'
            f'        args "-ic" "agy --resume {uuid}; exec /bin/bash"\n'
            '    }\n'
            '}\n',
            encoding="utf-8",
        )
        real_ps_bin = self.root / "real-ps-bin"
        real_ps_bin.mkdir(exist_ok=True)
        ps_dst = real_ps_bin / "ps"
        if not ps_dst.exists():
            os.symlink(real_ps, ps_dst)
        base_env = self.build_env()
        real_ps_path = f"{real_ps_bin}:{base_env['PATH']}"

        for shell in available_shells():
            with self.subTest(shell=shell):
                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    f"snap-restore {snap_name}",
                    stdin_text="n\n",
                    extra_env={"PATH": real_ps_path},
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertNotIn("active agent process(es)", res.stdout)
                self.assertIn(f"-s {snap_name} --layout {snap_name}", self.read_zellij_log())

    # -------------------------------------------------------------------------
    # AC-UI-004: Interactive picker (fzf and numbered fallback)
    # -------------------------------------------------------------------------
    def test_ac_ui_004_snap_restore_picker_fzf_and_numbered_fallback(self) -> None:
        (self.layouts_dir / "first.kdl").write_text("layout {\n    pane\n}\n", encoding="utf-8")
        (self.layouts_dir / "second.kdl").write_text("layout {\n    pane\n}\n", encoding="utf-8")
        for shell in available_shells():
            with self.subTest(shell=shell):
                # fzf picker
                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    "snap-restore",
                    extra_env={"MOCK_FZF_CHOICE": "second"},
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertIn("-s second --layout second", self.read_zellij_log())

                # Numbered menu fallback (fzf excluded from PATH)
                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    "snap-restore",
                    stdin_text="2\n",
                    exclude_fzf=True,
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertIn("Select a snapshot to restore:", res.stdout)
                self.assertIn("-s second --layout second", self.read_zellij_log())

                # Numbered menu cancel with q
                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    "snap-restore",
                    stdin_text="q\n",
                    exclude_fzf=True,
                )
                self.assertNotEqual(res.returncode, 0)
                self.assertEqual(self.read_zellij_log(), [])

    def test_ac_ui_004_bug_01_fzf_preview_renders_snapshot_contents(self) -> None:
        (self.layouts_dir / "mysnap.kdl").write_text(
            'layout {\n'
            '    tab name="work" {\n'
            '        pane command="agy" {\n'
            '            cwd "/home/user/proj"\n'
            '        }\n'
            '    }\n'
            '}\n',
            encoding="utf-8",
        )
        for shell in available_shells():
            with self.subTest(shell=shell):
                preview_file = self.root / f"preview-{shell}.txt"
                if preview_file.exists():
                    preview_file.unlink()
                self.clear_zellij_log()
                res = self.run_in_shell(
                    shell,
                    "snap-restore",
                    extra_env={
                        "MOCK_FZF_CHOICE": "mysnap",
                        "MOCK_FZF_PREVIEW_OUT": str(preview_file),
                    },
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertTrue(preview_file.exists(), "fzf --preview did not execute")
                preview_text = preview_file.read_text(encoding="utf-8")
                self.assertIn('tab name="work"', preview_text)
                self.assertIn('pane command="agy"', preview_text)
                self.assertIn('cwd "/home/user/proj"', preview_text)

    # -------------------------------------------------------------------------
    # AC-UI-005: snap-doctor healthy & degraded states
    # -------------------------------------------------------------------------
    def test_ac_ui_005_snap_doctor_healthy_and_degraded(self) -> None:
        # Degraded first (missing hooks & settings)
        for shell in available_shells():
            with self.subTest(shell=shell, state="degraded"):
                res = self.run_in_shell(shell, "snap-doctor")
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("✗", res.stdout)

        # Now populate a completely healthy environment
        perms = self.home / ".cache" / "zellij" / "permissions.kdl"
        perms.parent.mkdir(parents=True, exist_ok=True)
        perms.write_text(
            f'"{self.plugin_path}" {{\n    ReadApplicationState\n    ChangeApplicationState\n}}\n',
            encoding="utf-8",
        )
        claude_hook = self.home / ".claude" / "hooks" / "zellij-claude-session-marker.py"
        claude_hook.parent.mkdir(parents=True, exist_ok=True)
        claude_hook.write_text("#!/usr/bin/env python3\n", encoding="utf-8")
        claude_settings = self.home / ".claude" / "settings.json"
        claude_settings.write_text(
            json.dumps({"hooks": {"SessionStart": [{"command": str(claude_hook)}]}}),
            encoding="utf-8",
        )
        agy_hook = self.home / ".gemini" / "config" / "hooks" / "zellij-agy-session-marker.py"
        agy_hook.parent.mkdir(parents=True, exist_ok=True)
        agy_hook.write_text("#!/usr/bin/env python3\n", encoding="utf-8")
        agy_hooks_json = self.home / ".gemini" / "config" / "hooks.json"
        agy_hooks_json.write_text(
            json.dumps(
                {
                    "hooks": {
                        "SessionStart": [{"type": "command", "command": f"python3 {agy_hook}"}],
                        "PreInvocation": [{"type": "command", "command": f"python3 {agy_hook}"}],
                    }
                }
            ),
            encoding="utf-8",
        )
        (self.zellij_tmp / "claude-sessions" / "-home-test.session").write_text("uuid-1", encoding="utf-8")
        (self.zellij_tmp / "agy-sessions" / "-home-test.session").write_text("uuid-2", encoding="utf-8")

        for shell in available_shells():
            with self.subTest(shell=shell, state="healthy"):
                res = self.run_in_shell(
                    shell,
                    "snap-doctor",
                    extra_env={"MOCK_SESSIONS": "work [Created 2m ago]"},
                )
                self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
                self.assertIn("✓", res.stdout)
                self.assertNotIn("✗", res.stdout)
                self.assertIn("1 claude, 1 agy", res.stdout)
                self.assertIn("1 running, 0 exited", res.stdout)

    # -------------------------------------------------------------------------
    # AC-006: scripts/snap-prompt.sh (Enter->quicksnap, custom name, EOF)
    # -------------------------------------------------------------------------
    def test_ac_006_snap_prompt_script(self) -> None:
        status = {
            "ok": True,
            "name": "quicksnap",
            "enriched": 1,
            "already_pinned": 0,
            "missing_marker": 0,
            "parse_failed": False,
            "panes": [
                {
                    "agent": "agy",
                    "cwd": f"{self.home}/proj",
                    "session_id": "5b860dac-1111-2222-3333-444444444444",
                    "status": "enriched",
                }
            ],
        }
        env = self.build_env(
            extra={
                "ZCS_PROMPT_SLEEP": "0",
                "MOCK_STATUS_JSON": json.dumps(status),
            }
        )

        # 1. Empty Enter -> defaults to quicksnap
        self.clear_zellij_log()
        res = subprocess.run(
            [str(PROMPT_SCRIPT)],
            input="\n",
            text=True,
            capture_output=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
        self.assertIn("Snapshot name [quicksnap]:", res.stdout)
        self.assertIn("✓ saved snapshot: quicksnap", res.stdout)
        self.assertIn("• agy", res.stdout)
        self.assertIn("→ Restore: snap-restore quicksnap", res.stdout)
        self.assertTrue((self.layouts_dir / "quicksnap.kdl").exists())
        self.assertIn("exit_behavior=shell", self.read_zellij_log()[-1])

        # 2. Custom name
        self.clear_zellij_log()
        res = subprocess.run(
            [str(PROMPT_SCRIPT)],
            input="sprint-42\n",
            text=True,
            capture_output=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
        self.assertIn("✓ saved snapshot: sprint-42", res.stdout)
        self.assertTrue((self.layouts_dir / "sprint-42.kdl").exists())

        # 3. EOF (no newline) -> exits cleanly without saving
        self.clear_zellij_log()
        res = subprocess.run(
            [str(PROMPT_SCRIPT)],
            input="",
            text=True,
            capture_output=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(res.returncode, 0, res.stderr + res.stdout)
        self.assertEqual(self.read_zellij_log(), [])


if __name__ == "__main__":
    unittest.main()
