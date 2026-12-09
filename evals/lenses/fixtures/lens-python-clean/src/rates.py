from decimal import Decimal

import requests

RATES_URL = "https://rates.example.com/v1/latest"
TIMEOUT_SECONDS = 5


def fetch_rate(currency: str) -> Decimal:
    response = requests.get(
        RATES_URL, params={"currency": currency}, timeout=TIMEOUT_SECONDS
    )
    response.raise_for_status()
    return Decimal(str(response.json()["rate"]))
