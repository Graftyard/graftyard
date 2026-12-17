#!/usr/bin/env python3
"""`validate-hedge`: planted bugs in a human push's validate hedge (`workers/edge/src/lib.rs` `hedged` and
`validate_hedge`, `HedgeBudget`; `decisions/DECISIONS.md`, "`validate-hedge`"), and in the multi-pack-index count of
adopted packs (`containers/git/server/main.go`, `midxAfterIngest`'s callers; "`midx-adopt`"), the order cold marks
make (`cold_order`; "`cold-lapse`") and maintenance's pack
ceiling (`containers/git/server/maint.go`, `maintPackMax`; "`maint-yield`"). Plants one mutant at a time, runs
the test that guards it, and restores the file byte for byte. Each line prints CAUGHT, MISSED, or DID NOT COMPILE. Never run it under
`timeout`: a kill leaves the mutant in place. Run from the repository root:

    python3 tests/m0carried/plant85.py          # every mutant
    python3 tests/m0carried/plant85.py 0 3      # by number
"""
import os
import signal
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
LIB = 'workers/edge/src/lib.rs'
ED = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--', 'a_human_validate']
CL = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--', 'a_marked_shard_stays_behind']
# `midx-adopt`: the same row's other half, a validated pack's adoption counted toward the multi-pack-index.
GIT = 'containers/git/server/main.go'
GO = ['go', '-C', 'containers/git/server', 'test', '-count=1', '-run', 'TestAdoptedPacksCountTowardTheMultiPackIndex', '.']
# `maint-yield`'s pack ceiling, amended with the same row.
MAINT = 'containers/git/server/maint.go'
GOM = ['go', '-C', 'containers/git/server', 'test', '-count=1', '-run', 'TestARepackPastThePackCeilingStartsWhateverHoldsIt', '.']

MUTANTS = [
    ("no hedge: a human validate waits on one shard, as mt16's straddler did", LIB,
     '    (!agent).then_some(VALIDATE_HEDGE)', '    (agent && !agent).then_some(VALIDATE_HEDGE)', ED),
    ("an agent's validate is hedged too", LIB,
     '    (!agent).then_some(VALIDATE_HEDGE)', '    (agent || !agent).then_some(VALIDATE_HEDGE)', ED),
    ("the last try is passed by a hedge (G30, `chain-wait`)", LIB,
     '            timer = hedge.filter(|_| out.started < n)', '            timer = hedge.filter(|_| out.started <= n)', ED),
    ("a slow try past a spent budget is not marked cold, so the isolate keeps sending to it (the hedge bed's 3,751)",
     LIB, '    note(cold, key, Seen::Passed, now);\n    budget.take()\n',
     '    budget.take() && {\n        note(cold, key, Seen::Passed, now);\n        true\n    }\n', ED),
    ("a late answer warms its shard, clearing the cold mark its hedge set (the hedge bed's 1,038)", LIB,
     '        Some(h) if ms > h.as_millis() as u64 => Seen::Passed,\n', '', ED),
    ("the budget is ignored: a spent isolate still hedges every slow validate (graft-m7full4)", LIB,
     '                if passed(i) {', '                if passed(i) || true {', ED),
    ("a hedge abandons the slow try (a deadline, not a hedge)", LIB,
     '                    out.hedged = true;\n                    due = 1;',
     '                    out.hedged = true;\n                    running.clear();\n                    due = 1;', ED),
    ("the hedge starts every site left, as graft-m7full4's amplifying hedge did", LIB,
     '                    due = 1;', '                    due = n - out.started;', ED),
    ("a hedge never leaves the window, so a spent isolate never hedges again", LIB,
     's + HEDGE_WINDOW <= self.seen', 's + HEDGE_WINDOW < self.seen', ED),
    ("one hedge over the budget", LIB,
     'if self.hedges.len() >= HEDGE_MAX {', 'if self.hedges.len() > HEDGE_MAX {', ED),
    ("a 422 from the hedged shard does not decide", LIB,
     '            Some((i, r @ (Ok(_) | Err((422, _))))) => {', '            Some((i, r @ Ok(_))) => {', ED),
    ("/ingest-batch's adopted packs are not counted toward the multi-pack-index", GIT,
     '\t\t\tmidxAfterIngest(net, rp)\n\t\t\tresults[i] = "done"\n\t\t\tcontinue\n', '\t\t\tresults[i] = "done"\n\t\t\tcontinue\n', GO),
    ("/ingest's adopted pack is not counted toward the multi-pack-index", GIT,
     '\t\t\terr = record(rp, want, name, filepath.Join(rp, "objects"), sent)\n\t\t\tmidxAfterIngest(net, rp)\n',
     '\t\t\terr = record(rp, want, name, filepath.Join(rp, "objects"), sent)\n', GO),
    ("client CPU still defers a repack past the pack ceiling (graft-m7full4's 635 s at 2,155 packs)", MAINT,
     '\tbusy := cpuP99() > fanoutUp && deferred < cpuDeferMax && !over\n',
     '\tbusy := cpuP99() > fanoutUp && deferred < cpuDeferMax\n', GOM),
    ("a hold still defers a repack past the pack ceiling", MAINT,
     '\theld := now.Before(maint.until) && deferred < maintDeferMax && !over\n',
     '\theld := now.Before(maint.until) && deferred < maintDeferMax\n', GOM),
    ("a hold stops a repack started past the pack ceiling", MAINT,
     'cancel, deferred >= maintDeferMax || over\n', 'cancel, deferred >= maintDeferMax\n', GOM),
    ("the ceiling counts at the line, not past it", MAINT,
     '\tover := unkept > maintPackMax\n', '\tover := unkept >= maintPackMax\n', GOM),
    # `cold-lapse` (graft-m7full20): a shard whose mark lapsed stays behind the unmarked ones while another is live.
    ("a lapsed mark counts as warm, so site c goes first again while the warm pair keeps passing", LIB,
     '        sites.sort_by_key(|s| mark(s).is_some());', '        sites.sort_by_key(|s| mark(s).is_some_and(|c| c.until > now));', CL),
    ("the order keeps a cold shard last after every mark lapsed, so a slow home is never asked again", LIB,
     '    if sites.iter().any(|s| mark(s).is_some_and(|c| c.until > now)) {', '    if !sites.is_empty() {', CL),
    ("marks are ignored: a passed shard is tried first", LIB,
     '        sites.sort_by_key(|s| mark(s).is_some());', '        sites.sort_by_key(|_| false);', CL),
]


def main():
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    pick = [int(a) for a in sys.argv[1:]] or range(len(MUTANTS))
    caught = 0
    for i in pick:
        name, f, old, new, cmd = MUTANTS[i]
        p = os.path.join(ROOT, f)
        orig = open(p, 'rb').read()
        text = orig.decode()
        if text.count(old) != 1:
            print(f'{i} {name}: anchor found {text.count(old)} times')
            sys.exit(2)
        try:
            open(p, 'w').write(text.replace(old, new))
            r = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, timeout=1800, stdin=subprocess.DEVNULL)
            out = r.stdout + r.stderr
            if r.returncode == 0:
                verdict = 'MISSED'
            elif 'error[E' in out or 'could not compile' in out:
                verdict = 'DID NOT COMPILE'
            else:
                verdict = 'CAUGHT'
                caught += 1
        finally:
            open(p, 'wb').write(orig)
        print(f'{i} {name}: {verdict}', flush=True)
    print(f'{caught} of {len(pick)} caught')
    sys.exit(0 if caught == len(pick) else 1)


if __name__ == '__main__':
    main()
