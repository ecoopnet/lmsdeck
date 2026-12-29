"""Keep screenshot and demo links usable outside a Git checkout."""
from pathlib import Path

def packaged(root: Path, filename: str, repo: str, version: str) -> bytes:
    content = (root / filename).read_text(encoding="utf-8")
    base = f"https://raw.githubusercontent.com/{repo}/v{version}/"
    for ext in ("png", "gif"):
        name = "lmsdeck-ja" if filename == "README.ja.md" else "lmsdeck-en"
        path = f"docs/media/{name}.{ext}"
        if not (root / path).is_file() or f"]({path})" not in content:
            raise ValueError(f"Missing {filename} asset {path}")
        content = content.replace(f"]({path})", f"]({base}{path})")
    return content.encode("utf-8")
