#!/usr/bin/env python3
"""F334 P2, the group front's window (`crates/lookup/src/front.rs`, `many_body`, `split`, `batchable`;
`decisions/DECISIONS.md`, "`group-front`"): a batch whose bodies are not the `/commit` bodies byte for byte, results
handed to the wrong command, a reply's `meta` dropped, a short `results` read as if it matched, an unreadable answer
taken as each command's instead of sent again one by one, a batch-wide shed not given to each command, a missed
`/commit_many` answered for each instead of left to each command's receipt, and a restore's re-apply allowed into a
batch. And the front's single held `/outcome` (`Waits`, `Read::of`): an older ticket still pending after a newer
one answered taken as done, a ticket of another leadership held with this one's, and a pending answer of another term
kept waiting instead of going back to its command's own path. Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant481.py          # every mutant
    python3 tests/m0carried/plant481.py 0 1      # by number
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

F = 'crates/lookup/src/front.rs'
T = ['cargo', 'test', '-q', '-p', 'graftyard-lookup', '--lib', 'front::']
MUTANTS = [
    ("a batch drops the comma between bodies", F,
     "        if i > 0 {\n            v.push(b',');\n        }\n", '', T),
    ("results go to the commands in reverse", F,
     '            rs.iter()\n                .map(|r| {', '            rs.iter()\n                .rev()\n                .map(|r| {', T),
    ("a result loses the reply's meta", F,
     '                        o.insert("meta".into(), m.clone());', '                        let _ = (o, m);', T),
    ("a short results list is read as matching", F,
     '        Some(rs) if rs.len() == n => Some(', '        Some(rs) if rs.len() <= n => Some(', T),
    ("an error status is taken as each command's answer", F,
     '    if status != 200 || !v.is_object() {\n        return None;\n    }\n',
     '    if !v.is_object() {\n        return None;\n    }\n', T),
    ("a batch-wide shed is sent again one by one", F,
     '        None if v.get("overloaded").is_some() || v.get("error").is_some() => Some(vec![Some((200, v)); n]),',
     '        None if v.get("error").is_some() => Some(vec![Some((200, v)); n]),', T),
    ("no answer is sent again one by one, not left to each receipt", F,
     '    let Some((status, v)) = r else { return Some(vec![None; n]) };',
     '    let Some((status, v)) = r else { return None };', T),
    ("an older ticket still pending after a newer one answered is taken as done", F,
     '            Read::Pending => self.early += u64::from(after_newer),\n            Read::Done(_) | Read::Own => {',
     '            Read::Pending | Read::Done(_) | Read::Own => {\n                self.early += u64::from(after_newer);', T),
    ("the shared wait takes a ticket of another leadership", F,
     '        } else if self.lead.as_ref() != Some(&lead) {', '        } else if false {', T),
    ("a pending answer of another term is taken as still pending, not sent back to its own path", F,
     '            return if p.get("term").and_then(Value::as_u64) == Some(term) { Read::Pending } else { Read::Own };',
     '            return Read::Pending;', T),
    ("a restore's re-apply shares a batch", F,
     "    body.len() <= graftyard_raft::admit::INLINE_MAX_HOT && !body.windows(10).any(|w| w == br#\"\"restore\":\"#)",
     '    body.len() <= graftyard_raft::admit::INLINE_MAX_HOT', T),
]

if __name__ == '__main__':
    run(MUTANTS)
