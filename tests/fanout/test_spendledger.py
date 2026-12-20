#!/usr/bin/env python3
"""spendledger.py's arithmetic, with no API call: readings spread into UTC hours, a window's prorated share, and what
`added` gives back once the meter has forgotten an install but not while it still names it.

    python3 tests/fanout/test_spendledger.py"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import spendledger as sl  # noqa: E402

REC = {"prefix": "graft-x-", "from": "2026-12-20T11:30:00Z", "to": "2026-12-20T13:30:00Z", "usd": 9.0,
       "hours": sl.hourly([(sl.ts("2026-12-20T11:30:00Z"), 0.0), (sl.ts("2026-12-20T12:30:00Z"), 3.0),
                           (sl.ts("2026-12-20T13:30:00Z"), 9.0)])}


class Ledger(unittest.TestCase):
    def test_increments_split_across_hours(self):
        # $3 over 11:30-12:30 and $6 over 12:30-13:30, each split half and half across the hour boundary.
        self.assertEqual(REC["hours"], {"2026-12-20T11:00:00Z": 1.5, "2026-12-20T12:00:00Z": 4.5, "2026-12-20T13:00:00Z": 3.0})

    def test_a_reading_that_falls_adds_nothing(self):
        h = sl.hourly([(0.0, 0.0), (1800.0, 2.0), (2700.0, 1.5), (3600.0, 2.5)])
        self.assertAlmostEqual(sum(h.values()), 2.5)

    def test_window_prorates_partial_hours(self):
        # 12:30-13:15: half of 12:00's 4.5 and a quarter of 13:00's 3.0.
        self.assertAlmostEqual(sl.in_window(REC, "2026-12-20T12:30:00Z", "2026-12-20T13:15:00Z"), 2.25 + 0.75)
        self.assertAlmostEqual(sl.in_window(REC, "2026-12-20T00:00:00Z", "2026-12-21T00:00:00Z"), 9.0)

    def test_added_is_what_the_meter_no_longer_names(self):
        sl.records = lambda a, b: [REC]
        day = ("2026-12-20T00:00:00Z", "2026-12-21T00:00:00Z")
        self.assertAlmostEqual(sl.added(*day, lambda p: 0.0)["graft-x-"], 9.0, msg="torn down: all of it")
        self.assertAlmostEqual(sl.added(*day, lambda p: 8.9)["graft-x-"], 0.1, msg="still metered: the gap only")
        self.assertEqual(sl.added(*day, lambda p: 12.0)["graft-x-"], 0.0, msg="never below 0")


if __name__ == "__main__":
    unittest.main()
