"""Writes the companion's sync and API settings into Everdo's documented config.json."""

import json
import logging
import os
import sys
from collections.abc import Mapping
from pathlib import Path
from typing import Any

from everdo_mcp.errors import EverdoError

logger = logging.getLogger(__name__)

DEFAULT_PORT = 11111
# Everdo's own names for the modes its settings screen calls Server, Client and None.
SYNC_MODES = {"server": "master", "client": "slave", "none": "none"}


def provision(data_dir: Path, env: Mapping[str, str]) -> None:
    mode = env.get("EVERDO_SYNC_MODE") or "server"
    if mode not in SYNC_MODES:
        raise EverdoError(f"EVERDO_SYNC_MODE must be one of {list(SYNC_MODES)}, not {mode!r}")
    sync: dict[str, Any] = {"mode": SYNC_MODES[mode]}
    if mode == "client":
        sync["server"] = {
            "host": _required(env, "EVERDO_SERVER_HOST"),
            "port": int(env.get("EVERDO_SERVER_PORT") or DEFAULT_PORT),
            "key": _key(env, "EVERDO_SERVER_KEY"),
        }
    api = {
        "enable": True,
        "server": {
            # Inside the container; compose.yaml decides which host address publishes it.
            "host": "0.0.0.0" if mode == "server" else "localhost",
            "port": DEFAULT_PORT,
            "key": _key(env, "EVERDO_API_KEY"),
        },
    }
    path = data_dir / "config.json"
    config = json.loads(path.read_text()) if path.exists() else {}
    path.touch(mode=0o600)
    path.chmod(0o600)
    path.write_text(json.dumps({**config, "sync": sync, "api": api}, indent=4))
    logger.info("Configured Everdo as sync %s in %s", mode, data_dir)


def _required(env: Mapping[str, str], name: str) -> str:
    value = env.get(name)
    if not value:
        raise EverdoError(f"{name} is not set")
    return value


def _key(env: Mapping[str, str], name: str) -> str:
    value = _required(env, name)
    if not (value.isascii() and value.isalnum()):
        # https://everdo.net/docs/sync/network/ - other characters break connections.
        raise EverdoError(f"{name} must be alphanumeric")
    return value


def main() -> None:
    logging.basicConfig(level="INFO", format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    try:
        provision(Path(os.environ.get("EVERDO_DATA_DIR", "/data")), os.environ)
    except (EverdoError, OSError, ValueError) as error:
        logger.exception("Cannot configure Everdo")
        sys.exit(f"everdo-provision: {error}")
