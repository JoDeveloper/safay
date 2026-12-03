#!/usr/bin/env python3
"""Build the Linux release on Ubuntu 24.04, in a container, so it runs on glibc 2.39 and GTK 4.14 and newer.

    python3 scripts/linux_build.py            # scripts/release.py: tests, then the release package in build/dist
    python3 scripts/linux_build.py --package  # scripts/package.py --release: the package in build/linux/release

Needs Docker (or Podman, as `SAFAY_CONTAINER=podman`). The image (scripts/linux-build.Dockerfile) carries the build
dependencies, the Rust version rust-toolchain.toml names and appimagetool. The build runs as you, on this repository
mounted at /src; the Cargo cache and target directory stay between builds in ~/.cache/safay-linux-build. local.toml
is read as on the host.
"""
from pathlib import Path
import argparse
import os
import platform
import shutil
import subprocess
import sys
import tomllib

root = Path(__file__).resolve().parents[1]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--package", action="store_true", help="only scripts/package.py --release (no tests)")
    args = parser.parse_args()
    if platform.system() != "Linux":
        raise SystemExit("error: the Linux release is built on Linux")
    engine = os.environ.get("SAFAY_CONTAINER", "docker")
    if shutil.which(engine) is None:
        raise SystemExit(f"error: {engine} is not installed")
    rust = tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    image = f"safay-linux-build:rust-{rust}"
    dockerfile = (root / "scripts/linux-build.Dockerfile").read_bytes()
    # No build context: the Dockerfile copies nothing in.
    subprocess.run([engine, "build", "--tag", image, "--build-arg", f"RUST_VERSION={rust}", "-"], input=dockerfile, check=True)
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "safay-linux-build"
    for folder in ["cargo", "target"]:
        (cache / folder).mkdir(parents=True, exist_ok=True)
    command = ["python3", "scripts/package.py", "--release"] if args.package else ["python3", "scripts/release.py"]
    tty = ["--interactive", "--tty"] if sys.stdin.isatty() and sys.stdout.isatty() else []
    subprocess.run(
        [
            engine, "run", "--rm", *tty,
            "--user", f"{os.getuid()}:{os.getgid()}",
            "--volume", f"{root}:/src", "--workdir", "/src",
            "--volume", f"{cache / 'cargo'}:/cache/cargo",
            "--volume", f"{cache / 'target'}:/cache/target",
            "--env", "HOME=/tmp", "--env", "CARGO_HOME=/cache/cargo", "--env", "CARGO_TARGET_DIR=/cache/target",
            image, *command,
        ],
        check=True,
    )


if __name__ == "__main__":
    main()
