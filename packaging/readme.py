"""Keep screenshot and demo links usable outside a Git checkout."""
from pathlib import Path

def packaged(root: Path, filename: str, repo: str, version: str) -> bytes:
    content = (root / filename).read_text(encoding="utf-8")
    base = f"https://raw.githubusercontent.com/{repo}/v{version}/"
    lang = "ja" if filename == "README.ja.md" else "en"
    for asset in (f"dashboard-{lang}.png", f"catalog-{lang}.png", f"remove-{lang}.png", f"lmsdeck-{lang}.gif"):
        path = f"docs/media/{asset}"
        if not (root / path).is_file() or f"]({path})" not in content:
            raise ValueError(f"Missing {filename} asset {path}")
        content = content.replace(f"]({path})", f"]({base}{path})")
    return content.encode("utf-8")
