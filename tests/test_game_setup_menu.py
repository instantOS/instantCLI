"""Exercise background repository and local discovery updates in the game menus."""
import base64
import errno
import fcntl
import os
from pathlib import Path
import pty
import re
import select
import shutil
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

# Restic's rclone/sftp backends hand the terminal's foreground group to a
# helper process. Shadow restic with a wrapper that performs the same handoff
# only while it shares the foreground group with the menu, reproducing the
# SIGTTOU suspension unless the repository listing runs in its own group.
real_restic = shutil.which("restic")
tools = root / "tools"
tools.mkdir()
stealing_restic = tools / "restic"
stealing_restic.write_text(
    f"""#!/usr/bin/env python3
import os, signal, sys, time
marker = {str(root / "restic-called")!r}
if "snapshots" in sys.argv:
    with open(marker, "a") as log:
        log.write("snapshots\\n")
    try:
        tty = os.open("/dev/tty", os.O_RDWR)
        foreground = os.tcgetpgrp(tty)
        with open(marker, "a") as log:
            log.write(f"pgrp={{os.getpgrp()}} fg={{foreground}}\\n")
        if foreground == os.getpgrp():
            signal.signal(signal.SIGTTIN, signal.SIG_IGN)
            signal.signal(signal.SIGTTOU, signal.SIG_IGN)
            child = os.fork()
            if child == 0:
                os.setpgid(0, 0)
                time.sleep(5.0)
                os._exit(0)
            os.tcsetpgrp(tty, child)
            os.waitpid(child, 0)
            os.tcsetpgrp(tty, foreground)
    except OSError:
        pass
os.execv({real_restic!r}, [{real_restic!r}] + sys.argv[1:])
"""
)
stealing_restic.chmod(0o755)
os.environ["PATH"] = f"{tools}:{os.environ['PATH']}"

child, terminal = pty.fork()
if child == 0:
    fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 110, 0, 0))
    attributes = termios.tcgetattr(0)
    attributes[3] |= termios.TOSTOP
    termios.tcsetattr(0, termios.TCSANOW, attributes)
    os.execve(binary, [binary, "--no-color", "game", "menu"], os.environ)

try:
    wait_for(terminal, b"Game Menu")
    # Let fzf finish installing its terminal before the first key. A slow or
    # busy host can miss the very first Enter, so retry until the picker opens,
    # but fail immediately if the job is stopped or exits.
    time.sleep(1.5)
    screen = b""
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        os.write(terminal, b"\r")
        screen += drain(terminal, 1.0)
        state = (
            Path(f"/proc/{child}/stat")
            .read_text(errors="replace")
            .rsplit(")", 1)[1]
            .split()[0]
        )
        if state in ("T", "t"):
            raise AssertionError(
                f"Set Up Games was stopped (state {state}); a background restic "
                "took the terminal foreground group"
            )
        done, status = os.waitpid(child, os.WNOHANG)
        if done == child:
            raise AssertionError(
                f"Set Up Games exited early: {os.waitstatus_to_exitcode(status)}.\n"
                + plain(screen)[-2000:].decode(errors="replace")
            )
        if b"Scan a directory" in plain(screen):
            break
    else:
        raise AssertionError(
            "Set Up Games did not open.\n"
            + plain(screen)[-2000:].decode(errors="replace")
        )
    # Let local discovery reach the manifest refresh and the repository lookup
    # run. The menu must stay usable and quiet while they work. Send redraws
    # during the window in which a terminal-stealing restic would make fzf a
    # background process; without process-group isolation this stops the job.
    screen = b""
    end = time.monotonic() + 3.0
    while time.monotonic() < end:
        os.write(terminal, b"\x1b[B")
        screen += drain(terminal, 0.2)
        os.write(terminal, b"\x1b[A")
        screen += drain(terminal, 0.2)
    assert (root / "restic-called").exists(), "fake restic never listed snapshots"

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


def verify_live_local_chooser():
    # Hold discovery inside a fake Steam manifest read until the chooser is open.
    # Publish a regular manifest before releasing the read so later passes can
    # scan the same fixture without blocking.
    manifest = steam / "appmanifest_67890.acf"
    os.mkfifo(manifest)
    title = b"Example Backup"
    saves = root / "example-saves"
    saves.mkdir()
    (saves / "slot").write_text("fixture")
    subprocess.run(
        [
            real_restic, "-r", str(repo), "backup", "--tag", "instantgame",
            "--tag", base64.b64encode(title).decode(),
            "--tag", "instantgame-steam:67890", str(saves),
        ],
        env={**os.environ, "RESTIC_PASSWORD": "testing"},
        check=True,
        capture_output=True,
    )

    child, terminal = pty.fork()
    if child == 0:
        fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 124, 0, 0))
        os.execve(binary, [binary, "--no-color", "game", "setup"], os.environ)

    try:
        wait_for(terminal, b"Repository checked")
        os.write(terminal, title.lower())
        drain(terminal, 0.6)
        os.write(terminal, b"\r")
        screen = wait_for(terminal, b"Local installation for Example Backup")
        screen += drain(terminal, 0.3)
        assert b"Looking for local games" in plain(screen)
        assert b"Continue with manual setup" in plain(screen)
        assert b"Wait for local discovery" not in plain(screen)

        payload = b'"AppState"\n{\n"appid" "67890"\n"name" "Detected Example"\n}\n'
        deadline = time.monotonic() + 8
        while True:
            try:
                writer = os.open(manifest, os.O_WRONLY | os.O_NONBLOCK)
                break
            except OSError as error:
                if error.errno != errno.ENXIO or time.monotonic() >= deadline:
                    raise
                time.sleep(0.05)
        try:
            manifest.unlink()
            manifest.write_bytes(payload)
            os.write(writer, payload)
        finally:
            os.close(writer)

        # Discovery may have to download the Ludusavi manifest after the release;
        # the 18 MB download can take tens of seconds on a slow connection.
        screen = wait_for(
            terminal,
            b"Confirm which installation belongs to this backup.",
            timeout=60,
        )
        screen += drain(terminal, 0.3)
        assert b"Detected Example" in plain(screen), "late installation did not appear"
        # A late Steam match should stay available for selection. Escape should
        # still go back to the main picker, before any setup is performed.
        os.write(terminal, b"\x1b")
        wait_for(terminal, b"Set Up Games")
    finally:
        os.close(terminal)
        try:
            os.kill(child, signal.SIGTERM)
        except ProcessLookupError:
            pass
        os.waitpid(child, 0)

    print("Local chooser kept manual setup available and displayed a late match in place")


verify_live_local_chooser()
