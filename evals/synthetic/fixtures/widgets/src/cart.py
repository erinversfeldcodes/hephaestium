"""A shopping cart. An item is a pair of a price in cents and a quantity."""


def total(items):
    return sum(price * quantity for price, quantity in items)


def with_tax(cents, rate):
    raise NotImplementedError
