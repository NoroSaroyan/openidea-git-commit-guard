#!/bin/sh
# Add the API 1.26 screenshot metadata to a copy of the verified package.
set -eu
cd "$(dirname "$0")/.."
cli="${OPENIDEA_SOURCE:?Use the prepared OpenIDEA v0.1.63 checkout}/target/debug/openidea-plugin"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' plugin.toml)
name="norosaroyan.git-commit-guard-$version.oiplugin"
base="$PWD/dist/unsigned/$name"
export GUARD_ARCHIVE="$PWD/dist/gallery/$name"
mkdir -p target dist/gallery
stage=$(mktemp -d "$PWD/target/gallery.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
(cd dist/unsigned && shasum -a 256 -c "$name.sha256")
"$cli" check "$base"
unzip -q "$base" -d "$stage"
cmp "$stage/plugin.toml" plugin.toml
cmp "$stage/locales/zh.json" locales/zh.json
sed 's/^engines\.openidea = .*/engines.openidea = "^1.26"/' plugin.toml > "$stage/plugin.toml"
cat docs/gallery.toml >> "$stage/plugin.toml"
cp -R docs/screenshots "$stage/docs/"
"$cli" pack "$stage" --out "$GUARD_ARCHIVE"
"$cli" check "$GUARD_ARCHIVE"
unzip -p "$GUARD_ARCHIVE" dist/plugin.wasm | cmp - "$stage/dist/plugin.wasm"
rustfmt --edition 2024 --check tests/sdk/gallery.rs
OPENIDEA_GALLERY=1 sh tests/host.sh
cd dist/gallery
shasum -a 256 "$name" > "$name.sha256"
shasum -a 256 -c "$name.sha256"
