"""Failures the caller can act on. Their messages are shown to the model verbatim."""


class EverdoError(Exception):
    """Base class for anticipated failures."""


class DatabaseUnavailableError(EverdoError):
    """Everdo's database is missing or stayed locked."""


class EverdoApiError(EverdoError):
    """The official HTTP API is unreachable or refused the request."""


class ImportFailedError(EverdoError):
    """Everdo's JSON import could not be driven to completion."""


class WriteNotConfirmedError(EverdoError):
    """The import ran but the database does not show the change."""
