# SiteKeep integration branch

`sitekeep` is upstream `main` plus the fixes SiteKeep has sent upstream and not yet
seen merged, one commit each (see `git log origin/main..sitekeep`). Rebuild it by
rebasing on a new upstream `main` and dropping each commit that landed there.

## Building the binary the image uses

The SiteKeep image (core `Dockerfile`, stage `rvtrs`) installs `rvt-ifc` from a
release archive `rvt-rs-v<version>-<triple>.tar.gz` holding `rvt-ifc`, `LICENSE`
and `NOTICE`, checked by SHA-256. `sitekeep/build-musl.sh` builds the same kind of
archive (static musl, Docker only, no GitHub Actions):

```sh
sitekeep/build-musl.sh amd64        # dist/rvt-rs-v0.27.0+sitekeep.1-x86_64-unknown-linux-musl.tar.gz
sitekeep/build-musl.sh arm64        # aarch64-unknown-linux-musl
```

It prints `rvt-ifc --version` from inside a plain Debian container and the
archive's SHA-256. Switching the image to it (a release on the fork holding the
two archives, then `RVT_RS_VERSION`, the download URL and both
`RVT_RS_SHA256_*` in the `rvtrs` stage) is a separate decision: every stored
`.rvt` version is converted again after the converter changes.

## Version

The branch's crate version is upstream's with build metadata (`0.27.0+sitekeep.1`),
so `rvt-ifc --version` prints `rvt 0.27.0+sitekeep.1`. Connect stores that string
per converted version and converts every stored `.rvt` again when it changes:
raise the `sitekeep.N` number with every rebuild that changes output.

Measured 2.12.2026 on an Apple Silicon Mac: the amd64 build under emulation takes
about an hour, and its `rvt-ifc` gives the same elements and bodies as the native
macOS build of the same commit. A `+` in a release asset name may be rewritten by
GitHub; check the download URL before pinning it in the Dockerfile.
