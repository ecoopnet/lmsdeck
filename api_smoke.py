"""Exercise packaged clients against a loopback-only LM Studio stand-in."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading

binary = Path(os.environ.get("LMSDECK_TEST_BIN", "target/release/lmsdeck" + (".exe" if os.name == "nt" else ""))).resolve()
token = "mock-api-credential"
seen = []
writes = []
instance = {"id": "test-instance", "config": {"parallel": 3, "context_length": 4096}}
model = {"key": "example/text", "type": "llm", "format": "gguf",
         "quantization": {"name": "Q6_K"}, "size_bytes": 12000000000,
         "max_context_length": 32768, "loaded_instances": [instance]}
native = {"models": [model, {"key": "example/embedding", "type": "embedding", "loaded_instances": []}]}
v0 = {"data": [{"id": "old-model", "quantization": "Q5_K_M", "state": "loaded"}]}
compat = {"object": "list", "data": [{"id": "via-openai", "object": "model", "owned_by": "example"}]}


class Mock(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, value, status=200, location=None):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        if location:
            self.send_header("Location", location)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        seen.append(self.path)
        auth = self.headers.get("Authorization")
        if self.path == "/private/api/v1/models" and auth == "Bearer " + token:
            return self.answer(native)
        if self.path == "/redirect/api/v1/models":
            return self.answer({}, 307, "/trap")
        if self.path.startswith("/private/"):
            return self.answer({"error": token}, 401)
        if self.path.startswith("/forbidden/"):
            return self.answer({"error": token}, 403)
        if self.path.startswith("/broken/"):
            return self.answer({"models": [None], "echo": token})
        if self.path.startswith("/limited/"):
            return self.answer({"error": token}, 429)
        if self.path == "/api/v1/models" and not auth:
            return self.answer(native)
        if self.path == "/proxy/api/v1/models":
            return self.answer({"error": "Unexpected endpoint or method. (GET /api/v1/models)"})
        if self.path in ("/api/v0/models", "/old/api/v0/models"):
            return self.answer(v0)
        if self.path in ("/v1/models", "/proxy/v1/models"):
            return self.answer(compat)
        if self.path == "/api/v1/models/download/status/job_1":
            return self.answer({"job_id": "job_1", "status": "completed"})
        self.answer({}, 404)

    def do_POST(self):
        value = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        writes.append((self.path, value))
        if self.path == "/api/v1/models/unload" and value == {"instance_id": instance["id"]}:
            model["loaded_instances"] = []
            return self.answer(value)
        if self.path == "/api/v1/models/load" and value.get("model") == model["key"]:
            model["loaded_instances"] = [instance]
            return self.answer({"instance_id": instance["id"], "status": "loaded"})
        if self.path == "/api/v1/models/download":
            return self.answer({"job_id": "job_1", "status": "downloading", "downloaded_bytes": 2400000000})
        self.answer({}, 400)


def run(*args, ok=True, **overrides):
    p = subprocess.run([str(binary), *args], env=dict(env, **overrides), capture_output=True,
                       timeout=12, encoding="utf-8")
    assert token not in p.stdout + p.stderr
    assert p.returncode == (0 if ok else 1), (args, p.stdout, p.stderr)
    return p.stdout + p.stderr


def cli():
    out = run("--api", url, "--list")
    assert all(s in out for s in ("API v1", "example/text", "Q6_K", "3x 4096", "example/embedding"))
    assert "null" not in out and "0.0 GB" not in out
    assert "test-instance" in run("--api=" + url + "/api/v1/", "--who")
    assert "Loaded ×1" in run("--doctor", LMSDECK_API=url)
    assert "Models  2" in run("--api", url, "--doctor", LMSDECK_API=url + "/broken")
    assert "old-model" in run("--api", url + "/old", "--list")
    assert "API v0" in run("--api", url + "/api/v0/models", "--list")
    assert "via-openai" in run("--api", url + "/proxy", "--list")
    seen.clear()
    out = run("--api", url + "/v1", "--list")
    assert seen == ["/v1/models"] and "?" in out and "via-openai" in out and "0.0 GB" not in out
    assert "Unknown status" in run("--api", url + "/v1", "--who")
    assert "No models loaded" not in run("--api", url + "/v1", "--who")
    assert "example/text" in run("--list", LMSDECK_API=url + "/private", LMSDECK_API_TOKEN=token)
    for prefix, expected in (("private", "denied"), ("forbidden", "denied"), ("limited", "429"),
                             ("broken", "Unexpected"), ("redirect", "307")):
        seen.clear()
        assert expected in run("--api", url + "/" + prefix, "--list", ok=False)
        assert seen == ["/" + prefix + "/api/v1/models"]
    seen.clear()
    for args in [("--api", url, "--disk"), ("--api", url, "--ssh", "server", "--list"),
                 ("--local", "--api", url), ("--api", "http://user:pass@localhost", "--list"),
                 ("--api", url + "?x", "--list"), ("--api", "http://example.invalid", "--list")]:
        run(*args, ok=False, LMSDECK_API_TOKEN=token)
    assert "differs" in run("--api", url, "--list", ok=False, LMSDECK_API=url+"/private",
                            LMSDECK_API_TOKEN=token)
    assert seen == [] and writes == []


def interactive():
    import fcntl
    import pty
    import re
    import select
    import struct
    import termios
    import time
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    proc = subprocess.Popen([str(binary), "--api", url], env=env, stdin=slave, stdout=slave, stderr=slave)

    def step(expected, keys):
        data = b""
        deadline = time.monotonic() + 6
        while expected.replace(" ", "").encode() not in re.sub(rb"\x1b\[[0-9;?]*[a-zA-Z]| ", b"", data):
            assert time.monotonic() < deadline, (expected, re.sub(rb"\x1b\[[0-9;?]*[a-zA-Z]| ", b"", data)[-600:])
            if select.select([master], [], [], 0.2)[0]:
                data += os.read(master, 16384)
        os.write(master, keys.encode())

    def dashboard(keys):
        step("q Quit", keys)

    try:
        dashboard("d")
        step("model host", "\r")
        dashboard("u")
        step("Cannot verify", "\r")
        dashboard("F")
        step("Type force", "cancel\r")
        dashboard("F")
        step("Type force", "")
        instance["config"]["parallel"] = 4
        os.write(master, b"force\r")
        step("settings changed", "\r")
        dashboard("F")
        assert not writes
        step("Type force", "force\r")
        step("Unloaded", "\r")
        dashboard("\r")
        step("Enter a context length", "99999\r")
        step("out of range", "\r")
        dashboard("\r")
        step("Enter a context length", "4096\r")
        step("evict other models", "y")
        step("verified", "\r")
        dashboard("i")
        step("catalog ID", "https://huggingface.co/vendor/test\r")
        step("Q4_K_M", "Q6_K\r")
        step("license", "y")
        step("job_1", "r")
        step("command finished", "\r")
        dashboard("q")
        assert proc.wait(timeout=5) == 0
        assert writes == [
            ("/api/v1/models/unload", {"instance_id": "test-instance"}),
            ("/api/v1/models/load", {"model": model["key"], "echo_load_config": True, "context_length": 4096}),
            ("/api/v1/models/download", {"model": "https://huggingface.co/vendor/test", "quantization": "Q6_K"}),
        ], writes
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(master)
        os.close(slave)


with tempfile.TemporaryDirectory() as base, ThreadingHTTPServer(("127.0.0.1", 0), Mock) as server:
    url = "http://127.0.0.1:" + str(server.server_port)
    env = {k: v for k, v in os.environ.items() if not k.startswith("LMSDECK_") and k != "HOME"}
    env.update(PATH=base, LC_ALL="C", TERM="xterm-256color", LMSDECK_LMS=str(Path(base, "missing-lms")),
               http_proxy="http://127.0.0.1:1", all_proxy="http://127.0.0.1:1", no_proxy="")
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        cli()
        print("PASS  API-only CLI / v1 / v0 / OpenAI / prefixes / bearer / errors / isolation")
        if os.name == "posix":
            interactive()
            print("PASS  API TUI / force guards / load and verify / download and status")
    finally:
        server.shutdown()
        thread.join()


def tls_checks(folder):
    import ssl
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=folder, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    # Do not install the test CA or write any keys outside the temporary directory.
    (folder / "ca.cnf").write_text("""[req]
