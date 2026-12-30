"""Drive multiple real TUIs against a disposable lms and a loopback REST API."""
import codecs
import contextlib
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import struct
import subprocess
import tempfile
import termios
import threading
import time
import unicodedata
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BINARY = Path(os.getenv("LMSDECK_TEST_BIN", "target/release/lmsdeck")).resolve()
ALPHA, BETA = (dict(type="llm", modelKey=k, path="vendor/" + k, maxContextLength=8192)
               for k in ("alpha", "beta"))
ACTIVE = dict(ALPHA, identifier="alpha", status="idle", queued=0, parallel=1, contextLength=4096)
BUSY = "Another lmsdeck is making changes"
STALE = "Another lmsdeck made changes"
FAKE = r"""#!/usr/bin/env python3
import json, os, sys, time
from pathlib import Path
os.chdir(os.environ['HOME'])
op, *args = sys.argv[1:]
state = Path('active')
models = json.loads(Path('models').read_text())
active = json.loads(state.read_text())
def record(line):
    with open('log', 'a') as stream:
        print(line, file=stream)
def event(name):
    flag = Path(name)
    if not flag.exists():
        return False
    flag.unlink()
    return True
def save(rows):
    state.write_text(json.dumps(rows))
def gui():
    save([dict(models[1], identifier='gui', contextLength=8192, parallel=1, status='generating', queued=0)])
    record('gui')
def barrier():
    if Path('hold').exists():
        Path('started').touch()
        end = time.monotonic() + 15
        while Path('hold').exists():
            assert time.monotonic() < end
            time.sleep(.02)
if op == 'ls':
    print(json.dumps(models))
elif op == 'ps':
    print(json.dumps(active))
    if event('opencode'):
        active[0].update(status='generating', queued=1)
        save(active)
        record('opencode')
    elif event('gui-after-read'):
        gui()
    elif event('replace-file'):
        models[1]['path'] = 'vendor/replacement'
        Path('models').write_text(json.dumps(models))
elif op == 'unload':
    record('unload ' + args[0])
    assert args == ['alpha']
    save([])
    if event('jit'):
        save([dict(active[0], identifier='jit')])
    if event('after-unload'):
        Path('gui-after-read').touch()
elif op == 'load' and '--estimate-only' in args:
    if args[0] == 'alpha' and event('during-restore'):
        gui()
    if args[0]=='alpha' and event('warn-restore'):
        print('Estimate: This model will fail to load.')
        sys.exit(0)
    print('Estimated GPU Memory: 1.0 GiB')
    print('Estimated Total Memory: 1.0 GiB')
    print('Estimate: This model may be loaded based on your resource guardrails settings.')
elif op == 'load':
    key = args[0]
    record('load ' + key)
    barrier()
    if event('fail-warn'):
        Path('warn-restore').touch()
        sys.exit(1)
    if event('fail'):
        Path('during-restore').touch()
        sys.exit(1)
    row = next(x for x in models if x['modelKey'] == key)
    row.update(identifier=key, parallel=int(args[args.index('--parallel') + 1]),
               contextLength=int(args[args.index('-c') + 1]), status='idle', queued=0)
    save(active + [row])
    if event('post-change'):
        gui()
else:
    raise ValueError(op)
"""


