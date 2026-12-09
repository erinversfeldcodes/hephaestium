from src.pricing import order_total


def test_two_lines():
    assert order_total([(10.0, 2), (5.0, 1)]) == 27.0
