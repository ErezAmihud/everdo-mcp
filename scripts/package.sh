#!/bin/bash
# Builds dist/everdo-mcp.tar.gz: what users need to run the published image of one version.
# Usage: scripts/package.sh <version>
set -euo pipefail
cd "$(dirname "$0")/.."
version=$1
root=dist/everdo-mcp

rm -rf "$root"
mkdir -p "$root/scripts" "$root/docs"
sed "s|EVERDO_MCP_VERSION:-latest|EVERDO_MCP_VERSION:-$version|" compose.yaml >"$root/compose.yaml"
grep -q -- ":-$version}" "$root/compose.yaml"
cp .env.example README.md LICENSE "$root/"
cp scripts/setup.sh "$root/scripts/"
cp docs/how-it-works.md "$root/docs/"
tar -C dist -czf dist/everdo-mcp.tar.gz everdo-mcp
