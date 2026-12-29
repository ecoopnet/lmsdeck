"""Exercise locale selection and SSH quoting with a temporary home and no network."""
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
import time

binary = Path("target/release/lmsdeck").resolve()
languages = {p.stem: json.loads(p.read_text(encoding="utf-8")) for p in Path("locales").glob("*.json")}
assert set(languages) == {"en", "ja", "zh-CN", "zh-TW", "ko", "es", "fr", "de", "pt-BR", "ru"}

with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp)
    env = dict({k: v for k, v in os.environ.items() if not k.startswith("LMSDECK_")}, HOME=tmp, TERM="xterm-256color", LC_ALL="ja_JP.UTF-8",
               PATH=tmp + os.pathsep + os.environ["PATH"])
    env.pop("LMSDECK_LANG", None)
    (base / "lmsdeck").symlink_to(binary)
    for name, script in {
        "lms": "echo '[]'",
        "ssh": 'test "$1" = -T && test "$3" = myhost || exit 1\nLC_ALL=C exec sh -c "$4"',
    }.items():
        path = base / name
        path.write_text("#!/bin/sh\n" + script + "\n")
        path.chmod(0o700)

    def output(*args, **overrides):
        return subprocess.check_output([binary, *args], env=dict(env, **overrides), encoding="utf-8")

    # Test the actual default, including a client and an SSH host with different locales.
    assert languages["ja"]["language_help"] in output("--help")
    assert languages["en"]["language_help"] in output("--help", LC_ALL="C.UTF-8", LANG="ja_JP.UTF-8")
    assert languages["fr"]["language_help"] in output("--help", LC_ALL="", LC_MESSAGES="fr_FR.UTF-8", LANG="es_ES")
    assert languages["de"]["language_help"] in output("--help", LC_ALL="de_DE", LC_MESSAGES="fr_FR", LANG="ja_JP")
    assert languages["ja"]["language_help"] in output("--help", LMSDECK_LANG="auto")
    assert languages["ja"]["language_help"] in output("--help", "--lang=auto", LMSDECK_LANG="de")
    assert languages["en"]["language_help"] in output("--help", "--lang=en", LMSDECK_LANG="ja")
    assert languages["en"]["language_help"] in output("--help", LC_ALL="", LC_MESSAGES="", LANG="fi_FI")
    assert languages["en"]["language_help"] in output("--help", LC_ALL="", LC_MESSAGES="", LANG="")
    assert languages["ja"]["quant"] in output("--ssh", "myhost", "--list")
    for code, loc in {"en":"en_US", "ja":"ja_JP", "de":"de_DE", "fr":"fr_CA", "es":"es_ES",
                      "ko":"ko_KR", "zh-CN":"zh_Hans_CN", "zh-TW":"zh_TW", "pt-BR":"pt_BR", "ru":"ru_RU"}.items():
        assert languages[code]["language_help"] in output("--help", LC_ALL="", LC_MESSAGES="",
                                                       LANG=loc+".UTF-8", LMSDECK_LANG="")
    assert languages["ja"]["language_help"] in output("--lang", "auto", "--help")
    assert languages["fr"]["language_help"] in output("--help", LMSDECK_LANG="fr")
    assert subprocess.run([binary, "--lang", "xx", "--help"], env=env,
                          stderr=subprocess.DEVNULL).returncode == 1
    for code, messages in languages.items():
        assert messages["language_help"] in output("--help", "--lang=" + code, LMSDECK_LANG="de")
        assert messages["quant"] in output("--ssh", "myhost", "--list", "--lang", code)

    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    proc = subprocess.Popen([binary], env=env, stdin=slave, stdout=slave, stderr=slave)

    def expect(text, keys):
        data = b""
        deadline = time.monotonic() + 6
        while text.replace(" ", "").encode() not in re.sub(rb"\x1b\[[0-9;?]*[a-zA-Z]| ", b"", data):
            assert time.monotonic() < deadline, (text, data[-200:])
            if select.select([master], [], [], 0.2)[0]:
                data += os.read(master, 16384)
        os.write(master, keys.encode())

    try:
        current = languages["ja"]
        for code in sorted(languages, key=lambda key: key == "en"):
            expect(current["quit"], "L")
            expect(current["lang_pick"], code + "\r")
            current = languages[code]
            expect(current["quit"], "?")
            expect(current["language_help"], "?")
        expect(current["quit"], "q")
        assert proc.wait(timeout=5) == 0
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(master)
        os.close(slave)
print("PASS  locale detection / English fallback / overrides / SSH / live switching and help in 10 languages")
