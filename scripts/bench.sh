#!/bin/bash
# Compares the servers of several images next to one real Everdo, on 2,000 items. Takes about a minute.
# Usage: scripts/bench.sh <name>=<image>...    e.g. typescript=everdo-mcp:ts rust=everdo-mcp:dev
set -euo pipefail
cd "$(dirname "$0")/.."
context=$(mktemp -d)
image=everdo-mcp:bench
name=everdo-bench-$$
trap 'docker rm --force --volumes "$name" >/dev/null 2>&1; rm -r "$context"' EXIT

# One image with every server, so that they share the same system and the same Everdo.
{
    echo "FROM ${1#*=}"
    echo "RUN apt-get update && apt-get install -y --no-install-recommends python3"
    for server in "$@"; do
        echo "COPY --from=${server#*=} /usr/local/bin/everdo-mcp /servers/${server%%=*}"
    done
} >"$context/Dockerfile"
cp tests/bench/bench.py "$context/"
echo "COPY bench.py /" >>"$context/Dockerfile"
docker build --quiet --tag "$image" "$context" >/dev/null

docker run --detach --init --shm-size=512m --name "$name" --health-interval=2s \
    --env EVERDO_API_KEY=benchkey --env TZ=Asia/Jerusalem --volume /data \
    --volume "${EVERDO_APP_DIR:-/snap/everdo/current}:/opt/everdo:ro" "$image" >/dev/null
for _ in $(seq 60); do
    [[ $(docker inspect --format '{{.State.Health.Status}}' "$name") == healthy ]] && break
    sleep 1
done
docker exec "$name" everdo-mcp healthcheck || { docker logs "$name" >&2; exit 1; }
docker exec "$name" python3 /bench.py $(for server in "$@"; do echo "${server%%=*}=/servers/${server%%=*}"; done)
