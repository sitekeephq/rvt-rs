#!/bin/sh
# Build a static musl `rvt-ifc` from this checkout, the same kind of binary the
# SiteKeep image's `rvtrs` stage downloads from an rvt-rs release
# (rvt-rs-v<version>-<triple>/rvt-ifc), packed the same way.
#
#   sitekeep/build-musl.sh [amd64|arm64] [out-dir]
#
# Needs Docker only. amd64 on an Apple Silicon Mac runs under emulation
# (slow: expect 30-60 minutes); arm64 there is native (5-10 minutes).
set -eu
arch="${1:-amd64}"
out="${2:-dist}"
case "$arch" in
  amd64) triple=x86_64-unknown-linux-musl ;;
  arm64) triple=aarch64-unknown-linux-musl ;;
  *) echo "usage: $0 [amd64|arm64] [out-dir]" >&2; exit 2 ;;
esac
root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
# The name the image's `rvtrs` stage builds from RVT_RS_VERSION and the triple.
name="rvt-rs-v${version}-${triple}"
mkdir -p "$root/$out"
docker run --rm --platform "linux/$arch" \
  -v "$root:/src" -v "rvt-rs-cargo-$arch:/usr/local/cargo/registry" \
  -e CARGO_TARGET_DIR=/src/target/docker-$arch -w /src rust:1-bookworm \
  sh -c "rustup target add $triple && cargo build --release --locked --bin rvt-ifc --target $triple"
stage="$root/$out/$name"
rm -rf "$stage" && mkdir -p "$stage"
cp "$root/target/docker-$arch/$triple/release/rvt-ifc" "$root/LICENSE" "$root/NOTICE" "$stage/"
tar -czf "$root/$out/$name.tar.gz" -C "$root/$out" "$name"
docker run --rm --platform "linux/$arch" -v "$stage:/x:ro" debian:bookworm-slim /x/rvt-ifc --version
shasum -a 256 "$root/$out/$name.tar.gz"
