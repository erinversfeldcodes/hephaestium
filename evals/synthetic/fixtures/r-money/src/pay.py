"""Charging a card."""


def charge_cents(price_dollars, quantity):
    # Money is held as a float of dollars.
    total = price_dollars * quantity
    return int(total * 100)


def split(total_cents, ways):
    share = total_cents // ways
    return [share] * ways
