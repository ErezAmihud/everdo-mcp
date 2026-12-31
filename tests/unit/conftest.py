from datetime import UTC, datetime, timedelta, timezone

import pytest
from unit.fakes import FakeEverdo

from everdo_mcp.database import EverdoDatabase
from everdo_mcp.service import EverdoService

NOW = datetime(2026, 12, 31, 10, 0, tzinfo=UTC)
JERUSALEM_WINTER = timezone(timedelta(hours=2))


class RecordingInbox:
    def __init__(self, everdo: FakeEverdo) -> None:
        self.everdo = everdo

    def add(self, title: str, note: str | None, focused: bool) -> str:
        return self.everdo.add_item("CAFE", title, note=note, is_focused=int(focused), list="i")


@pytest.fixture
def everdo(tmp_path) -> FakeEverdo:
    return FakeEverdo(tmp_path / "db")


def make_service(everdo: FakeEverdo) -> EverdoService:
    return EverdoService(
        database=EverdoDatabase(everdo.path, JERUSALEM_WINTER),
        importer=everdo,
        inbox=RecordingInbox(everdo),
        lock_path=everdo.path.with_name("lock"),
        timezone=JERUSALEM_WINTER,
        clock=lambda: NOW.timestamp(),
        confirm_timeout=0.05,
    )


@pytest.fixture
def service(everdo) -> EverdoService:
    return make_service(everdo)
