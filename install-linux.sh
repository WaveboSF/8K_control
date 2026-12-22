#!/bin/sh
# Builds the app and installs it with a start menu entry for the current user (no sudo).
# To remove it again: ~/.local/bin/control_8k --remove (with --forget also the settings and the pairing)
set -eu
cd "$(dirname "$0")"
. tools/build-flags.sh
cargo build --locked --release --target-dir target
target/release/control_8k --install "$@"
