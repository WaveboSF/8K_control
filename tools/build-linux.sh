#!/bin/sh
# Builds the setup and the portable archive for Linux into release/.
# "--portable" builds for glibc 2.31, so that they also run on older systems (needs cargo-zigbuild and Zig).
set -eu
cd "$(dirname "$0")/.."
. tools/build-flags.sh
if [ "${1-}" = --portable ]; then
    cargo zigbuild --locked --release --target-dir target --target x86_64-unknown-linux-gnu.2.31
    program=target/x86_64-unknown-linux-gnu/release/control_8k
else
    cargo build --locked --release --target-dir target
    program=target/release/control_8k
fi
mkdir -p release
install -m755 "$program" "release/$name-Setup-amd64.run"
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode=u=rwX,go=rX --transform "s,^,$name/," \
    -czf "release/$name-linux-x86_64.tar.gz" -C "$(dirname "$program")" control_8k -C "$PWD" LICENSE -C assets NOTICE.txt
echo "built: $name for Linux"
