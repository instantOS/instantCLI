#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

if ! command -v fzf >/dev/null 2>&1; then
	echo "Skipping live history menu tests because fzf is not installed."
	exit 0
fi

setup_test_env
trap cleanup_test_env EXIT
export INS_BIN TERM=xterm-256color

python3 - <<'PY'
from contextlib import contextmanager
import errno
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import signal
import sqlite3
import struct
import subprocess
import termios
import time

root = Path(os.environ["TEST_ROOT"])
binary = os.environ["INS_BIN"]
escapes = rb"\x1b\[[0-?]*[ -/]*[@-~]"


def wait_for(terminal, *expected):
    data = b""
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if not select.select([terminal], [], [], 0.1)[0]:
            continue
        try:
            data += os.read(terminal, 65536)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            break
        plain = re.sub(escapes, b"", data)
        if all(needle in plain for needle in expected):
            return
    raise AssertionError(f"Missing {expected!r} in terminal output: {data[-3500:]!r}")


@contextmanager
def menu(command):
    child, terminal = pty.fork()
    if child == 0:
        fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 110, 0, 0))
        os.execv(binary, [binary, "--no-color", command])
    try:
        yield terminal
        os.write(terminal, b"\x1b")
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            pid, status = os.waitpid(child, os.WNOHANG)
            if pid:
                child = None
                assert status == 0, status
                return
            time.sleep(0.05)
        raise AssertionError(f"{command} did not close on Escape")
    finally:
        if child is not None:
            os.kill(child, signal.SIGKILL)
            os.waitpid(child, 0)
        os.close(terminal)


subprocess.run([binary, "notify", "count"], check=True, stdout=subprocess.DEVNULL)
with sqlite3.connect(Path(os.environ["XDG_DATA_HOME"]) / "instant/notifications.db") as db:
    insert = "INSERT INTO notifications (timestamp, app_name, title, body) VALUES ('2026-01-01', 'Test', ?, '')"
    db.execute(insert, ("match original notification",))
    db.commit()
    with menu("notify") as terminal:
        wait_for(terminal, b"match original notification", b"1 unread")
        os.write(terminal, b"match")
        wait_for(terminal, b"> match")
        db.execute(insert, ("match incoming notification",))
        db.commit()
        wait_for(terminal, b"match incoming notification", b"2 unread")
        os.write(terminal, b"\x15")  # Ctrl+U toggles the focused row.
        wait_for(terminal, b"1 unread")
        assert db.execute("SELECT read FROM notifications ORDER BY id").fetchall() == [(1,), (0,)]

tools = root / "tools"
tools.mkdir()
for name, script in {
    "xclip": "exit 0",
    "systemctl": "exit 0",
    "cliphist": """case "$1" in
    list) cat "$TEST_ROOT/clipboard" ;;
    delete)
        cut -f1 > "$TEST_ROOT/deleted"
        awk -F '\t' -v id="$(cat "$TEST_ROOT/deleted")" '$1 != id' "$TEST_ROOT/clipboard" > "$TEST_ROOT/remaining"
        mv "$TEST_ROOT/remaining" "$TEST_ROOT/clipboard"
        ;;
    decode) cat ;;
    esac""",
}.items():
    path = tools / name
    path.write_text(f"#!/bin/sh\n{script}\n")
    path.chmod(0o755)
os.environ.update(PATH=f'{tools}:{os.environ["PATH"]}', DISPLAY=":99")

clipboard = root / "clipboard"
clipboard.write_text("1\tmatch original clipboard item\n")
with menu("clip") as terminal:
    wait_for(terminal, b"match original clipboard item", b"1 entry")
    os.write(terminal, b"match")
    wait_for(terminal, b"> match")
    new_list = root / "clipboard.new"
    new_list.write_text("2\tmatch incoming clipboard item\n1\tmatch original clipboard item\n")
    new_list.replace(clipboard)
    wait_for(terminal, b"match incoming clipboard item", b"2 entries")
    os.write(terminal, b"\x04")  # Ctrl+D deletes the focused row.
    wait_for(terminal, b"1 entry")
    assert (root / "deleted").read_text() == "1\n"

print("Live history arrivals, counts, and focus verified")
PY
