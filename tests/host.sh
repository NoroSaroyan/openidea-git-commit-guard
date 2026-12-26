#!/bin/sh
# Run the package inside a disposable, unmodified OpenIDEA host.
set -eu
cd "$(dirname "$0")/.."
export GUARD_ROOT="$PWD"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' plugin.toml)
export GUARD_ARCHIVE="${GUARD_ARCHIVE:-$PWD/dist/unsigned/norosaroyan.git-commit-guard-$version.oiplugin}"
test -r "$GUARD_ARCHIVE"
testfile="$PWD/tests/sdk/guard.rs"
cd "${OPENIDEA_SOURCE:?Set OPENIDEA_SOURCE to a disposable OpenIDEA checkout}"
case $(git rev-parse HEAD) in
    71464ce92e6713074ac162894e904a314adae50c|7e204e15aed6c2305d36e565c8133a2b03639484) ;;
    *) echo "Use a clean checkout of v0.1.62 or v0.1.63." >&2; exit 1 ;;
esac
git diff --quiet HEAD
target=crates/ide-host/tests/git_commit_guard_local.rs
set -C
cat "$testfile" > "$target"
trap 'rm -f "$target"' EXIT
if [ "${OPENIDEA_GALLERY:-0}" = 1 ]; then
    cat "$GUARD_ROOT/tests/sdk/gallery.rs" >> "$target"
fi
export GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_NOSYSTEM=1
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
RUSTUP_TOOLCHAIN="${OPENIDEA_RUST_TOOLCHAIN:-1.98.0}" cargo test --locked -p ide-host --test git_commit_guard_local --quiet -- --nocapture
