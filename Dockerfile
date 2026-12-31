FROM oven/bun:1.5.0-slim AS build
WORKDIR /app
COPY package.json bun.lock ./
RUN bun install --frozen-lockfile --production
COPY src ./src
RUN bun run build

FROM debian:trixie-slim
# Xvfb and xdotool give Everdo an invisible desktop; the libraries are Electron's.
RUN apt-get update && apt-get install -y --no-install-recommends \
        xvfb xdotool dbus dbus-x11 tzdata fonts-dejavu-core \
        libasound2t64 libatspi2.0-0t64 libgbm1 libgtk-3-0t64 libnotify4 libnss3 libsecret-1-0 \
        libxss1 libxtst6 \
    && rm -rf /var/lib/apt/lists/*
LABEL org.opencontainers.image.source=https://github.com/ErezAmihud/everdo-mcp
COPY --from=build /app/dist/everdo-mcp /usr/local/bin/
COPY docker/start.sh /app/docker/

ENV DISPLAY=:9 EVERDO_DATA_DIR=/data
HEALTHCHECK --interval=2m --timeout=10s --start-period=60s --start-interval=2s \
    CMD ["everdo-mcp", "healthcheck"]
CMD ["/app/docker/start.sh"]
