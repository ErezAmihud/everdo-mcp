#!/bin/bash
# Runs Everdo on an invisible display. Exits with Everdo so that Docker restarts the pair.
set -euo pipefail

if [[ ! -x /opt/everdo/everdo ]]; then
    echo "$(date -Is) ERROR start.sh: no Everdo app in /opt/everdo; check EVERDO_APP_DIR" >&2
    exit 1
fi

# The directory holds the task database, the sync password and a TLS key.
umask 077
chmod 700 "$EVERDO_DATA_DIR"
everdo-mcp provision

# A stale lock from an unclean stop would keep Xvfb from starting.
rm -f "/tmp/.X${DISPLAY#:}-lock"
Xvfb "$DISPLAY" -screen 0 1120x700x24 -nolisten tcp &
for _ in $(seq 50); do
    xdotool getdisplaygeometry >/dev/null 2>&1 && break
    sleep 0.1
done

# The snap starts Everdo with --no-sandbox as well. The DevTools port listens on the
# container's loopback only and must never be published.
exec dbus-run-session -- /opt/everdo/everdo \
    --no-sandbox --disable-gpu --remote-debugging-port=9222 \
    --renderer-process-limit=1 \
    --dataDir "$EVERDO_DATA_DIR" --logLevel INFO
