#!/bin/sh
set -eu
export GUARD_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "${OPENIDEA_SOURCE:?Set OPENIDEA_SOURCE to a disposable OpenIDEA checkout}"
target=src/features/plugins/__tests__/gitCommitGuardLocal.test.tsx
set -C
cat "$GUARD_ROOT/tests/sdk/commit.test.tsx" > "$target"
trap 'rm -f "$target"' EXIT
if [ "${OPENIDEA_TYPECHECK:-0}" = 1 ]; then
    node_modules/.bin/tsrs --noEmit
fi
node_modules/.bin/vitest run "$target"
