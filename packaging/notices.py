"""Collect the license files supplied by the resolved crates for a release."""
from collections import defaultdict
import json
from pathlib import Path
import subprocess

FILENAME = "THIRD-PARTY-NOTICES.txt"
ROOT = Path(__file__).resolve().parent.parent


def collect(targets):
    crates = {}
    for target in sorted(set(targets)):
        raw = subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target],
            cwd=ROOT,
        )
        metadata = json.loads(raw)
        resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
        resolved.remove(metadata["resolve"]["root"])
        for pkg in metadata["packages"]:
            if pkg["id"] in resolved:
                crates[pkg["id"]] = pkg

    if not crates:
        raise ValueError("No resolved dependencies")
    sections = defaultdict(list)
    for package_id in sorted(crates):
        pkg = crates[package_id]
        label = f"{pkg['name']} {pkg['version']} ({pkg['license']})"
        directory = Path(pkg["manifest_path"]).parent
        paths = sorted(
            path for path in directory.iterdir()
            if path.name.lower().startswith(("license", "licence", "copying", "copyright", "notice", "unlicense"))
        )
        if not paths:
            raise ValueError(f"Review missing license files for {label}")
        for path in paths:
            if path.is_symlink() or not path.is_file():
                raise ValueError(f"Review unexpected license entry for {label}")
            text = path.read_text(encoding="utf-8")
            if not text.strip():
                raise ValueError(f"Review empty license file for {label}")
            sections[text].append(f"{label} / {path.name}")

    parts = [
        "lmsdeck third-party notices",
        "License files from locked Rust dependencies, including build dependencies.",
        "Identical texts are grouped under the packages that supply them.",
    ]
    for text, labels in sorted(sections.items(), key=lambda item: min(item[1])):
        parts.extend(["", "=" * 72, *sorted(labels), "", text])
    return ("\n".join(parts) + "\n").encode("utf-8")
