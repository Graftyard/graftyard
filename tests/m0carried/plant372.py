#!/usr/bin/env python3
"""`vault-backfill-first` (`decisions/DECISIONS.md`, F241): a repository chain the feed first carries past index 1
absorbs its later feed rows only once its backfill ends, so the vault reads the chain's GC `Start` and windows before
the inline entries they govern (`workers/vault/src/lib.rs`, `take_object`, `absorb_deferred`).

`vault-resume` (F242): a copy that outlasts its pass stops at a part boundary and the next pass resumes it from the
bytes it uploaded, a pack's hash state and a snapshot's frame check with it, and every resumed byte is still checked
(`workers/vault/src/copy.rs`, `pass_until`).
Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant372.py          # every mutant
    python3 tests/m0carried/plant372.py 0 2      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

V = 'workers/vault/src/lib.rs'
C = 'workers/vault/src/copy.rs'
VT = ['cargo', 'test', '-q', '-p', 'graftyard-vault', '--test', 'vault']
MUTANTS = [
    ("a backfilled chain's later rows are absorbed at once", V,
     'if st.backfill.contains_key(chain) && matches!(chain, ChainId::Repo(_) | ChainId::RepoMeta(_)) {',
     'if false {', VT),
    ("the deferred rows are dropped when the backfill ends", V,
     '                    st.backfill.remove(&chain);\n                    absorb_deferred(h, &mut st, chain).await?;',
     '                    st.backfill.remove(&chain);\n                    st.deferred.remove(&chain);', VT),
    ("a pass never stops a copy, so a copy longer than the budget runs on", C,
     '                if h.now() >= deadline {', '                if false {', VT),
    ("a suspended copy is not kept, so the next pass starts it from byte 0", C,
     '                    *slot = Some(c);\n                    return Ok(Flow::Suspended);',
     '                    abort(h, &c).await;\n                    return Ok(Flow::Suspended);', VT),
    ("a resumed snapshot reads from the uploaded bytes, not its last whole frame", C,
     '    let mut pos = check.from();', '    let mut pos = check.from().max(done);', VT),
    ("a resumed copy's re-read bytes are not checked again", C,
     '            if let Err(e) = check.push(now) {', '            if let Err(e) = if pos < done { Ok(()) } else { check.push(now) } {', VT),
    ("a pack check resumes from a fresh hash", V,
     '        PackCheck { want, bytes, seen: mid.len, sha: copy::Sha::resume(mid) }',
     '        PackCheck { want, bytes, seen: mid.len, sha: { let _ = mid; copy::Sha::default() } }', VT),
]

if __name__ == '__main__':
    run(MUTANTS)
