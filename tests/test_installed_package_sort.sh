#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

# Native manager selection uses the host distribution.
source /etc/os-release
case "${ID:-}" in
arch | instantos | artix | manjaro | endeavouros | steamos) ;;
*)
	echo "Skipping installed package sorting test on a non-Pacman distribution."
	exit 0
	;;
esac
if ! command -v fzf >/dev/null 2>&1; then
	echo "Skipping installed package sorting test because fzf is not installed."
	exit 0
fi

export REAL_FZF="$(command -v fzf)"
setup_test_env
trap cleanup_test_env EXIT

python3 - <<'PY'
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import signal
import socket
import struct
import termios
import time

root = Path(os.environ["TEST_ROOT"])
binary = os.environ["INS_BIN"]
tools = root / "tools"
tools.mkdir()
os.environ.update(PATH=f'{tools}:{os.environ["PATH"]}', TERM="xterm-256color")

for name, script in {
    "pacman": """case "${1:-}" in
        -Qq) printf '%s\n' app-alpha app-middle app-zeta utility zero-meta ;;
        -Qi) : ;;
        *) echo "$*" >>"$TEST_ROOT/unexpected-pacman"; exit 1 ;;
    esac""",
    "pacman-conf": """printf 'read\n' >>"$TEST_ROOT/metadata-reads"
    printf '%s/db\n' "$TEST_ROOT" """,
}.items():
    path = tools / name
    path.write_text(f"#!/bin/sh\n{script}\n")
    path.chmod(0o755)

for name, (size, installed_at) in {
    "app-alpha": (10, 300),
    "app-middle": (9000, 500),
    "app-zeta": (5000000, 300),
    "utility": (5000000, 600),
    "zero-meta": (None, None),
}.items():
    package_dir = root / "db" / "local" / f"{name}-1-1"
    package_dir.mkdir(parents=True)
    desc = f"%NAME%\n{name}\n\n%VERSION%\n1-1\n\n"
    if size is not None:
        desc += f"%SIZE%\n{size}\n\n"
    if installed_at is not None:
        desc += f"%INSTALLDATE%\n{installed_at}\n\n"
    (package_dir / "desc").write_text(desc)

fzf = tools / "fzf"
fzf.write_text("""#!/usr/bin/env python3
import os
from pathlib import Path
import sys

args = sys.argv[1:]
root = Path(os.environ["TEST_ROOT"])
log = root / "menus"
header = args[args.index("--header") + 1] if "--header" in args else ""
if "Manage Installed Packages" in header or "Sort Installed Packages" in header:
    existing = next((arg.split("=", 1)[1] for arg in args if arg.startswith("--listen=")), None)
    if existing:
        path, kind = existing, "live"
        assert "--no-sort" in args
    else:
        index = len(log.read_text().splitlines()) if log.exists() else 0
        path = str(root / f"fzf-{index}.sock")
        kind = "chooser" if "Sort Installed Packages" in header else "stream"
        args.append(f"--listen={path}")
    with log.open("a") as out:
        print(kind, path, file=out)
os.execv(os.environ["REAL_FZF"], [os.environ["REAL_FZF"], *args])
""")
fzf.chmod(0o755)


def request(path, action=None):
    with socket.socket(socket.AF_UNIX) as connection:
        connection.settimeout(0.5)
        connection.connect(path)
        if action is None:
            connection.sendall(b"GET /?limit=20 HTTP/1.0\r\n\r\n")
        else:
            data = action.encode()
            connection.sendall(
                b"POST / HTTP/1.0\r\nContent-Length: %d\r\n\r\n" % len(data) + data
            )
        response = connection.makefile("rb").read()
    headers, _, body = response.partition(b"\r\n\r\n")
    assert b" 200 " in headers, response
    return json.loads(body) if action is None else None


child, terminal = pty.fork()
if child == 0:
    fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 124, 0, 0))
    os.execv(binary, [
        binary, "--no-color", "settings", "internal-apply",
        "--setting-id", "system.manage_installed_packages",
    ])


