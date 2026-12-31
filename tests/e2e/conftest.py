import uuid

import pytest
from e2e.harness import DISMISS_FIRST_RUN_OFFERS, Computer, docker


@pytest.fixture(scope="module")
def computers(request):
    suffix = uuid.uuid4().hex[:6]
    network, server, client = (f"everdo-e2e-{suffix}{part}" for part in ("", "-srv", "-pc"))
    docker("network", "create", network)
    try:
        companion = Computer(server, network, EVERDO_SYNC_MODE="server")
        companion.wait_healthy()
        desktop = Computer(
            client,
            network,
            EVERDO_SYNC_MODE="client",
            EVERDO_SERVER_HOST=server,
            EVERDO_SERVER_KEY="e2ekey",
        )
        desktop.wait_healthy()
        desktop.python(DISMISS_FIRST_RUN_OFFERS)
        failures = request.session.testsfailed
        yield companion, desktop
        if request.session.testsfailed > failures:
            for computer in (companion, desktop):
                print(computer.name, docker("logs", "--tail", "60", computer.name))
    finally:
        docker("rm", "--force", "--volumes", server, client, check=False)
        docker("network", "rm", network, check=False)
