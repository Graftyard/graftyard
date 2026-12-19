# The GHES migration guide, run on an evaluation install

**`docs/ghes-migration.md` ran end to end on 2026-12-19 on a local evaluation install at $0, after two doc fixes.**
`tests/m8/ghesdocs/run.sh` builds the install from `graftyard evaluation bundle` with the release's formats plus the
import's (`tests/importbed/formats.txt`), creates the first site admin from the admin guide, then follows the guide's
steps 1 to 5 on `tests/importbed/archive.py`'s synthetic archive and its "Checking the import" list. Every check passed
and workerd logged no wasm trap. F253 stays open: the archive is synthetic.

## What the run checked

- "Before you start": `placement set default solo --sites 0` on the evaluation install.
- The first site admin: `admin name-install`, `admin account` twice, each sent with `import send`; the
  `--token-out` token reads `/user` as `m7yc`, the login step 1 maps.
- Steps 2 to 5: four logins claimed, the accounts stage, the repository, `owner.json`, every step of `requests.json`
  committed (a 7 MB pack and a 12 MB release asset uploaded in pieces), and `reissue.json` lists four users.
- "Checking the import": issues and pull requests 1, 3, 4 and 7 keep numbers, titles, states and authors (`ghost`
  for the one with no account); #3 is merged with the archive's merge commit; a real `git clone` shows the archive's
  branches and tag; the release with its asset; the label and milestone; main's protection; the attachment from its
  rewritten link; the webhook with no delivery.

## What the docs got wrong, now fixed

| Gap | What the run hit | Fix |
| --- | --- | --- |
| Answer file name | The guide and `deploy/install/README.md` said `claims.json.sent.json`; `import send` writes `claims.sent.json` (`Path::with_extension`) | Both say `.json` becomes `.sent.json`; so does `import send --out`'s help |
| A repository the import creates | Step 3's `CreateRepoWith` committed, then step 4's uploads answered 503 "has no RepoOwner row" for good: the owner row is the audit finisher's to write, and the finisher runs only once formats 16.3, 17.3 and 18.4 are enabled. An evaluation install cannot enable any format after it starts (`release enable-formats`: "format 16.1 is not read by the release site 0 reports"), and a production install that has not enabled the audit formats meets the same wall | Step 3 says so, and gives the path that works without them: send the stage up to the create (`--to`), create the empty repository through the API as an admin of the owner org, then send the whole stage, whose create answers `Taken` |
| Evaluation installs | The guide named only `tri` for `default_placement` | It gives `solo --sites 0` too, and a section on a trial import on an evaluation install |

## Not checked

The REST migrations export (needs `GRAFTYARD_MIGRATIONS=1`, which the evaluation bundle does not bind), sign-in of
imported users (step 6), and no Actions run from the import (the evaluation install has no runner; importbed checks
it with a control).