def wait_menu(index, kind, condition):
    screen = b""
    last = None
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if select.select([terminal], [], [], 0.05)[0]:
            try:
                screen += os.read(terminal, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                break
        log = root / "menus"
        started = log.read_text().splitlines() if log.exists() else []
        if len(started) > index:
            actual, path = started[index].split()
            assert actual == kind, started
            try:
                last = request(path)
            except (OSError, ValueError):
                continue
            if condition(last):
                return path, last
    raise AssertionError(f"Menu {index} ({kind}) was not ready. State: {last!r}\n{screen[-3000:]!r}")


def names(state, key="matches"):
    return [row["text"].split("\x1f", 1)[0].split("\t")[-1]
            if "\x1f" in row["text"] else row["text"].split("\t")[1]
            for row in state[key]]


def focus(state):
    return names({"matches": [state["current"]]})[0] if state["current"] else None


def choose(index, text):
    chooser, _ = wait_menu(index, "chooser", lambda state: len(state["matches"]) == 5)
    request(chooser, f"change-query({text})")
    wait_menu(index, "chooser", lambda state: len(state["matches"]) == 1)
    os.write(terminal, b"\r")


try:
    menu, _ = wait_menu(0, "stream", lambda state: len(state["matches"]) == 5)
    assert not (root / "metadata-reads").exists()
    request(menu, "pos(2)+select+pos(4)+select+change-query(app)")
    wait_menu(0, "stream", lambda state: len(state["matches"]) == 3)
    request(menu, "pos(1)")
    wait_menu(0, "stream", lambda state: focus(state) == "app-alpha")

    def restored(state):
        return state["query"] == "app" and focus(state) == "app-alpha" and len(state["selected"]) == 2

    os.write(terminal, b"\x13")  # Ctrl+S
    choose(1, "Name")
    menu, state = wait_menu(2, "stream", restored)
    assert not state["sort"], state
    assert names(state) == ["app-alpha", "app-middle", "app-zeta"], state
    assert set(names(state, "selected")) == {"app-middle", "utility"}, state
    assert not (root / "metadata-reads").exists()

    os.write(terminal, b"\x13")
    choose(3, "Installed size")
    menu, state = wait_menu(4, "live", restored)
    assert names(state) == ["app-zeta", "app-middle", "app-alpha"], state
    assert set(names(state, "selected")) == {"app-middle", "utility"}, state
    request(menu, "clear-query")
    _, state = wait_menu(4, "live", lambda state: len(state["matches"]) == 5)
    assert names(state) == ["app-zeta", "utility", "app-middle", "app-alpha", "zero-meta"], state
    request(menu, "change-query(app)")
    wait_menu(4, "live", lambda state: len(state["matches"]) == 3)
    request(menu, "pos(3)")
    wait_menu(4, "live", restored)

    os.write(terminal, b"\x13")
    chooser, _ = wait_menu(5, "chooser", lambda state: len(state["matches"]) == 5)
    request(chooser, "abort")
    menu, _ = wait_menu(6, "live", restored)
    assert (root / "metadata-reads").read_text().splitlines() == ["read"]

    os.write(terminal, b"\x13")
    choose(7, "upgraded")
    menu, state = wait_menu(8, "live", restored)
    assert names(state) == ["app-middle", "app-alpha", "app-zeta"], state
    assert set(names(state, "selected")) == {"app-middle", "utility"}, state
    request(menu, "clear-query")
    _, state = wait_menu(8, "live", lambda state: len(state["matches"]) == 5)
    assert names(state) == ["utility", "app-middle", "app-alpha", "app-zeta", "zero-meta"], state
    request(menu, "change-query(app)")
    wait_menu(8, "live", lambda state: len(state["matches"]) == 3)
    request(menu, "pos(2)")
    wait_menu(8, "live", restored)
    assert (root / "metadata-reads").read_text().splitlines() == ["read"]

    os.write(terminal, b"\x13")
    choose(9, "Default")
    menu, state = wait_menu(10, "stream", restored)
    assert state["sort"], state
    assert set(names(state, "selected")) == {"app-middle", "utility"}, state
    assert (root / "metadata-reads").read_text().splitlines() == ["read"]

    def no_matches(state):
        return state["query"] == "no-such-package" and not state["matches"] and not state["selected"]

    request(menu, "clear-query")
    wait_menu(10, "stream", lambda state: len(state["matches"]) == 5)
    request(menu, "deselect-all+change-query(no-such-package)")
    wait_menu(10, "stream", no_matches)
    os.write(terminal, b"\x13")
    choose(11, "Installed size")
    menu, _ = wait_menu(12, "live", no_matches)
    assert (root / "metadata-reads").read_text().splitlines() == ["read"]
    request(menu, "abort")
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        pid, status = os.waitpid(child, os.WNOHANG)
        if pid:
            child = None
            assert os.waitstatus_to_exitcode(status) == 0, status
            break
        time.sleep(0.05)
    else:
        raise AssertionError("Package manager did not exit after Escape")
    assert not (root / "unexpected-pacman").exists()
finally:
    if child is not None:
        try:
            os.killpg(child, signal.SIGKILL)
        except ProcessLookupError:
            pass
        os.waitpid(child, 0)
    os.close(terminal)

print("Installed package ordering and streaming/live selection handoff passed")
PY
