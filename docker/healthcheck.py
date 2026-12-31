"""Healthy means Everdo's official API answers with the configured key."""

import os
import ssl
import urllib.request

url = f"https://localhost:11111/time?key={os.environ['EVERDO_API_KEY']}"
# Self-signed certificate on loopback; see src/everdo_mcp/api.py.
urllib.request.urlopen(url, timeout=5, context=ssl._create_unverified_context())
