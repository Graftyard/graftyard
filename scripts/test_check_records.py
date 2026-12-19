#!/usr/bin/env python3
"""check_records' question checks against a small file built here, and against main's file at 59816613, where LR-8's
CLI row reused F390, M8-WP2's issue-list filter (renumbered F392 in 40e776e5). Run: python3 scripts/test_check_records.py
"""
import os
import subprocess
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_records as c  # noqa: E402


def questions(rows):
	"""An OPEN-QUESTIONS file with `rows` (id, section, state) and the counts they make."""
	out = []
	for name in c.SECTIONS:
		out += [f"## {name}", "", "| Id | Question | State |", "| --- | --- | --- |"]
		out += [f"| {i} | q | {s} |" for i, n, s in rows if n == name]
		out.append("")
	out += ["## Counts", "", "| Group | Rows | Closed | Open | Backlog |", "| --- | --- | --- | --- | --- |"]
	tot = [0, 0, 0, 0]
	for name in c.SECTIONS + ["Total"]:
		mine = [s for i, n, s in rows if n == name or name == "Total"]
		k = [len(mine), sum(s == "Closed" for s in mine), sum(s.startswith("Open") for s in mine),
			sum(s.startswith("Backlog") for s in mine)]
		out.append(f"| {name} | {' | '.join(map(str, k))} |")
	return "\n".join(out) + "\n"


def problems(text):
	p = []
	c.check_questions(text, {"M8-WP9"}, p)
	return p


class Questions(unittest.TestCase):
	def test_distinct_ids_pass(self):
		self.assertEqual(problems(questions([("F1", "Agents", "Closed"), ("F2", "Costs", "Open: M8-WP9")])), [])

	def test_an_id_used_twice_fails_naming_both_sections(self):
		p = problems(questions([("F1", "Agents", "Closed"), ("F1", "Costs", "Closed"), ("F2", "Costs", "Closed")]))
		self.assertEqual(len(p), 1, p)
		self.assertIn("F1: the id is used twice (Agents and Costs)", p[0])

	def test_the_same_id_twice_in_one_section_fails(self):
		p = problems(questions([("F7", "Agents", "Closed"), ("F7", "Agents", "Closed")]))
		self.assertEqual(len(p), 1, p)
		self.assertIn("F7: the id is used twice (Agents and Agents)", p[0])

	def test_main_at_59816613_with_f390_twice_fails(self):
		r = subprocess.run(["git", "show", "59816613f:decisions/OPEN-QUESTIONS.md"], cwd=c.ROOT, capture_output=True,
			text=True)
		if r.returncode != 0:
			self.skipTest("59816613f is not in this checkout's history")
		dup = [x for x in problems(r.stdout) if "used twice" in x]
		self.assertEqual(len(dup), 1, dup)
		self.assertIn("F390: the id is used twice", dup[0])


if __name__ == "__main__":
	unittest.main()
