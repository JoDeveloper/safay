# The Linux release build environment: Ubuntu 24.04, so the package needs no newer glibc (2.39) or GTK (4.14) than it
# has. Built and run by scripts/linux_build.py; the repository, the Cargo cache and the target directory are mounted.
FROM ubuntu:24.04

ARG RUST_VERSION
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        build-essential ca-certificates clang curl desktop-file-utils file git libclang-dev libdbus-1-dev libgstreamer1.0-dev \
        libgstreamer-plugins-base1.0-dev libgtk-4-dev pkg-config python3 \
    && rm -rf /var/lib/apt/lists/*

# Rust, readable by the user the build runs as; its Cargo cache is the mounted /cache/cargo.
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | CARGO_HOME=/opt/cargo sh -s -- -y --no-modify-path --profile minimal --default-toolchain "$RUST_VERSION" \
            --component rustfmt --component clippy \
    && chmod -R a+rX /opt/rustup /opt/cargo

# appimagetool 1.9.0 for this machine (x86_64 or aarch64), checked against its SHA-256 and run without FUSE
# (APPIMAGE_EXTRACT_AND_RUN, scripts/package.py).
RUN case "$(uname -m)" in \
        x86_64) tool=x86_64; sum=46fdd785094c7f6e545b61afcfb0f3d98d8eab243f644b4b17698c01d06083d1 ;; \
        aarch64) tool=aarch64; sum=04f45ea45b5aa07bb2b071aed9dbf7a5185d3953b11b47358c1311f11ea94a96 ;; \
        *) echo "no appimagetool for $(uname -m)" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /usr/local/bin/appimagetool \
        "https://github.com/AppImage/appimagetool/releases/download/1.9.0/appimagetool-$tool.AppImage" \
    && echo "$sum  /usr/local/bin/appimagetool" | sha256sum -c - \
    && chmod 755 /usr/local/bin/appimagetool
