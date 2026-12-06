from unittest import mock

from src import rates


def test_fetch_rate():
    fake = mock.Mock()
    fake.json.return_value = {"rate": 1.25}
    with mock.patch("requests.get", return_value=fake):
        assert rates.fetch_rate("EUR") == 1.25
