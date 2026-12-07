#!/usr/bin/env python3
"""`named-refs` (`containers/git/server/main.go`, `snapshotNamed`): a REST ref write's detail-only validate reads only
its updates' refs and HEAD, and answers as the snapshot of every ref does. Each mutant breaks one part of it. Run from
the repository root:

    python3 tests/namedrefs/plant.py          # every mutant
    python3 tests/namedrefs/plant.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'm0carried'))
from plant121 import run  # noqa: E402

MAIN_GO = 'containers/git/server/main.go'
GO = ['sh', '-c', 'cd containers/git/server && go test -count=1 -run "TestNamedSnapshot|TestValidateDetail|TestValidateOnTheDisk" ./...']
MUTANTS = [
    ("HEAD is read but not cut, so a write's new commits include everything the default branch holds", MAIN_GO,
     '\t\ts.refs["HEAD"] = h\n\t\tcut(h)\n', '\t\ts.refs["HEAD"] = h\n', GO),
    ("HEAD is not read, so a write's merge base and paths are taken against nothing", MAIN_GO,
     '\tif err == nil && prefix == "" {\n\t\t// Unborn', '\tif false && err == nil && prefix == "" {\n\t\t// Unborn', GO),
    ("the refs below a name are kept, so the write reads refs it does not name", MAIN_GO,
     '\t\tif key, ok := names[f[1]]; ok {\n', '\t\tif key, ok := names[f[1]]; ok || true {\n\t\t\tif !ok {\n\t\t\t\tkey = f[1]\n\t\t\t}\n', GO),
    ("a fork's write reads the root's refs, not its namespace's", MAIN_GO,
     '\t\tnames[prefix+u.Ref] = u.Ref\n', '\t\tnames[u.Ref] = u.Ref\n', GO),
    ("an update's old tip is not cut, so a fast-forward's new commits include the branch's history", MAIN_GO,
     '\t\t\ts.refs[key] = f[0]\n\t\t\tcut(f[0])\n', '\t\t\ts.refs[key] = f[0]\n', GO),
]

if __name__ == '__main__':
    run(MUTANTS)
