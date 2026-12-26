"""POSIX tests with no installed LM Studio, no real weights and no external network."""
import json
import os
from pathlib import Path
import subprocess
import tempfile


binary = Path(os.environ.get("LMSDECK_TEST_BIN", "target/release/lmsdeck")).resolve()
with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp).resolve()
    home = base / "Home 例"
    home.mkdir()
    env = {k: v for k, v in os.environ.items() if not k.startswith("LMSDECK_")}
    env.update(HOME=str(home), PATH=str(base), LC_ALL="C", LMSDECK_API_TOKEN="not-for-lms")
    custom = base / "custom bin" / "lms beta"
    custom.parent.mkdir()
    custom.write_text("""#!/bin/sh
[ -z "$LMSDECK_API_TOKEN" ] || exit 95
case "$*" in
  'ls --llm --json') exit 1 ;;
  'ls --json')
    if [ "$FAIL" = ls ]; then exit 1; fi
    echo '[{"type":"llm","modelKey":"sample-a","path":"repo/item/file.gguf","sizeBytes":4810000000},{"type":"llm","modelKey":"sample-b"},{"type":"embedding","modelKey":"ignored"}]'
    ;;
  'ps --json')
    if [ "$FAIL" = ps ]; then exit 1; fi
    echo '[{"modelKey":"sample-b","identifier":"agent","contextLength":8192,"status":"idle","parallel":2}]'
    ;;
  'server status --json') echo '{"running":false}' ;;
  *) exit 100 ;;
esac
""")
    custom.chmod(0o755)
    (base / "lms").symlink_to(custom)

    def run(*args, ok=True, **overrides):
        result = subprocess.run([binary, *args], env=dict(env, **overrides),
                                capture_output=True, encoding="utf-8", timeout=10)
        assert result.returncode == (0 if ok else 1), (args, result.stdout, result.stderr)
        return result.stdout + result.stderr

    assert "Models  2" in run("--doctor")
    assert "agent" in run("--who")
    assert "Queued: ?" in run("--who")
    out = run("--list")
    assert out.index("sample-b") < out.index("sample-a")
    assert "4.8 GB" in out and "ignored" not in out and "null" not in out and "0.0 GB" not in out
    assert "sample-a" in run("--local", "--list", PATH="", LMSDECK_LMS=str(custom),
                             LMSDECK_API="http://unreachable.invalid")
    assert "LMSDECK_LMS" in run("--list", LMSDECK_LMS="relative-cli", ok=False)
    assert "LMSDECK_LMS" in run("--local", "--list", PATH="", ok=False)
    out = run("--list", FAIL="ps")
    assert "Read-only" in out and "sample-b" in out and "?" in out
    models = base / "Models with spaces 模型"
    models.mkdir()
    out = run("--disk", LMSDECK_MODELS_DIR=str(models))
    assert str(models) in out and "Total " in out
    index = home / ".lmstudio/.internal/model-index-cache.json"
    index.parent.mkdir(parents=True)
    sample = models / "untouched.gguf"
    sample.write_bytes(b"data")
    entry = dict(domain="llm", sourceDirectoryType="user", defaultIdentifier="cached-llm",
                 entryPoint=dict(absPath=str(sample), rootAbsolutePath=str(models), relPath=sample.name))
    index.write_text(json.dumps({"models": [entry]}))
    out = run("--local", "--list", FAIL="ls")
    assert "cached-llm" in out and "Cached" in out and "?" in out
    assert str(models) in run("--disk")
    index.write_text("not-json")
    assert "sample-a" in run("--list")
    assert sample.read_bytes() == b"data"
print("PASS  PATH / explicit lms / older CLI / missing fields / no status / custom storage / cache")
