#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/helpers.sh"

setup_test_env
trap cleanup_test_env EXIT

python3 - "${INS_BIN}" "${TEST_ROOT}" <<'PY'
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import sys

ins, root = sys.argv[1], Path(sys.argv[2])
tools = root / "bin"
tools.mkdir()
environment = dict(os.environ, PATH=f"{tools}:{os.environ['PATH']}")
for name in ("XAUTHORITY", "INSTANTWM_BACKEND", "SWAYSOCK", "I3SOCK",
             "HYPRLAND_SOCKET", "HYPRLAND_INSTANCE_SIGNATURE",
             "SSH_CONNECTION", "NOTIFY_SOCKET"):
    environment.pop(name, None)


def executable(name, content):
    path = tools / name
    path.write_text(content)
    path.chmod(0o700)


# Service state remains observable when the capture dependencies are missing.
executable("systemctl", "#!/bin/sh\nexit 0\n")
status = json.loads(subprocess.check_output(
    [ins, "clip", "status", "--output", "json"],
    env=dict(environment, PATH=str(tools), DISPLAY=":42", WAYLAND_DISPLAY=""),
    timeout=5,
))
assert not status["installed"], status
assert status["active"] and status["enabled"] and status["legacy_active"], status

executable("cliphist", '#!/bin/sh\ncat >> "$TEST_ROOT/captured"\n')

if shutil.which("Xvfb") and shutil.which("xclip"):
    with subprocess.Popen(["Xvfb", "-displayfd", "1", "-nolisten", "tcp"],
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as display:
        try:
            assert select.select([display.stdout], [], [], 5)[0], "Xvfb did not start"
            number = display.stdout.readline().strip().decode()
            assert number.isdecimal(), f"Unexpected Xvfb display number {number!r}"
            x11 = dict(environment, DISPLAY=f":{number}", XDG_SESSION_TYPE="x11")
            secret = b"synthetic clipboard secret"
            xclip = ["xclip", "-selection", "clipboard", "-o"]

            def copy_secret(after):
                owner = subprocess.Popen(
                    [ins, "pass", "own-clipboard", "--after", str(after)],
                    env=x11, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                )
                owner.stdin.write(secret)
                owner.stdin.close()
                assert select.select([owner.stdout], [], [], 5)[0], "Owner did not reply"
                if owner.stdout.readline() != b"ready\n":
                    owner.terminate()
                    owner.wait(timeout=5)
                    raise AssertionError("Owner could not acquire the selection")
                return owner

            with copy_secret(5) as first:
                try:
                    assert subprocess.check_output(xclip, env=x11, timeout=5) == secret
                    targets = subprocess.check_output(xclip + ["-t", "TARGETS"], env=x11, timeout=5)
                    assert b"x-kde-passwordManagerHint" in targets.splitlines()
                    # Both watchers see the already-owned selection on startup.
                    for _ in range(2):
                        with subprocess.Popen([ins, "clip", "watch"], env=x11,
                                              stderr=subprocess.PIPE) as watcher:
                            try:
                                assert select.select([watcher.stderr], [], [], 5)[0]
                                assert b"Watching the X11 CLIPBOARD" in watcher.stderr.readline()
                                assert not (root / "captured").exists(), "Secret was stored in history"
                            finally:
                                watcher.terminate()
                    with copy_secret(0) as second:
                        try:
                            assert first.wait(timeout=5) == 0, "Previous owner did not exit"
                            assert subprocess.check_output(xclip, env=x11, timeout=5) == secret
                        finally:
                            second.terminate()
                finally:
                    if first.poll() is None:
                        first.terminate()

            with copy_secret(1) as expiring:
                assert expiring.wait(timeout=4) == 0
            assert subprocess.run(xclip, env=x11, capture_output=True, timeout=5).returncode != 0
        finally:
            display.terminate()
else:
    print("Skipping X11 clipboard selection checks (requires Xvfb and xclip)")

# Verify recovery after a failed migration without changing the user manager.
executable("xclip", "#!/bin/sh\nexit 0\n")
executable("systemctl", """#!/bin/sh
printf '%s\n' "$*" >> "$TEST_ROOT/systemctl.log"
case "$*" in
    '--user show-environment')
        printf '%s\n' 'WAYLAND_DISPLAY=wayland-old' 'XDG_SESSION_TYPE=wayland' 'DISPLAY=:0' ;;
    '--user is-active --quiet ins-clip-x11'|'--user is-active --quiet graphical-session.target')
        exit 0 ;;
    '--user is-active --quiet '*|'--user is-enabled --quiet '*|'--user start ins-clip')
        exit 1 ;;
esac
""")
unit = Path(environment["XDG_CONFIG_HOME"]) / "systemd/user/ins-clip-x11.service"
unit.parent.mkdir(parents=True)
unit.write_text("[Unit]\nDescription=Test legacy clipboard service\n")
migration = subprocess.run([ins, "clip", "enable"],
                           env=dict(environment, DISPLAY=":42", XDG_SESSION_TYPE="x11"),
                           capture_output=True, timeout=5)
assert migration.returncode != 0 and b"Failed to start service 'ins-clip'" in migration.stderr
calls = (root / "systemctl.log").read_text().splitlines()
assert "--user set-environment DISPLAY=:42 XDG_SESSION_TYPE=x11" in calls, calls
assert "--user unset-environment WAYLAND_DISPLAY" in calls, calls
steps = ["--user stop ins-clip-x11", "--user start ins-clip",
         "--user stop ins-clip", "--user start ins-clip-x11"]
assert [call for call in calls if call in steps] == steps, calls
assert all(not call.startswith("--user disable") for call in calls), calls
assert unit.is_file(), "Failed migration deleted the legacy unit"
PY
