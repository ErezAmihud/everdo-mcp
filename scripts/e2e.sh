#!/bin/bash
# End-to-end tests: each file gets its own pair of real Everdo instances and runs in parallel.
set -euo pipefail
cd "$(dirname "$0")/.."
export EVERDO_MCP_IMAGE=${EVERDO_MCP_IMAGE:-everdo-mcp:e2e}
docker build --quiet --tag "$EVERDO_MCP_IMAGE" . >/dev/null
exec bun test tests/e2e --parallel="${E2E_JOBS:-3}" --timeout 180000 "$@"
