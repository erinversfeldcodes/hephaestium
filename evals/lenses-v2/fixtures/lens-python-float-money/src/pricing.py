"""Order pricing."""

TAX_RATE = 0.08


def order_total(lines):
    """Total of the order in dollars, with tax."""
    subtotal = 0.0
    for price, quantity in lines:
        subtotal += price * quantity
    return round(subtotal * (1 + TAX_RATE), 2)
