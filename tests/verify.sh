#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cli="${OPENIDEA_SOURCE:?Set OPENIDEA_SOURCE to a disposable OpenIDEA checkout}/target/debug/openidea-plugin"
test -x "$cli"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' plugin.toml)
test "$version" = "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)"
mkdir -p dist/unsigned
export GUARD_ARCHIVE="$PWD/dist/unsigned/norosaroyan.git-commit-guard-$version.oiplugin"
set -x
cargo fmt --all --check
rustfmt --edition 2024 --check tests/sdk/guard.rs
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
RUSTFLAGS="--remap-path-prefix=$HOME=/home/builder" cargo build --locked --target wasm32-wasip2 --release
cp target/wasm32-wasip2/release/openidea_git_commit_guard.wasm dist/plugin.wasm
"$cli" pack . --out "$GUARD_ARCHIVE"
"$cli" check "$GUARD_ARCHIVE"
sh tests/host.sh
if [ "${GUARD_UI:-0}" = 1 ]; then
    sh tests/menu.sh
fi
cd dist/unsigned
shasum -a 256 "${GUARD_ARCHIVE##*/}" > "${GUARD_ARCHIVE##*/}.sha256"
shasum -a 256 -c "${GUARD_ARCHIVE##*/}.sha256"
