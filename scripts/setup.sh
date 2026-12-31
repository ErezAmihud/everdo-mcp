#!/bin/bash
# Creates .env (once), then starts or updates the companion. Usage: scripts/setup.sh [bind-address]
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
    echo "setup.sh: $1" >&2
    exit 1
}

docker compose version >/dev/null 2>&1 || fail "Docker with the compose plugin is required"

if [[ -e .env ]]; then
    echo "Keeping the existing .env"
    if [[ $# -gt 0 ]]; then
        sed -i "s|^EVERDO_BIND_ADDRESS=.*|EVERDO_BIND_ADDRESS=$1|" .env
    fi
else
    app=""
    for candidate in /snap/everdo/current /opt/Everdo; do
        [[ -x $candidate/everdo ]] && app=$candidate && break
    done
    [[ -n $app ]] || fail "Everdo is not installed. Try: sudo snap install everdo"
    key=$(head -c 512 /dev/urandom | LC_ALL=C tr -dc 'A-Za-z0-9')
    zone=$(timedatectl show --property=Timezone --value 2>/dev/null || cat /etc/timezone 2>/dev/null || echo UTC)
    (umask 077 && sed -e "s|^EVERDO_API_KEY=.*|EVERDO_API_KEY=${key:0:32}|" -e "s|^TZ=.*|TZ=$zone|" \
        -e "s|^EVERDO_APP_DIR=.*|EVERDO_APP_DIR=$app|" \
        -e "s|^EVERDO_BIND_ADDRESS=.*|EVERDO_BIND_ADDRESS=${1:-127.0.0.1}|" .env.example >.env)
fi

# Releases ship without a Dockerfile and use the published image.
if [[ -e Dockerfile ]]; then
    export COMPOSE_FILE=${COMPOSE_FILE:-compose.yaml:compose.build.yaml}
    docker compose build
fi
docker compose up --detach --wait
echo "Everdo is running. On your other computer open Settings > Sync, choose Client, and use:"
grep -E '^EVERDO_(BIND_ADDRESS|PORT|API_KEY)=' .env
