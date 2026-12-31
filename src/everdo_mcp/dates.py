"""Everdo stores calendar dates as the Unix time of *local* midnight."""

from datetime import date, datetime, time, tzinfo

from everdo_mcp.errors import EverdoError


def to_epoch(value: str, timezone: tzinfo | None) -> int:
    try:
        day = date.fromisoformat(value)
    except ValueError as error:
        raise EverdoError(f"Invalid date {value!r}: expected YYYY-MM-DD") from error
    midnight = datetime.combine(day, time.min)
    # A None timezone means "the system's", which astimezone() resolves per date, DST included.
    local = midnight.astimezone() if timezone is None else midnight.replace(tzinfo=timezone)
    return int(local.timestamp())


def to_iso_date(epoch: int, timezone: tzinfo | None) -> str:
    return datetime.fromtimestamp(epoch, timezone).date().isoformat()


def to_iso_datetime(epoch: int, timezone: tzinfo | None) -> str:
    return datetime.fromtimestamp(epoch, timezone).astimezone(timezone).isoformat()
