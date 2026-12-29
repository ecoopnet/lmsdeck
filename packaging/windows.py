"""Build a Windows ZIP from a tested native MSVC binary on a Windows runner."""
from pathlib import Path
import os
import platform
import re
import struct
import subprocess
import zipfile
import notices
import readme

root = Path(__file__).resolve().parent.parent
version = re.search(r'^version = "([^"]+)"', (root / "Cargo.toml").read_text(), re.M)[1]
exe = root / "target/release/lmsdeck.exe"
data = exe.read_bytes()
folded = data.lower()
for home in (b":\\users\\", b":/users/"):
    if home in folded or home.decode("ascii").encode("utf-16-le") in folded:
        raise ValueError("Build contains a user profile path. Build with CARGO_HOME outside your profile.")
offset = struct.unpack_from("<I", data, 60)[0]
if data[:2] != b"MZ" or data[offset:offset + 4] != b"PE\0\0":
    raise ValueError("Expected a Windows executable")
machine = struct.unpack_from("<H", data, offset + 4)[0]
cpu = {0x8664: "x64", 0xAA64: "arm64"}[machine]
if cpu != {"amd64": "x64", "x64": "x64", "arm64": "arm64"}[os.environ.get("RUNNER_ARCH", platform.machine()).lower()]:
    raise ValueError("Unexpected processor architecture")
if subprocess.check_output([exe, "--version"], text=True).strip() != f"lmsdeck {version}":
    raise ValueError("Version mismatch")
out = root / "dist/release"
out.mkdir(parents=True, exist_ok=True)
package = out / f"lmsdeck-{version}-windows-{cpu}.zip"
target = {"x64": "x86_64", "arm64": "aarch64"}[cpu] + "-pc-windows-msvc"
licenses = notices.collect([target])
with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED) as archive:
    archive.write(exe, "lmsdeck.exe")
    archive.writestr(notices.FILENAME, licenses)
    archive.write(root / "LICENSE", "LICENSE")
    repo = os.environ.get("GITHUB_REPOSITORY", "ecoopnet/lmsdeck")
    for filename in ("README.md", "README.ja.md"):
        archive.writestr(filename, readme.packaged(root, filename, repo, version))
with zipfile.ZipFile(package) as archive:
    if (archive.testzip() is not None or archive.read("lmsdeck.exe") != data
            or archive.read(notices.FILENAME) != licenses):
        raise ValueError("Corrupt archive")
print(package)
