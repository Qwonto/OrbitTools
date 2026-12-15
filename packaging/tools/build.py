"""Build individual Windows x64 installers from Rust projects; never run Windows binaries."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib

from check import ROOT, TARGET, read, require, load_catalog, check_pe, receipt, summaries, verify_batch

REPO = ROOT.parent


def payload(app, app_dir, binary):
    meta = tomllib.loads(read(app_dir / "Cargo.toml", 128*1024).decode())
    require(meta["package"]["name"] == app.slug and meta["package"]["version"] == app.version,
            "Source and installer version/name disagree")
    code = read(binary)
    check_pe(code, 3, app.slug)
    require(binary.name == app.slug + ".exe", "Executable name must match package")
    readme = read(app_dir / "README.md", 512*1024).decode("utf-8-sig").replace("\r\n","\n")
    notices = read(ROOT / "assets" / "NOTICES.txt", 1024*1024).decode()
    third_party = app_dir / "THIRD_PARTY_NOTICES.txt"
    if third_party.is_file() or meta.get("dependencies"):
        notices += "\n\n" + app.title + " | Application notices\n\n"
        notices += read(third_party, 1024*1024).decode("utf-8-sig")
    guide = f"""Orbit Tools  /  {app.title}  /  {app.version}  /  Windows x64

{app.description}

Это консольная программа. Ярлык открывает папку, а не сеанс терминала.
Из PowerShell в своей рабочей папке выполните:

& "$env:LOCALAPPDATA\\Programs\\OrbitTools-{app.slug}\\{app.slug}.exe" --help

Если терминал уже открыт в папке программы, используйте .\\{app.slug}.exe --help
PATH не меняется. Не сохраняйте свои файлы в папку установки.
Для удаления закройте программу и снова откройте {app.filename}.

Ниже — README проекта. Примеры исходных файлов и иллюстрации находятся
в репозитории и не входят в этот установщик. В командах из README замените
имя команды на путь к установленной программе и укажите свои файлы.

{readme.rstrip()}
"""
    return {binary.name: code, "START.txt": guide.replace("\n","\r\n").encode("utf-8-sig"),
            "THIRD_PARTY.txt": notices.encode("utf-8")}


def cargo(args, work, env, action, root, extra=()):
    cmd = ["cargo", action, "--locked", "--release", "-j", str(args.jobs)]
    if args.offline:
        cmd.append("--offline")
    if action == "build":
        cmd += ["--target", TARGET]
    cmd.extend(extra)
    subprocess.run(cmd, check=True, cwd=root, env=env)


def cargo_environment(target):
    env = os.environ.copy()
    env["CARGO_TARGET_DIR"] = str(target)
    # Pin the PE timestamp and omit the machine's absolute paths from Rust strings.
    paths = [(REPO, "/orbit-tools"), (target, "/orbit-build")]
    if "CARGO_HOME" in env:
        paths.append((Path(env["CARGO_HOME"]), "/cargo"))
    # The target-specific setting keeps host
    # tools and Linux-based transaction tests free of MinGW linker arguments.
    env.pop("CARGO_ENCODED_RUSTFLAGS", None)
    env.pop("RUSTFLAGS", None)
    for path, _ in paths:
        require(not any(c.isspace() for c in str(path)), "Use a build path without spaces")
    env["CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS"] = " ".join(
        ["-C", "link-arg=-Wl,--no-insert-timestamp"] +
        [f"--remap-path-prefix={path}={replacement}" for path, replacement in paths])
    return env


def safe_output(folder):
    folder = folder.absolute()
    folder.mkdir(exist_ok=True, parents=True)
    require(not folder.is_symlink() and folder.resolve() == folder, "Refusing redirected output")
    return folder


def run(args):
    products = load_catalog()
    chosen = args.app or list(products)
    require(len(chosen) == len(set(chosen)), "Duplicate application")
    target = safe_output(args.target)
    output = safe_output(args.out)
    require(target != output, "Output must be separate from the build cache")
    env = cargo_environment(target)
    entries = {}
    with tempfile.TemporaryDirectory(prefix="stage-", dir=output) as temp:
        stage = Path(temp)
        for slug in chosen:
            app = products[slug]
            app_root = args.apps.resolve() / slug
            require(app_root.is_dir() and not app_root.is_symlink(), "Missing or redirected app")
            if args.bin_dir:
                exe = args.bin_dir.resolve() / (slug+".exe")
            else:
                cargo(args, target, env, "build", app_root, ["--bin", slug])
                exe = target / TARGET / "release" / (slug + ".exe")
            parts = payload(app, app_root, exe)
            inputs = stage / "inputs" / slug
            inputs.mkdir(parents=True)
            for name, buf in parts.items():
                with (inputs / name).open("xb") as file:
                    file.write(buf)
            cfg = {**env, "ORBIT_TOOL": slug, "ORBIT_INPUTS": str(inputs)}
            cargo(args, target, cfg, "test", ROOT)
            cargo(args, target, cfg, "build", ROOT)
            setup = read(target / TARGET / "release" / "orbit-tool-setup.exe")
            entries[slug] = receipt(app, setup, parts)
            (stage / app.filename).write_bytes(setup)
            print(f"Checked {app.filename}: {entries[slug]['sha256']}", flush=True)
        for name, buf in summaries(entries).items():
            (stage / name).write_bytes(buf)
        verify_batch(stage, stage / "release.json")
        files = [stage / r["file"] for r in entries.values()]
        files += [stage / n for n in summaries(entries)]
        for src in files:
            dest = output / src.name
            require(not dest.is_symlink() and (not dest.exists() or dest.is_file()),
                    f"Refusing unexpected output: {dest}")
        for src in files:
            src.replace(output / src.name)
    verify_batch(output, output / "release.json")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", action="append", choices=load_catalog(), help="repeat or omit for all")
    parser.add_argument("--apps", type=Path, default=REPO / "apps", help="Rust applications root")
    parser.add_argument("--out", type=Path, default=ROOT / "dist", help="dedicated batch output")
    parser.add_argument("--target", type=Path, default=ROOT / "target", help="dedicated Cargo target cache")
    parser.add_argument("--bin-dir", type=Path,
                        help="use trusted prebuilt <slug>.exe files in this directory instead")
    parser.add_argument("--offline", action="store_true", help="only use cached crates")
    parser.add_argument("-j", "--jobs", type=int, default=2)
    run(parser.parse_args())
