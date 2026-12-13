#!/usr/bin/env python3
"""F310 (`decisions/OPEN-QUESTIONS.md`; `tests/m7/results/m7-wp4-bf62.md`, "F310"): planted bugs in the fix. A whole-tier
dump's budget counts the rows' own bytes again (main's rule, so a 64 KiB-blob tier packs to four times
`ROWS_BYTES_MAX`), counts the packed JSON without its escapes, a voting follower streams any number of dumps up to
`HEAVY_READS` (main's rule), a learner is held to the follower's one dump, and the git data API's writes read the whole
tiers again. F353 (mutants 5 to 8): a credential shard the leader could not read renders 401 again, loses its
`retry-after`, refuses a push 401, or reads as `Unauthorized` at the edge. F334's search cut (mutants 9 to 12): an
issue's entry kept across a title change, a changed entry written without its delete, the last `wrote` of a batch
taken as the entry's text, or a row with no `wrote` taken as having no entry. Mutants 13 and 14: a ref delete reads the
whole tiers again, at the edge or on the member (BF-62's full rerun). Mutant 15: a human validate waits for its slot
with its body unread, so a caller that went away keeps its place (`gone-validate`). Plants one mutant at a time, runs the tests that guard it, and restores the file byte for byte. Each line
prints CAUGHT, MISSED, or DID NOT COMPILE. Run from the repository root:

    python3 tests/m0carried/plant357.py          # every mutant
    python3 tests/m0carried/plant357.py 0 2      # by number
"""
import os
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
HOSTED = 'crates/api/src/hosted.rs'
MEMBER = 'workers/site/src/member.rs'
EDGE = 'workers/edge/src/api.rs'
API_T = ['cargo', 'test', '-q', '-p', 'graftyard-api', '--test', 'surfaces', '--', 'an_oversized_tier_read']
SITE_T = ['cargo', 'test', '-q', '-p', 'graftyard-site', '--lib', '--', 'a_follower_serves_only', 'a_learner_serves']
EDGE_T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--', 'only_row_free']
# F353 (`decisions/DECISIONS.md`, "`notread-503`"): a credential shard the leader could not read is a retryable 503.
CRED = 'crates/identity/src/credential.rs'
IDENT = 'workers/edge/src/ident.rs'
NOTREAD_T = ['cargo', 'test', '-q', '-p', 'graftyard-api', '--test', 'surfaces', '--', 'an_unread_credential_shard']
PUSH_T = ['cargo', 'test', '-q', '-p', 'graftyard-git', '--lib', '--', 'an_unread_credential_shard']
IDENT_T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--', 'an_unread_credential_shard']
TIER = 'workers/site/src/tier.rs'
SEARCH_T = ['cargo', 'test', '-q', '-p', 'graftyard-site', '--lib', '--', 'search_holds_the_same_index']
NARROW = 'crates/api/src/narrow.rs'
NARROW_T = ['cargo', 'test', '-q', '-p', 'graftyard-api', '--test', 'narrow', '--', 'a_write_answer_is_its_rows']
SERVES_T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--', 'plan_reading_rest_writes_read_their_write_rows']
GONE_T = ['go', 'test', '-C', 'containers/git/server', '-count=1', '-run', 'TestGateHTTPGoneHumanValidateLeavesTheQueue', '.']

MUTANTS = [
    ("main's budget: a dump counts the rows' own bytes", HOSTED,
     '                    let bytes = packed_bytes(def.name, &k, &cols);',
     '                    let bytes: usize = k.iter().chain(&cols).map(|v| match v {\n'
     '                        Val::Text(t) => t.len(),\n'
     '                        Val::Blob(b) => b.len(),\n'
     '                        _ => 8,\n'
     '                    }).sum();', API_T),
    ("the packed count leaves out the escapes", HOSTED,
     "            self.0 += b.len() + b.iter().filter(|c| matches!(c, b'\"' | b'\\\\')).count();",
     '            self.0 += b.len();', API_T),
    ("main's follower: any number of dumps up to HEAVY_READS", MEMBER,
     '    if heavy && index && !leading && !learner && heavies >= FOLLOWER_DUMPS {',
     '    if heavy && index && !leading && !learner && heavies >= HEAVY_READS {', SITE_T),
    ("a learner is held to one dump", MEMBER,
     '    if heavy && index && !leading && !learner && heavies >= FOLLOWER_DUMPS {',
     '    if heavy && index && !leading && heavies >= FOLLOWER_DUMPS {', SITE_T),
    ("the git data API's writes read the whole tiers", EDGE,
     ' | ["git", "blobs" | "trees" | "commits" | "tags"])\n    )',
     ')\n    )', EDGE_T),
    ("F353: an unread credential shard is 401 again, so a valid token is told it is bad", CRED,
     '            CredentialRefusal::NotRead(_) => 503,', '            CredentialRefusal::NotRead(_) => 401,', NOTREAD_T),
    ("F353: the member's reply drops retry-after, so the 503 reaches the client with no retry hint", HOSTED,
     '"www-authenticate", "retry-after"];', '"www-authenticate"];', NOTREAD_T),
    ("F353: a push refused NotRead is 401 again, so git drops the credential", 'crates/git/src/group.rs',
     '"the leader could not read {c}, so the push was not decided; retry"), r.status())',
     '"the leader could not read {c}, so the push was not decided; retry"), 401)', PUSH_T),
    ("F353: the edge reads NotRead as Unauthorized, so its callers answer 401", IDENT,
     '    if e.starts_with("Unauthorized(NotRead(") {', '    if e.is_empty() {', IDENT_T),
    # F334's search cut (`decisions/DECISIONS.md`, "`search-diff`"): each leaves an index that differs from the old
    # build's.
    ("search-diff: an issue's entry is kept when only its title changed", TIER,
     '    if had.as_ref() == Some(&now) {',
     '    if had.as_ref().map(|h| h.as_ref().map(|x| &x.1)) == Some(now.as_ref().map(|x| &x.1)) {', SEARCH_T),
    ("search-diff: a changed entry is written without deleting the old one", TIER,
     '    if had != Some(None) {', '    if had.is_none() {', SEARCH_T),
    ("search-diff: the last wrote of a batch, not the first, says what the entry holds", TIER,
     '            self.0.entry((table.to_owned(), key.to_vec())).or_insert(Some(old.cloned()));',
     '            self.0.insert((table.to_owned(), key.to_vec()), Some(old.cloned()));', SEARCH_T),
    ("search-diff: a row buffered with no wrote is taken as having had no entry", TIER,
     '            self.0.entry((table.to_owned(), key.to_vec())).or_insert(None);',
     '            self.0.entry((table.to_owned(), key.to_vec())).or_insert(Some(None));', SEARCH_T),
    # BF-62's full rerun (graft-m7full2): 161 branch deletes read the whole tiers and answered 503 "too large".
    ("the edge sends a ref delete a whole-tier read again", NARROW,
     '        ("PATCH" | "DELETE", ["git", "refs", _, ..]) => true,',
     '        ("PATCH", ["git", "refs", _, ..]) => true,', SERVES_T),
    ("the member answers a ref delete's write read whole", NARROW,
     '        ("DELETE", ["git", "refs", reference @ ..]) => {',
     '        ("DELETE", ["git", "refs", reference @ ..]) if false => {', NARROW_T),
    ("gone-validate: a human validate waits for its slot with its body unread", 'containers/git/server/main.go',
     '\t\tio.CopyN(&pre, r.Body, preReadMax+1)', '\t\tio.CopyN(&pre, r.Body, 0)', GONE_T),
]


def main():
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
            r = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, timeout=1800)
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