class Tui:
    def __init__(self, master):
        self.fd = master
        self.decoder = codecs.getincrementaldecoder("utf-8")()
        self.pending = ""
        self.cells = [[" "] * 126 for _ in range(32)]
        self.x = self.y = 0

    def read(self):
        self.feed(os.read(self.fd, 65536))

    def feed(self, raw):
        # Ratatui sends only changed cells. Retain unchanged characters when
        # comparing the screen with a full message, including after a dialog.
        data = self.pending + self.decoder.decode(raw)
        self.pending = ""
        i = 0
        while i < len(data):
            ch = data[i]
            if ch == "\x1b":
                seq = re.match(r"\x1b\[([0-9;:?]*)([a-zA-Z])", data[i:])
                if not seq:
                    self.pending = data[i:]
                    break
                args, op = seq.groups()
                i += seq.end()
                if op in ("H", "f"):
                    row, col = (args.split(";") + ["", ""])[:2]
                    self.y, self.x = int(row or 1) - 1, int(col or 1) - 1
                elif op == "J" and args == "2":
                    self.cells = [[" "] * 126 for _ in range(32)]
                continue
            if ch.isprintable() and self.y in range(32) and self.x in range(126):
                self.cells[self.y][self.x] = ch
                self.x += 1
                if unicodedata.east_asian_width(ch) in ("W", "F") and self.x < 126:
                    self.cells[self.y][self.x] = ""
                    self.x += 1
            i += 1

    def send(self, keys):
        os.write(self.fd, keys.encode())

    def wait(self, predicate, expected):
        end = time.monotonic() + 10
        while time.monotonic() < end:
            if select.select([self.fd], [], [], .05)[0]:
                self.read()
            text = "\n".join("".join(row).strip() for row in self.cells)
            if predicate(text):
                return
        raise AssertionError((expected, text.strip()))

    def step(self, keys, expected):
        if keys:
            self.send(keys)
        self.wait(lambda text: expected.replace(" ", "") in "".join(text.split()), expected)

    def review(self, key="\r"):
        self.step(key, "Enter Next")
        self.step("4096\r", "Estimate")
        self.step("1\r", "y Apply")


@contextlib.contextmanager
def screen(env, *mode):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 32, 126, 0, 0))
    proc = subprocess.Popen([BINARY, "--lang", "en", *(mode or ["--local"])],
                            env=env, stdin=slave, stdout=slave, stderr=slave)
    os.close(slave)
    try:
        ui = Tui(master)
        ui.step("", "q Quit")
        yield ui
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=5)
        os.close(master)


def fixture(root, loaded=True):
    fake = root / "lms"
    fake.write_text(FAKE)
    fake.chmod(0o700)
    (root / "models").write_text(json.dumps([ALPHA, BETA]))
    (root / "active").write_text(json.dumps([ACTIVE] if loaded else []))
    (root / "log").write_text("")
    return dict(HOME=str(root), TERM="xterm-256color", LANG="en_US.UTF-8",
                PATH="/usr/bin:/bin", LMSDECK_LMS=str(fake))


def competing_writers(root):
    env = fixture(root, False)
    with screen(env) as first, screen(env) as second, screen(env) as older:
        for client in (first, second, older):
            client.review()
        hold = root / "hold"
        hold.touch()
        try:
            first.send("y")
            first.wait(lambda _: (root / "started").exists(), "load started")
            second.step("y", BUSY)
            assert b"alpha" in subprocess.check_output([BINARY, "--local", "--list"], env=env, timeout=5)
            with screen(env) as reader:
                reader.step("e", "Enter Next")
            with screen(env) as installer:
                installer.step("i", "Hugging Face")
                installer.step("vendor/test\r", BUSY)
        finally:
            hold.unlink()
        first.step("", "verified")
        # Leave the success notice open. Simulate another tool returning the
        # catalog to its original state. The older approval is still invalid.
        (root / "active").write_text("[]")
        older.step("y", STALE)
        assert (root / "log").read_text().splitlines() == ["load alpha"]
    print("PASS  single writer / read-only access / install blocked / lock released before notice / stale review")


