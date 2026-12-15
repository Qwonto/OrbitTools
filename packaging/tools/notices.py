"""Generate offline notices for the installer (Python 3.11; fully populated Cargo cache)."""
from pathlib import Path
import os
import tomllib
import subprocess

ROOT = Path(__file__).resolve().parents[1]
CACHE = Path(os.environ.get("CARGO_HOME", Path.home()/".cargo")) / "registry" / "src"
lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
selected=set(line.split(" (")[0] for line in subprocess.check_output(
    ["cargo","tree","--locked","--offline","--target","x86_64-pc-windows-gnu","--prefix","none","--edges","normal,build,dev"],
    cwd=ROOT,text=True
).splitlines())
parts = [
    "Orbit Tools | Installer component notices",
    "Windows x64 installer dependencies (includes build and test dependencies).",
    "These notices address the installer, not separate packages or generated documents.",
    "Where a crate offers a choice including Apache-2.0, this distribution uses that option.",
    "",
]
extra = []
for package in lock["package"]:
    if "source" not in package:
        continue
    name = package["name"]
    version = package["version"]
    if f"{name} v{version}" not in selected:
        continue
    src = next(CACHE.glob(f"*/{name}-{version}"))
    meta = tomllib.loads((src / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    parts.append(f"{name} {version}  |  {meta['license']}")
    if name == "sha2":
        apache = src / "LICENSE-APACHE"
    if name == "epaint_default_fonts":
        for path in sorted((src/"fonts").glob("*.txt")):
            extra.extend([f"{name} / {path.name}", path.read_text(encoding="utf-8")])
    if name == "unicode-ident":
        extra.extend([f"{name} / Unicode", (src/"LICENSE-UNICODE").read_text(encoding="utf-8")])
    if "Apache-2.0" not in meta["license"]:
        license_path = next(p for p in (src/"LICENSE",src/"LICENSE.md") if p.exists())
        extra.extend([f"{name} / {meta['license']}", license_path.read_text(encoding="utf-8")])
    for notice in sorted(src.glob("NOTICE*")):
        extra.extend([f"{name} / {notice.name}", notice.read_text(encoding="utf-8")])
dest = ROOT/"assets"/"NOTICES.txt"
dest.write_bytes(("\n".join(parts)+"\n\n"+apache.read_text(encoding="utf-8")+"\n\n"+"\n\n".join(extra)).encode("utf-8"))
