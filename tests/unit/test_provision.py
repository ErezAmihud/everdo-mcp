import json

import pytest

from everdo_mcp.errors import EverdoError
from everdo_mcp.provision import provision

SERVER = {"EVERDO_API_KEY": "abc123"}
CLIENT = {
    "EVERDO_API_KEY": "abc123",
    "EVERDO_SYNC_MODE": "client",
    "EVERDO_SERVER_HOST": "desktop",
    "EVERDO_SERVER_KEY": "xyz789",
}


def load(path):
    return json.loads((path / "config.json").read_text())


def test_server_mode_listens_for_other_computers(tmp_path):
    provision(tmp_path, SERVER)
    config = load(tmp_path)
    assert config["sync"]["mode"] == "master"
    assert config["api"] == {
        "enable": True,
        "server": {"host": "0.0.0.0", "port": 11111, "key": "abc123"},
    }
    assert (tmp_path / "config.json").stat().st_mode & 0o077 == 0


def test_client_mode_joins_an_existing_server(tmp_path):
    provision(tmp_path, CLIENT)
    assert load(tmp_path)["sync"] == {
        "mode": "slave",
        "server": {"host": "desktop", "port": 11111, "key": "xyz789"},
    }


def test_other_settings_survive(tmp_path):
    (tmp_path / "config.json").write_text(json.dumps({"archiveDays": 30, "sync": {"mode": "none"}}))
    provision(tmp_path, SERVER)
    assert load(tmp_path)["archiveDays"] == 30


@pytest.mark.parametrize(
    ("env", "message"),
    [
        ({}, "EVERDO_API_KEY"),
        ({"EVERDO_API_KEY": "not-alnum!"}, "alphanumeric"),
        ({**SERVER, "EVERDO_SYNC_MODE": "cloud"}, "EVERDO_SYNC_MODE"),
        ({**SERVER, "EVERDO_SYNC_MODE": "client"}, "EVERDO_SERVER_HOST"),
    ],
)
def test_bad_settings_are_explained(tmp_path, env, message):
    with pytest.raises(EverdoError, match=message):
        provision(tmp_path, env)
    assert not (tmp_path / "config.json").exists()
