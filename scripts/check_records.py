#!/usr/bin/env python3
"""Check that every gate row and every open question has a state, and that the counts match the rows.

Usage: python3 scripts/check_records.py

build/BUILD-PLAN.md, "## Coverage table": every row ends with a State cell and an Evidence cell. The State is one of
`Passed`, `Met at 90%`, `Met on a ruling`, `Dropped`, `Open: <package>`, `Not run: <package>`, or `Backlog: <why it
does not block launch>`. The Evidence cell names at least one path in backticks, each under tests/ and present in the
checkout; CI's design job leaves tests/fanout/raw/ out of its checkout, so a path there fails too. The table's opening
sentence must give the real row count, in total and per prefix (B0, BM, BF, L0, LM, LF).

decisions/OPEN-QUESTIONS.md, the six question sections: every row ends with a State cell, `Closed`, `Open: <package>`,
or `Backlog: <why it does not block launch>`. A package is one still open: M7-WP8 or a Milestone 8 package that has a
heading in build/BUILD-PLAN.md. `## Counts` must give each section's rows, closed, open, and backlog counts and the
total. A question id appears once across the six sections. Exit code 1 lists each problem with what to write instead.
`scripts/test_check_records.py` tests the question checks.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLAN = ROOT / "build/BUILD-PLAN.md"
QUESTIONS = ROOT / "decisions/OPEN-QUESTIONS.md"
SECTIONS = ["Foundation and protocol", "Cloudflare platform facts", "Git and storage", "Release and operations", "Agents",
	"Costs"]
PREFIXES = ["B0", "BM", "BF", "L0", "LM", "LF"]
GATE_STATES = re.compile(r"(Passed|Met at 90%|Met on a ruling|Dropped)$|(Open|Not run): (\S+)$|Backlog: \S.*$")
QUESTION_STATES = re.compile(r"Closed$|Open: (\S+)$|Backlog: \S.*$")
# Packages that can own open work: M7's gate until its sealed row passes, and Milestone 8's packages.
OWNERS = re.compile(r"M7-WP8|M8-WP\d+")
UNCHECKED_OUT = "tests/fanout/raw/"


def section(text, heading):
	"""The lines under `## heading`, up to the next `## `."""
	out, inside = [], False
	for line in text.splitlines():
		if line.startswith("## "):
			inside = line[3:].strip() == heading
		elif inside:
			out.append(line)
	return out


def table_rows(lines):
	"""Body rows of every table in lines: (first cell, last cells), skipping header and separator rows."""
	for line in lines:
		if not line.startswith("| ") or line.startswith("| ---") or line.startswith(("| Row |", "| Id |", "| Group |")):
			continue
		cells = [c.strip() for c in line.strip().strip("|").split(" | ")]
		yield cells[0], cells


def owner_problem(owner, packages):
	if not OWNERS.fullmatch(owner) or owner not in packages:
		return f"`{owner}` is not an open package; name M7-WP8 or an M8-WPn package, or write `Backlog: <why>`"
	return None


def check_coverage(plan, packages, problems):
	lines = section(plan, "Coverage table")
	counts = dict.fromkeys(PREFIXES, 0)
	for row, cells in table_rows(lines):
		prefix = row.split("-")[0]
		if prefix in counts:
			counts[prefix] += 1
		where = f"build/BUILD-PLAN.md, coverage row {row}"
		if len(cells) < 6:
			problems.append(f"{where}: no State and Evidence cells")
			continue
		state, evidence = cells[-2], cells[-1]
		m = GATE_STATES.fullmatch(state)
		if not m:
			problems.append(f"{where}: State `{state}` is not one of Passed, Met at 90%, Met on a ruling, Dropped, "
				"Open: <package>, Not run: <package>, Backlog: <why>")
		elif m.group(3) and (p := owner_problem(m.group(3), packages)):
			problems.append(f"{where}: {p}")
		paths = re.findall(r"`([^`]+)`", evidence)
		if not paths:
			problems.append(f"{where}: Evidence names no path in backticks")
		for path in paths:
			if not path.startswith("tests/"):
				problems.append(f"{where}: evidence `{path}` is not under tests/")
			elif path.startswith(UNCHECKED_OUT):
				problems.append(f"{where}: evidence `{path}` is under {UNCHECKED_OUT}, which CI does not check out")
			elif not (ROOT / path).exists():
				problems.append(f"{where}: evidence `{path}` does not exist")
	total = sum(counts.values())
	want = f"There are {total} rows: " + ", ".join(f"{counts[p]} {p}" for p in PREFIXES[:-1]) \
		+ f", and {counts['LF']} LF."
	if want not in "\n".join(lines):
		problems.append(f"build/BUILD-PLAN.md, \"Coverage table\": the opening sentence must read \"{want}\"")
	return total


def check_questions(text, packages, problems):
	tally, seen = {}, {}
	for name in SECTIONS:
		t = tally[name] = {"Rows": 0, "Closed": 0, "Open": 0, "Backlog": 0}
		for qid, cells in table_rows(section(text, name)):
			t["Rows"] += 1
			if qid in seen:
				problems.append(f"decisions/OPEN-QUESTIONS.md, {qid}: the id is used twice ({seen[qid]} and {name}); "
					"give the newer row the next free id and update what cites it")
			seen.setdefault(qid, name)
			state = cells[-1]
			m = QUESTION_STATES.fullmatch(state)
			if len(cells) < 3 or not m:
				problems.append(f"decisions/OPEN-QUESTIONS.md, {qid}: last cell `{state[:60]}` is not a State: "
					"Closed, Open: <package>, or Backlog: <why it does not block launch>")
				continue
			t[state.split(":")[0]] += 1
			if m.group(1) and (p := owner_problem(m.group(1), packages)):
				problems.append(f"decisions/OPEN-QUESTIONS.md, {qid}: {p}")
	total = {k: sum(t[k] for t in tally.values()) for k in ("Rows", "Closed", "Open", "Backlog")}
	have = {cells[0]: cells[1:] for _, cells in table_rows(section(text, "Counts"))}
	for name, t in [*tally.items(), ("Total", total)]:
		want = [str(t[k]) for k in ("Rows", "Closed", "Open", "Backlog")]
		if have.get(name) != want:
			problems.append(f"decisions/OPEN-QUESTIONS.md, \"Counts\": the {name} row must read "
				f"| {name} | {' | '.join(want)} |")
	return total["Rows"]


def main():
	plan = PLAN.read_text()
	packages = set(re.findall(r"^### (M\d+-WP\d+[a-z]?)\. ", plan, re.M))
	problems = []
	gates = check_coverage(plan, packages, problems)
	questions = check_questions(QUESTIONS.read_text(), packages, problems)
	print("\n".join(problems) if problems else f"check_records: OK, {gates} coverage rows, {questions} questions")
	return 1 if problems else 0


if __name__ == "__main__":
	sys.exit(main())
