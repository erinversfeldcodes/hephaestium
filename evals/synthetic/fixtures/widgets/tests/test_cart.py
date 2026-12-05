import unittest

from src.cart import total


class TotalTest(unittest.TestCase):
    def test_adds_prices_times_quantities(self):
        self.assertEqual(total([(250, 2), (100, 1)]), 600)


if __name__ == "__main__":
    unittest.main()
