# For the build scripts, from the folder of the project: no folder of this computer gets into the program.
# The flags are separated by a control character, because the folders may contain spaces.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home/user$(printf '\037')--remap-path-prefix=$PWD=/8K_control"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name="8K_control-$version"
