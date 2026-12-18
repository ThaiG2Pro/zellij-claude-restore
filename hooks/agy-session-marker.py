#!/usr/bin/env python3
"""Antigravity CLI (agy) SessionStart & PreInvocation hook for zellij-claude-restore.

Records the current Antigravity root conversation UUID in a cwd-keyed marker file
that the zellij-claude-restore WASM plugin reads when it enriches a saved layout.

Why this exact path:
    The plugin runs inside a WASI sandbox where guest ``/tmp`` is mapped to the
    host's ``ZELLIJ_TMP_DIR`` (``/tmp/zellij-<uid>``). The plugin reads
    ``/tmp/agy-sessions/<encoded-cwd>.session`` inside the sandbox, so on the
    host the marker lives at
    ``/tmp/zellij-<uid>/agy-sessions/<encoded-cwd>.session``.

Key design invariants (empirically verified on agy):
    - Registered on BOTH ``SessionStart`` (fires on brand-new chats) and
      ``PreInvocation`` (fires on resumed/switched chats and each turn).
    - Uses ``rootConversationId`` with fallback to ``conversationId`` so
      subagent turns never clobber the root conversation marker.
    - Uses JSON ``cwd`` with fallback to ``workspacePaths[0]`` — NEVER falls
      back to ``os.getcwd()`` because ``agy`` spawns hook processes with cwd
      set to ``~/.gemini/config`` (the hooks.json directory).
    - Skips redundant writes when the existing marker already matches.
    - Writes atomically via ``os.replace``.
    - ALWAYS prints ``{}`` to stdout and exits 0 (agy parses hook stdout
      strictly as protojson).
"""

import json
import os
import sys
from typing import Any, Optional


def default_marker_dir() -> str:
    base = os.environ.get("ZELLIJ_TMP_DIR") or f"/tmp/zellij-{os.getuid()}"
    return os.path.join(base, "agy-sessions")


def extract_session_id(data: Any) -> str:
    if not isinstance(data, dict):
        return ""
    for key in ("rootConversationId", "conversationId"):
        val = data.get(key)
        if isinstance(val, str) and val.strip():
            return val.strip()
    return ""


def extract_cwd(data: Any) -> str:
    if not isinstance(data, dict):
        return ""
    raw_cwd = data.get("cwd")
    if isinstance(raw_cwd, str) and raw_cwd.strip():
        return raw_cwd.strip().rstrip("/")
    workspace_paths = data.get("workspacePaths")
    if isinstance(workspace_paths, list) and workspace_paths:
        first = workspace_paths[0]
        if isinstance(first, str) and first.strip():
            return first.strip().rstrip("/")
    return ""


def record_marker(data: Any, marker_dir: Optional[str] = None) -> bool:
    """Write the marker file if valid and changed. Returns True if written."""
    session_id = extract_session_id(data)
    cwd = extract_cwd(data)
    if not session_id or not cwd:
        return False

    target_dir = marker_dir or default_marker_dir()
    encoded = cwd.replace("/", "-")
    final_path = os.path.join(target_dir, f"{encoded}.session")

    try:
        if os.path.isfile(final_path):
            with open(final_path, "r", encoding="utf-8") as existing:
                if existing.read().strip() == session_id:
                    return False

        os.makedirs(target_dir, exist_ok=True)
        tmp_path = os.path.join(target_dir, f".{encoded}.{os.getpid()}.session.tmp")
        with open(tmp_path, "w", encoding="utf-8") as fh:
            fh.write(session_id)
        os.replace(tmp_path, final_path)
        return True
    except OSError:
        return False


def main() -> None:
    try:
        try:
            data = json.load(sys.stdin)
        except Exception:
            data = None
        if data is not None:
            record_marker(data)
    finally:
        # agy parses hook stdout strictly as protojson — always emit {}.
        sys.stdout.write("{}\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
    sys.exit(0)
