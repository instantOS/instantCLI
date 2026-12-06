"""Exercise the game menu -> Set Up Games path and assert the terminal stays clean."""
import errno
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import signal
import struct
import subprocess
import termios
import time

root = Path(os.environ["TEST_ROOT"])
binary = os.environ["INS_BIN"]
pattern = rb"\x1b\[[0-?]*[ -/]*[@-~]"


def plain(data):
    return re.sub(pattern, b"", data)


def drain(fd, seconds):
    data = b""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if not select.select([fd], [], [], 0.05)[0]:
            continue
        try:
            data += os.read(fd, 65536)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            break
    return data


def wait_for(fd, needle, timeout=10):
    data = b""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if not select.select([fd], [], [], 0.1)[0]:
            continue
        try:
            data += os.read(fd, 65536)
        except OSError as error:
            if error.errno != errno.EIO:
                raise
            break
        if needle in plain(data):
            return data
    raise AssertionError(
        f"Timed out waiting for {needle!r}. Last screen:\n"
        + plain(data)[-2000:].decode(errors="replace")
    )


# A fake Steam prefix makes the local scan exercise the Ludusavi manifest
# download, which used to draw a progress bar underneath the live menu.
steam = Path(os.environ["HOME"]) / ".local/share/Steam/steamapps"
prefix = steam / "compatdata/12345/pfx/drive_c/users/steamuser"
prefix.mkdir(parents=True)
(steam / "appmanifest_12345.acf").write_text(
    '"AppState"\n{\n"appid" "12345"\n"name" "Sable"\n}\n'
)

repo = root / "repo"
repo.mkdir()
subprocess.run(
    [binary, "--no-color", "game", "init", "--repo", str(repo), "--password", "testing"],
    env=os.environ,
    check=True,
    capture_output=True,
)

child, terminal = pty.fork()
if child == 0:
    fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 110, 0, 0))
    os.execve(binary, [binary, "--no-color", "game", "menu"], os.environ)

try:
    wait_for(terminal, b"Game Menu")
    # Let fzf finish installing its terminal before the first key. A slow or
    # busy host can miss the very first Enter, so verify the picker actually
    # opened before proceeding.
    time.sleep(1.5)
    screen = b""
    for _ in range(3):
        os.write(terminal, b"\r")
        screen += drain(terminal, 3.0)
        if b"Scan a directory" in plain(screen):
            break
    else:
        stat = Path(f"/proc/{child}/stat").read_text(errors="replace")
        done, status = os.waitpid(child, os.WNOHANG | os.WUNTRACED)
        raise AssertionError(
            f"Set Up Games did not open (wait={done}/{status}, stat={stat}).\n"
            + plain(screen)[-2000:].decode(errors="replace")
        )
    # Let local discovery reach the manifest refresh and the repository lookup
    # run. The menu must stay usable and quiet while they work.
    screen += drain(terminal, 3.0)

    done, status = os.waitpid(child, os.WNOHANG)
    assert done == 0, f"setup menu exited early: {os.waitstatus_to_exitcode(status)}"
    state = Path(f"/proc/{child}/stat").read_text().rsplit(")", 1)[1].split()[0]
    assert state not in ("T", "t"), f"setup menu was stopped (state {state})"
    assert b"Ludusavi" not in plain(screen) and b"Downloading manifest" not in plain(
        screen
    ), "background discovery drew on the terminal"

    os.write(terminal, b"\x1b")
    drain(terminal, 1.0)
    os.write(terminal, b"\x1b")
    end = time.monotonic() + 8
    while time.monotonic() < end:
        done, status = os.waitpid(child, os.WNOHANG)
        if done == child:
            break
        drain(terminal, 0.1)
    else:
        os.killpg(os.getpgid(child), signal.SIGKILL)
        os.waitpid(child, 0)
        raise AssertionError("game menu did not exit after Escape")
    assert os.waitstatus_to_exitcode(status) == 0, os.waitstatus_to_exitcode(status)
finally:
    os.close(terminal)

print("Game setup menu opened, stayed responsive, and wrote nothing to the terminal")
