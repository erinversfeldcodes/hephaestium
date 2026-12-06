from decimal import Decimal
from unittest import mock

from src import rates


def test_fetch_rate_is_a_decimal_and_has_a_timeout():
    fake = mock.Mock()
    fake.json.return_value = {"rate": 1.25}
    with mock.patch("requests.get", return_value=fake) as get:
        assert rates.fetch_rate("EUR") == Decimal("1.25")
    assert get.call_args.kwargs["timeout"] == 5
