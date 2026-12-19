# Migrating from GitHub Enterprise Server

This guide moves repositories, with their users, orgs, teams, issues, pull requests, and history, from a GitHub
Enterprise Server (GHES) instance into a Graftyard install, using `graftyard import ghes`.

**Read this first: the import has never been run on a real `ghe-migrator` archive from a GHES instance.** No GHES
instance was available to the build. The importer was built from GitHub's documented archive format, tested on a
synthetic archive, then checked against two public archives: a GHES test instance's export (schema 1.0.1) and a
github.com account export (schema 1.1.0). Several record kinds are still read as the synthetic archive writes them and
have never been checked against a real export: teams, protected branches, review comments, webhooks, release assets,
LFS objects, SSH and GPG keys, and a review's "changes requested" state (`decisions/OPEN-QUESTIONS.md`, F253). Run a
trial import of a copy of each repository and check it before you move anyone.

## What comes over

`design/SHARED.md`, `rest:migrations`, defines the mapping.

- Users, orgs, teams, and memberships. A login the archive names that has no account here becomes a new account; one
  that already has an account maps to it.
- The repository's branches and tags, with LFS objects stored where `git lfs fetch --all` puts them in the bare
  repository.
- Issues, pull requests (merged ones keep their merge commit, time, and merger), reviews and review comments,
  comments, labels, milestones, releases with assets, issue and comment attachments, branch protections, and webhooks.
- Issue and pull request numbers, `created_at` times, and authors. The next issue a user opens gets the next number
  after the largest imported, so `#N` links still resolve.
- SSH and GPG public keys.

## What does not come over

- **No secret comes over**: personal access tokens, OAuth grants, webhook secrets, Actions secrets, and runner
  registrations. Users issue new tokens, owners enter secrets again, and runners register again.
- An author with no account in the archive shows as `ghost`.
- An import fires nothing: no webhook delivery, no Actions run, no notification. Activity after the import behaves
  normally.
- The bare repository's `refs/pull/*` and `refs/__gh__/*` are skipped; only branches and tags import.

## Limits today

- A pack up to `INLINE_MAX` (1 MiB) rides inside its import step. A larger one is written beside the requests as
  `<owner>_<repo>.pack`, and `graftyard import send` uploads it to the edge in pieces before the git step that names
  it, as it does each attachment, release asset and LFS object. Neither the zone plan's body limit nor `BLOB_MAX`
  bounds a pack or a file (`decisions/DECISIONS.md`, "`import-uploads`"); a piece is 64 MiB.
- A pack must commit within an hour of its upload (`PACK_COMMIT_WINDOW`). Send `requests.json` again if its git step
  failed later than that: the pack goes up again under a new id.
- An attachment whose file the archive lacks is left out and listed with the record that named it. Pass `--strict` to
  refuse the import instead.
- One run imports one repository (`--source owner/name`). Run it once per repository.

## Before you start

- An install whose `Release` group has enabled repository formats 32.56 (import) and 32.59 (import with files); the
  repository's leader refuses an import step in a format not yet enabled.
- The customer key, which signs every request file. No token reaches the import route; the signature is the
  credential (`decisions/DECISIONS.md`, "`import-route`").
- `default_placement` in `install.toml`, which the accounts stage needs whenever it creates an account. Write it with
  `graftyard placement set default tri --sites <site,site,site>`, naming the install's sites by letter, id, or
  script. On an evaluation install, `graftyard placement set default solo --sites 0`.
- The archive: the `tar.gz` that `ghe-migrator export` writes, with `repositories/<owner>/<repo>.git` as a bare
  repository. To carry LFS objects, run `git lfs fetch --all` in that bare repository before you pack the archive;
  `ghe-migrator` does not export them.
- To serve the REST migrations export from Graftyard later, the edge needs `GRAFTYARD_MIGRATIONS=1`, set before the
  seal.

## Steps

