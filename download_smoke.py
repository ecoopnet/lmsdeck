"""Exercise lms get in nested terminals. No model, server or network needed."""
import fcntl
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import tempfile
import termios

from concurrency_smoke import BINARY, Tui, fixture

FAKE = r'''#!/usr/bin/env python3
from pathlib import Path
import os, sys, termios, time, tty
root = Path(os.environ["HOME"])
if sys.argv[1] == "ls":
    print((root / "models").read_text())
    sys.exit()
if sys.argv[1] == "ps":
    print("[]")
    sys.exit()
assert sys.argv[1:] == ["get", "--select", "vendor/test"]
assert all(os.isatty(fd) for fd in (0, 1, 2))
assert "LMSDECK_API_TOKEN" not in os.environ
assert os.get_terminal_size(1).columns == 80
original = termios.tcgetattr(0)
tty.setraw(0)
os.write(2, b"Choose a variant: Q4 / Q8")
keys = b""
while len(keys) < 4:
    keys += os.read(0, 4-len(keys))
assert keys == b"\x1b[B\r", keys
(root / "selected").write_text("Q8")

def frame(pct, amount, rate, eta, full):
    bar = "\u2588"*full + " "*(23-full)
    return (f"\x1b[?25l\x1b[s\x1b[0K\r\u2819 [{bar}] {pct}% | "
            f"{amount} / 17.35 GB | {rate} MB/s | ETA {eta}          \x1b[u").encode()

# Feed fragments of one frame and many identical refreshes in a single burst.
first = frame("0.77", "133.78 MB", "43.82", "06:37", 0)
for piece in (first[:3], first[3:14], first[14:16], first[16:]):
    os.write(1, piece)
    time.sleep(.01)
for _ in range(65):
    os.write(1, first)
if (root / "fail").exists():
    assert os.read(0, 1) == b"f"
    sys.exit(7)
if (root / "cancel").exists():
    termios.tcsetattr(0, termios.TCSANOW, original)
    (root / "interruptible").touch()
    try:
        time.sleep(15)
    except KeyboardInterrupt:
        (root / "interrupted").touch()
        sys.exit(130)
    raise AssertionError("Ctrl+C was not forwarded")

# No new progress bytes until the parent has resized and redrawn the bar.
for width in (98, 32, 80):
    end = time.monotonic()+8
    while os.get_terminal_size(0).columns != width:
        assert time.monotonic() < end
        time.sleep(.01)
    (root / ("size-"+str(width))).touch()
os.write(1, frame("14.24", "2.47 GB", "64.02", "03:52", 3))
assert os.read(0, 1) == b"n"
os.write(1, b"\x1b[0K\x1b[1G\x1b[?25hAfter download: press Enter")
assert os.read(0, 1) == b"\r"
(root / "done").touch()
'''


def resize(fd, width, height):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", height, width, 0, 0))


class TransferTui(Tui):
    def __init__(self, master):
        super().__init__(master)
        self.output = bytearray()

    def read(self):
        data = os.read(self.fd, 65536)
        self.output.extend(data)
        self.feed(data)

    def snapshot(self):
        while select.select([self.fd], [], [], .06)[0]:
            self.read()
        return "\n".join("".join(row).rstrip() for row in self.cells).strip()

    def check(self, pct, amount, rate, eta):
        self.step("", pct)
        screen = self.snapshot()
        assert screen.count("%") == 1, screen
        for value in ("Downloading", "vendor/test", pct, amount, rate, eta, "Ctrl+C"):
            assert value in screen, (value, screen)
        assert "Choose a variant" not in screen
        assert b"/s | ETA " not in self.output
        assert b"\x1b[?1049l" not in self.output, "leaked output to primary screen"
        width, height = os.get_terminal_size(self.fd)
        for y, row in enumerate(self.cells):
            assert not "".join(row[width:] if y < height else row).strip(), (width, height, y, row)


def exercise(root, scenario):
    env = fixture(root, False)
    env["LMSDECK_API_TOKEN"] = "test-only"
    (root / "lms").write_text(FAKE)
    master, slave = pty.openpty()
    resize(slave, 80, 24)
    proc = subprocess.Popen([BINARY, "--local", "--lang", "en"], stdin=slave, stdout=slave,
                            stderr=slave, env=env)
    os.close(slave)
    try:
        ui = TransferTui(master)
        ui.step("", "q Quit")
        ui.step("i", "Hugging Face")
        (root / scenario).touch()
        ui.step("vendor/test\r", "Choose a variant")
        ui.send("\x1b[B\r")
        first = ("0.77%", "133.78 MB / 17.35 GB", "43.82 MB/s", "06:37")
        ui.check(*first)
        assert (root / "selected").read_text() == "Q8"
        if scenario == "fail":
            ui.step("f", "Download failed.")
            assert "7" in ui.snapshot()
        elif scenario == "cancel":
            ui.wait(lambda _: (root / "interruptible").exists(), "interruptible")
            ui.step("\x03", "Download canceled")
            assert (root / "interrupted").exists()
        else:
            for width, height in ((98, 24), (32, 10), (80, 24)):
                resize(master, width, height)
                ui.wait(lambda _: (root / ("size-" + str(width))).exists(), "resize")
                if width != 80:
                    ui.check(*first)
            ui.check("14.24%", "2.47 GB / 17.35 GB", "64.02 MB/s", "03:52")
            ui.step("n", "After download: press Enter")
            ui.step("\r", "Download command finished")
            assert (root / "done").exists()
        ui.step("\r", "q Quit")
        ui.send("q")
        assert proc.wait(timeout=5) == 0
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=5)
        os.close(master)


if __name__ == "__main__":
    for scenario in ("finish", "cancel", "fail"):
        with tempfile.TemporaryDirectory() as temp:
            exercise(Path(temp).resolve(), scenario)
    print("PASS  interactive picker / split frames / 80-98-32-80 columns / prompt / Ctrl+C / nonzero exit / dashboard")
