#!/usr/bin/env python3
"""Unit tests for hooks/agy-session-marker.py (AC-004)."""

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

HOOK_PATH = Path(__file__).resolve().parent / "agy-session-marker.py"


def _load_hook_module():
    spec = importlib.util.spec_from_file_location("agy_session_marker", HOOK_PATH)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


hook = _load_hook_module()


class TestAgySessionMarker(unittest.TestCase):
    def _run_hook(self, stdin_text: str, tmp_dir: str, cwd: str | None = None):
        env = os.environ.copy()
        env["ZELLIJ_TMP_DIR"] = tmp_dir
        return subprocess.run(
            [sys.executable, str(HOOK_PATH)],
            input=stdin_text,
            text=True,
            capture_output=True,
            env=env,
            cwd=cwd,
            check=False,
        )

    def test_ac_004_writes_root_conversation_id_and_outputs_empty_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            payload = {
                "rootConversationId": "root-uuid-1234",
                "conversationId": "subagent-uuid-9999",
                "cwd": "/home/user/my-project/",
            }
            proc = self._run_hook(json.dumps(payload), tmp)
            self.assertEqual(proc.returncode, 0)
            self.assertEqual(proc.stdout.strip(), "{}")

            marker = Path(tmp) / "agy-sessions" / "-home-user-my-project.session"
            self.assertTrue(marker.is_file())
            self.assertEqual(marker.read_text(encoding="utf-8"), "root-uuid-1234")

    def test_ac_004_falls_back_to_conversation_id_when_root_missing(self):
        with tempfile.TemporaryDirectory() as tmp:
            payload = {
                "conversationId": "conv-uuid-5678",
                "cwd": "/home/user/app",
            }
            proc = self._run_hook(json.dumps(payload), tmp)
            self.assertEqual(proc.returncode, 0)
            self.assertEqual(proc.stdout.strip(), "{}")

            marker = Path(tmp) / "agy-sessions" / "-home-user-app.session"
            self.assertEqual(marker.read_text(encoding="utf-8"), "conv-uuid-5678")

    def test_ac_004_falls_back_to_workspace_paths_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            payload = {
                "rootConversationId": "root-ws-0001",
                "workspacePaths": ["/home/user/ws-one/", "/home/user/ws-two"],
            }
            proc = self._run_hook(json.dumps(payload), tmp)
            self.assertEqual(proc.returncode, 0)
            self.assertEqual(proc.stdout.strip(), "{}")

            marker = Path(tmp) / "agy-sessions" / "-home-user-ws-one.session"
            self.assertTrue(marker.is_file())
            self.assertEqual(marker.read_text(encoding="utf-8"), "root-ws-0001")

    def test_ac_004_never_falls_back_to_os_getcwd(self):
        with tempfile.TemporaryDirectory() as tmp:
            with tempfile.TemporaryDirectory() as fake_config_dir:
                payload = {
                    "rootConversationId": "root-no-cwd-0002",
                }
                proc = self._run_hook(json.dumps(payload), tmp, cwd=fake_config_dir)
                self.assertEqual(proc.returncode, 0)
                self.assertEqual(proc.stdout.strip(), "{}")

                agy_dir = Path(tmp) / "agy-sessions"
                self.assertFalse(
                    agy_dir.exists(),
                    "must NOT write a marker using os.getcwd() when cwd and workspacePaths are absent",
                )

    def test_ac_004_skips_redundant_write_when_marker_unchanged(self):
        with tempfile.TemporaryDirectory() as tmp:
            marker_dir = os.path.join(tmp, "agy-sessions")
            payload = {
                "rootConversationId": "stable-uuid-0003",
                "cwd": "/home/user/repo",
            }
            wrote_first = hook.record_marker(payload, marker_dir=marker_dir)
            self.assertTrue(wrote_first)

            marker = Path(marker_dir) / "-home-user-repo.session"
            old_mtime = marker.stat().st_mtime_ns
            time.sleep(0.02)

            wrote_second = hook.record_marker(payload, marker_dir=marker_dir)
            self.assertFalse(wrote_second)
            self.assertEqual(marker.stat().st_mtime_ns, old_mtime)

            # Updating to a new conversation ID writes the new value
            payload_updated = {
                "rootConversationId": "new-uuid-0004",
                "cwd": "/home/user/repo",
            }
            wrote_third = hook.record_marker(payload_updated, marker_dir=marker_dir)
            self.assertTrue(wrote_third)
            self.assertEqual(marker.read_text(encoding="utf-8"), "new-uuid-0004")

    def test_ac_004_malformed_and_empty_stdin_always_emit_empty_json_and_exit_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            for bad_input in ("", "not json {{{", "[]", "null", "{}"):
                proc = self._run_hook(bad_input, tmp)
                self.assertEqual(proc.returncode, 0, f"failed on input={bad_input!r}")
                self.assertEqual(
                    proc.stdout.strip(), "{}", f"wrong stdout on input={bad_input!r}"
                )

    def test_ac_004_no_leftover_tmp_files_after_atomic_write(self):
        with tempfile.TemporaryDirectory() as tmp:
            payload = {
                "rootConversationId": "atomic-uuid-0005",
                "cwd": "/home/user/atomic",
            }
            proc = self._run_hook(json.dumps(payload), tmp)
            self.assertEqual(proc.returncode, 0)
            agy_dir = Path(tmp) / "agy-sessions"
            files = [p.name for p in agy_dir.iterdir()]
            self.assertEqual(files, ["-home-user-atomic.session"])


if __name__ == "__main__":
    unittest.main()