def interruptions(root):
    state, log = root / "active", root / "log"
    for change in ({"queued": 1}, {"status": "generating"}, {"status": None}, {"queued": None}):
        with screen(fixture(root)) as ui:
            ui.step("u", "Unload alpha?")
            state.write_text(json.dumps([dict(ACTIVE, **change)]))
            ui.step("y", "Unload blocked")
            assert not log.read_text()
    for key in ("u", "p", "\x1b[Bs"):
        with screen(fixture(root)) as ui:
            if key == "u":
                ui.step(key, "Unload alpha?")
            else:
                ui.review(key)
            (root / "opencode").touch()
            ui.step("y", "Unload blocked")
            assert log.read_text().splitlines() == ["opencode"]
    with screen(fixture(root)) as ui:
        ui.step("u", "Unload alpha?")
        state.write_text(json.dumps([ACTIVE, ACTIVE]))
        ui.step("y", "Cannot retrieve instance status")
        assert not log.read_text()
    with screen(fixture(root)) as ui:
        ui.step("F", "Type force")
        state.write_text(json.dumps([dict(ACTIVE, instanceId="replacement")]))
        ui.step("force\r", "settings changed")
        assert not log.read_text()
    with screen(fixture(root)) as ui:
        ui.step("u", "Unload alpha?")
        (root / "jit").touch()
        ui.step("y", "Could not confirm")
        assert log.read_text().splitlines() == ["unload alpha"]
        assert json.loads(state.read_text())[0]["identifier"] == "jit"
    print("PASS  busy / queued / unknown / OpenCode between checks / force target changed / JIT reload")

    with screen(fixture(root)) as ui:
        ui.review("\x1b[Bs")
        (root / "fail-warn").touch()
        ui.step("y", "Could not safely restore")
        ui.step("", "guardrails to block loading")
        assert log.read_text().splitlines() == ["unload alpha", "load beta"]
        assert json.loads(state.read_text()) == []
    print("PASS  no automatic restore when the old model exceeds guardrails")
    for trigger, message, events in (
        ("after-unload", "Stopped after unloading", ["unload alpha", "gui"]),
        ("fail", "Could not safely restore", ["unload alpha", "load beta", "gui"]),
        ("post-change", "Cannot verify", ["unload alpha", "load beta", "gui"]),
    ):
        with screen(fixture(root)) as ui:
            ui.review("\x1b[Bs")
            (root / trigger).touch()
            ui.step("y", message)
            assert log.read_text().splitlines() == events
            assert json.loads(state.read_text())[0]["identifier"] == "gui"
    with screen(fixture(root, False)) as ui:
        ui.review()
        (root / "gui-after-read").touch()
        ui.step("y", "settings changed")
        assert log.read_text().splitlines() == ["gui"]
    with screen(fixture(root)) as ui:
        ui.review("\x1b[Bs")
        (root / "models").write_text(json.dumps([ALPHA, dict(BETA, path="other")]))
        ui.step("y", "Model selection changed. Check again.")
        assert not log.read_text()
    with screen(fixture(root)) as ui:
        ui.review("\x1b[Bs")
        (root / "replace-file").touch()
        ui.step("y", "Model selection changed. Check again.")
        assert not log.read_text()
        assert json.loads(state.read_text()) == [ACTIVE]
    print("PASS  GUI during switch / restore / verification / new load / replaced variant")


def api(root):
    env = fixture(root)
    started, resume = threading.Event(), threading.Event()
    posts, instances = [], []
    interrupt = threading.Event()

    class Mock(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def answer(self, data):
            body = json.dumps(data).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            assert self.path == "/api/v1/models"
            snapshot = list(instances)
            if interrupt.is_set():
                interrupt.clear()
                instances[:] = [{"id": "api-1", "config": {"context_length": 8192}}]
            self.answer({"models": [{"key": "alpha", "type": "llm", "max_context_length": 8192,
                                      "loaded_instances": snapshot}]})

        def do_POST(self):
            posts.append((self.path, json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
            started.set()
            assert resume.wait(15)
            instances.append({"id": "api-1", "config": {"context_length": 4096}})
            self.answer({"instance_id": "api-1", "status": "loaded"})

    with ThreadingHTTPServer(("127.0.0.1", 0), Mock) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        opts = ("--api", "http://127.0.0.1:" + str(server.server_port))
        try:
            with screen(env, *opts) as one, screen(env, *opts) as two, screen(env) as local:
                for ui in (one, two):
                    ui.step("\r", "Enter a context length")
                    ui.step("4096\r", "evict other models")
                local.step("F", "Type force")
                one.send("y")
                try:
                    one.wait(lambda _: started.is_set(), "POST started")
                    two.step("y", BUSY)
                    local.step("force\r", BUSY)
                finally:
                    resume.set()
                one.step("", "verified")
                assert not (root / "log").read_text()
            with screen(env, *opts) as force:
                force.step("F", "Type force")
                interrupt.set()
                force.step("force\r", "settings changed")
            instances.clear()
            with screen(env, *opts) as load:
                load.step("\r", "Enter a context length")
                load.step("4096\r", "evict other models")
                interrupt.set()
                load.step("y", "settings changed")
            assert [path for path, _ in posts] == ["/api/v1/models/load"]
        finally:
            resume.set()
            server.shutdown()
            thread.join(timeout=5)
    print("PASS  simultaneous API writers / shared loopback and local lock / force respects lock / GUI between API reads")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp).resolve()
        competing_writers(directory)
        interruptions(directory)
        api(directory)
