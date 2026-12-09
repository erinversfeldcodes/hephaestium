import requests

RATES_URL = "https://rates.example.com/v1/latest"


def fetch_rate(currency):
    response = requests.get(RATES_URL, params={"currency": currency})
    response.raise_for_status()
    return response.json()["rate"]
