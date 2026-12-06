from src.pricing import order_total_cents


def test_two_lines_with_tax_rounded_to_a_cent():
    assert order_total_cents([(1000, 2), (505, 1)]) == 2705


def test_empty_order_is_zero():
    assert order_total_cents([]) == 0