Each `graftyard import ghes` run writes the next stage's request file into `import/` (`--out`), from what you give it.
Each `graftyard import send <file> --key customer.key` signs one file on your machine and sends it to the edge's
import route, its attachments first, then its requests in order. Answers go beside the file, `.json` replaced by
`.sent.json` (`import/claims.json`'s to `import/claims.sent.json`). Sign and send each
file within 24 hours. A rerun after any failure joins what already committed, so rerunning is always safe.

1. **Map the accounts that already exist.** Write `accounts.json` as `{"<login>": <account id>}` for archive users and
   orgs that already have accounts here. Leave it `{}` if none do.

2. **Claims.** Claim a login for each archive user and org with no account here:

   ```
   graftyard import ghes archive.tar.gz --source octo/tool --accounts accounts.json
   graftyard import send import/claims.json --key customer.key
   ```

   Each request's answer in `import/claims.sent.json` holds the new account id (`{"ok": {"out": {"Account":
   <id>}}}`). Write them as `claimed.json`, `{"<login in lower case>": <id>}`. If every account already exists, this
   stage is skipped.

3. **Accounts and the repository.** Create the accounts, their emails and keys, org memberships, and last the
   repository:

   ```
   graftyard import ghes archive.tar.gz --source octo/tool --accounts accounts.json --claimed claimed.json
   graftyard import send import/accounts.json --key customer.key
   ```

   The last request, `CreateRepoWith`, answers the new repository's id (`{"ok": {"out": {"Repo": {"repo": <id>,
   ...}}}}`, the last answer in `import/accounts.sent.json`). The repository is usable only once the audit finisher
   has written its owner row and first settings, about a minute later, and the finisher runs only once formats 16.3,
   17.3 and 18.4 are enabled. Until then step 4's uploads answer 503 "has no RepoOwner row". Without those formats,
   or on an evaluation install, create the empty repository first instead:

   ```
   graftyard import send import/accounts.json --key customer.key --to <position of CreateRepoWith>
   gh api -X POST orgs/<owner>/repos -f name=<repo> -F private=true      # as an admin of the owner org
   graftyard import send import/accounts.json --key customer.key
   ```

   The first send stops before the create, which makes the archive's org admins admins here. The create through the
   API writes the owner row in the same request. The second send joins what committed and the create answers
   `Taken`; use the id the API returned. A user-owned repository is created the same way by that user, with `gh api
   -X POST user/repos`.

4. **The owner's teams and the repository's records.**

   ```
   graftyard import ghes archive.tar.gz --source octo/tool --accounts accounts.json --claimed claimed.json \
     --repo <repository id> --host <install host>
   graftyard import send import/owner.json --key customer.key
   graftyard import send import/requests.json --key customer.key
   ```

   `owner.json` holds the owner org's teams, their grants, the collaborators, and the rows that map archive ids to new
   ones. `requests.json` holds the repository's import steps. `--host` rewrites attachment links in bodies to
   `https://<host>/<owner>/<repo>/files/<sha256>/<name>`; without it, bodies keep the GHES links.

5. **Tell your users.** The same run writes `import/reissue.json`: each imported user's login, account id, whether the
   import created the account, and the emails the archive holds. Send each user a notice from your own mail: sign in
   with the same login, create new tokens, re-add Actions and webhook secrets, and register runners again. Graftyard
   sends no notice itself.

6. **Sign-in.** Imported users have no password. Instance SAML, OIDC, or LDAP sign the person into the account whose
   login GHES's username rules make from the identity provider's name, the same rule that made the archive's logins,
   so each person lands on their imported account. With built-in sign-in, a site admin sets them up.

## Checking the import

Before you tell anyone to move, compare against GHES:

- `gh issue list --state all` and `gh pr list --state all` show the same numbers, titles, and states.
- `git clone` and `git log` show the same branches, tags, and history.
- Merged pull requests show as merged with the GHES merge commit.
- Labels, milestones, releases, and branch protection match.
- Attachments open from their rewritten links.
- No Actions run started and no webhook delivered for the imported records.

Report any record that does not match as a finding against F253, with the archive's record if you can share it.

## A trial on an evaluation install

The steps above ran end to end on an evaluation install on one machine, against a synthetic archive
(`tests/m8/ghesdocs/run.sh`): the first site admin from the [admin guide](admin-guide.md), "The first site admin",
then steps 1 to 5, then every check above that reads the install. An evaluation install cannot enable formats after
it starts (`release enable-formats` refuses, since no site reports a release), so pass the import's formats to
`graftyard evaluation bundle --formats` with the rest of the release's list, and create the repository first as in
step 3. A trial there shows how your archive maps, at no cost, before you import into a production install. It does
not settle F253: that needs a real `ghe-migrator` export.

## Optional: the REST migrations export

With `GRAFTYARD_MIGRATIONS=1` on the edge, Graftyard serves GHES's REST migration routes, and its export writes a
`ghe-migrator` archive that `graftyard import ghes` re-imports to the same records. `lock_repositories: true` is
refused with 422.