distinguished_name = dn
x509_extensions = root
[dn]
[root]
basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign,cRLSign
subjectKeyIdentifier=hash
""")
    (folder / "server.cnf").write_text("""subjectAltName=IP:127.0.0.1
basicConstraints=critical,CA:FALSE
extendedKeyUsage=serverAuth
""")
    openssl("req", "-new", "-nodes", "-x509", "-newkey", "rsa:2048", "-days", "2",
            "-subj", "/CN=Test CA", "-config", "ca.cnf", "-keyout", "ca.key", "-out", "ca.pem")
    openssl("req", "-new", "-nodes", "-newkey", "rsa:2048", "-subj", "/CN=localhost",
            "-keyout", "server.key", "-out", "server.csr")
    openssl("x509", "-req", "-in", "server.csr", "-extfile", "server.cnf", "-CA", "ca.pem",
            "-CAkey", "ca.key", "-CAcreateserial", "-days", "1", "-out", "server.pem")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(folder / "server.pem", folder / "server.key")
    with ThreadingHTTPServer(("127.0.0.1", 0), Mock) as server:
        server.socket = context.wrap_socket(server.socket, server_side=True)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        address = "https://127.0.0.1:" + str(server.server_port) + "/private"
        ca = str(folder / "ca.pem")
        try:
            seen.clear()
            run("--api", address, "--list", ok=False, LMSDECK_API_TOKEN=token)
            run("--api", address, "--list", ok=False, LMSDECK_CA_CERT=str(folder / "missing.pem"))
            assert seen == []
            assert "example/text" in run("--api", address, "--list", LMSDECK_CA_CERT=ca,
                                         LMSDECK_API_TOKEN=token)
            assert seen == ["/private/api/v1/models"]
        finally:
            server.shutdown()
            thread.join()
    print("PASS  Private CA / certificate validation / TLS bearer authentication")


if os.name == "posix":
    with tempfile.TemporaryDirectory() as base:
        tls_checks(Path(base))
