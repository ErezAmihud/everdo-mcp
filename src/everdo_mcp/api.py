"""Client for Everdo's documented HTTP API: https://everdo.net/docs/advanced/api/

Networking modules are imported on first use: they take about 5 MB, and many sessions only read.
"""

import json

from everdo_mcp.errors import EverdoApiError

TIMEOUT_SECONDS = 10


class EverdoApi:
    def __init__(self, base_url: str, key: str) -> None:
        self._base_url = base_url.rstrip("/")
        self._key = key

    def add(self, title: str, note: str | None, focused: bool) -> str:
        import ssl
        import urllib.error
        import urllib.parse
        import urllib.request

        # Everdo generates a self-signed certificate; its own docs use `curl -k`. This is only
        # acceptable because the MCP server talks to Everdo over loopback.
        tls = ssl.create_default_context()
        tls.check_hostname = False
        tls.verify_mode = ssl.CERT_NONE
        body = json.dumps({"title": title, "note": note, "isFocused": focused}).encode()
        query = urllib.parse.urlencode({"key": self._key})
        request = urllib.request.Request(
            f"{self._base_url}/api/items?{query}",
            data=body,
            headers={"Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS, context=tls) as response:
                return json.load(response)["id"]
        except urllib.error.HTTPError as error:
            raise EverdoApiError(f"Everdo's API refused the item: HTTP {error.code}") from error
        except (OSError, ValueError, KeyError) as error:
            raise EverdoApiError(
                f"Everdo's API at {self._base_url} did not answer properly: {error}"
            ) from error
