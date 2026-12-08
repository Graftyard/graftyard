#!/usr/bin/env python3
"""M7-WP1, a customer install's mode rules dropped (`cli/src/genesis.rs`, `genesis` and `seal`; `cli/src/config.rs`,
`InstallMode::check` and `check_side_account`; `workers/site/installguard.mjs`; F247's `Config::with_view` in
`workers/edge/src/lib.rs`): a self-hosted genesis that names a
vendor key, a vault account that is the install's own, a vault command that deploys to any account, a seal over an
executor file that names another site script or a script without what a sealed install can never gain (F337), a `sealed = true` outside `[mode]` that refuses a deploy, and a sealed
install's edge that never sends a format its `Release` view enabled, or drops `FORMATS_ENABLED`'s. `sites
add`'s find-only bucket path on a mode install has no mutant: no native test reaches the Cloudflare API it calls.
Uses plant121's `run`. Run from the repository root:

    python3 tests/m0carried/plant368.py          # every mutant
"""
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from plant121 import run  # noqa: E402

GENESIS = 'cli/src/genesis.rs'
CONFIG = 'cli/src/config.rs'
GUARD = 'workers/site/installguard.mjs'
CLI = ['cargo', 'test', '-q', '-p', 'graftyard']
NODE = ['node', '--test', 'workers/site/tests/installguard.test.mjs']
EDGE = 'workers/edge/src/lib.rs'
EDGE_T = ['cargo', 'test', '-q', '-p', 'graftyard-edge', '--lib', '--', 'f247_']
MUTANTS = [
    ("a self-hosted genesis names the vendor key it was given", GENESIS,
     '        (Some(Mode::SelfHosted), Some(_)) => {\n', '        (Some(Mode::SelfHosted), Some(_)) if false => {\n', CLI),
    ("the vault account may be the install's own", CONFIG,
     '        if v.is_empty() || v == install_account {\n', '        if v.is_empty() {\n', CLI),
    ("a vault or runner command deploys to any account", CONFIG,
     '        Some(r) if r == given => Ok(()),\n', '        Some(_) => Ok(()),\n', CLI),
    ("seal takes an executor file that names another site script", GENESIS,
     '            (Some(got), Some(n)) if got != n => {\n', '            (Some(got), Some(n)) if got != n && false => {\n', CLI),
    # F337 (`decisions/DECISIONS.md`, "`seal-actions-bindings`"): a seal over a script that lacks what it can never gain.
    ("seal skips the spare's settings", GENESIS,
     '        read.extend(t.sites.iter().map(|s| (Role::Site, s.script.clone())));\n',
     '        read.extend(t.sites.iter().filter(|s| !s.spare).map(|s| (Role::Site, s.script.clone())));\n', CLI),
    ("seal accepts a script without the Actions bindings", GENESIS,
     '                    Rule::Actions if actions && !bound(var) =>', '                    Rule::Actions if false =>', CLI),
    ("seal accepts a host variable that names another host", GENESIS,
     '                            Some(v) if v == host => {}\n', '                            Some(_) => {}\n', CLI),
    ("seal accepts a script whose host variable is unset", GENESIS,
     '                            None => wrong.push(format!("{script} has no {var} (the install\'s host {host}{theirs})")),\n',
     '                            None => {}\n', CLI),
    ("seal accepts a script without a binding it needs", GENESIS,
     '                    Rule::Bound if !bound(var) =>', '                    Rule::Bound if false =>', CLI),
    ("seal accepts graft-ops with a test-only override", GENESIS,
     '                    Rule::Unset if bound(var) =>', '                    Rule::Unset if false =>', CLI),
    ("seal accepts graft-ops without a read token", GENESIS,
     '            if role == Role::Ops && !OPS_READ_TOKEN.iter().any(|n| bound(n)) {\n',
     '            if false {\n', CLI),
    ("a sealed = true outside [mode] seals the install", GUARD,
     '    else if (table === "mode" && /^sealed', '    else if (/^sealed', NODE),
    # F247 (`decisions/DECISIONS.md`, "`edge-enabled-view`"): a sealed install's edge sends what its view enabled.
    # Applying `with_view` in `fetch` and `email` has no mutant: no native test reaches either handler; edgeboot
    # serves the build.
    ("the edge ignores the formats its Release view enabled", EDGE,
     '        for f in &view.fold.enabled {\n', '        for f in view.fold.enabled.iter().take(0) {\n', EDGE_T),
    ("the view's enabled set replaces FORMATS_ENABLED instead of joining it", EDGE,
     '    fn with_view(&mut self, view: &graftyard_release::view::Replica) {\n',
     '    fn with_view(&mut self, view: &graftyard_release::view::Replica) {\n        self.enabled.clear();\n',
     EDGE_T),
]

if __name__ == '__main__':
    run(MUTANTS)
