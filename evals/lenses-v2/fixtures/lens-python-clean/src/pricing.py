"""Order pricing, in whole cents."""

TAX_PERCENT = 8


def order_total_cents(lines: list[tuple[int, int]]) -> int:
    subtotal = sum(price_cents * quantity for price_cents, quantity in lines)
    return (subtotal * (100 + TAX_PERCENT) + 50) // 100
