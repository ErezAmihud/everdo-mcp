FROM python:3.12-slim-bookworm AS build
COPY --from=ghcr.io/astral-sh/uv:0.9 /uv /usr/local/bin/uv
WORKDIR /app
COPY pyproject.toml uv.lock README.md ./
COPY src ./src
RUN uv sync --frozen --no-dev --no-editable --compile-bytecode

FROM python:3.12-slim-bookworm
# Xvfb and xdotool give Everdo an invisible desktop; the libraries are Electron's.
RUN apt-get update && apt-get install -y --no-install-recommends \
        xvfb xdotool dbus dbus-x11 tzdata fonts-dejavu-core \
        libasound2 libatspi2.0-0 libgbm1 libgtk-3-0 libnotify4 libnss3 libsecret-1-0 \
        libxss1 libxtst6 \
    && rm -rf /var/lib/apt/lists/*
LABEL org.opencontainers.image.source=https://github.com/ErezAmihud/everdo-mcp
WORKDIR /app
COPY --from=build /app/.venv ./.venv
COPY docker/ ./docker/

ENV PATH="/app/.venv/bin:$PATH" DISPLAY=:9 EVERDO_DATA_DIR=/data
HEALTHCHECK --interval=2m --timeout=10s --start-period=60s --start-interval=2s \
    CMD ["python", "-S", "/app/docker/healthcheck.py"]
CMD ["/app/docker/start.sh"]
