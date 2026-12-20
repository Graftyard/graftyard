//! The `Members` consumer (F62 group 9, Authz format 0x12.37; `decisions/DECISIONS.md`, "`memberships`"), in band on
//! an org's `Authz` leader alarm, as `Counts` runs on an `Identity` leader (`crate::activity`). The pure half is
//! `graftyard_identity::members`.
//!
//! From the org's committed `MembersCursor`, at most `members::BATCH` entries are read from the leader's log, and each
//! user whose `Member` row changed gets the org's current role for it, `SetMembership` on its own `Authz` chain. Then
//! `MembersCursor` commits on the org's chain. A user chain that does not answer keeps the cursor, and the alarm comes
//! back; a user with no chain (`NotOpened`) is skipped, as its row has nowhere to go.
//!
//! Off by default: it runs only where the site variable `GRAFTYARD_MEMBERS` is `1`, which a site day sets once
//! `FormatsEnable` enabled 0x12.37, or where the `Release` view holds 0x12.37 enabled (`crate::release::switch`).
//! No request path calls the Cloudflare API: every call is a Durable Object binding.

use std::rc::Rc;

use graftyard_identity::{self as id, members};
use graftyard_raft::{Index, Role};
use graftyard_types::ChainId;
use worker::wasm_bindgen_futures::spawn_local;
use worker::*;

use crate::SiteEnv;
use crate::activity::{commit_here, done, record_of, rid, start};
use crate::family::Authz;
use crate::host::Host;

/// After a failed round, the alarm comes back in this long.
const RETRY_MS: i64 = 2_000;

/// `GRAFTYARD_MEMBERS`, or 0x12.37 enabled in the view.
pub fn enabled(env: &Env) -> bool {
    crate::release::switch(env, "GRAFTYARD_MEMBERS", &[id::AUTHZ_FORMAT_V37])
}

pub async fn on_alarm(h: &Rc<Host<Authz>>) {
    if !enabled(&h.env) {
        return;
    }
    let found = {
        let core = h.core.borrow();
        let Some(c) = core.as_ref().filter(|c| c.m.role() == Role::Leader) else { return };
        let ChainId::Authz(org) = c.join.chain else { return };
        let applied = c.m.state().applied;
        if !members::owed(&c.m.group_fold().fold, applied) {
            return;
        }
        (format!("{}/members", c.join.me.do_name), (c.m.term().0, c.m.boot()), org, applied)
    };
    let (key, leadership, org, applied) = found;
    if !start(&key, leadership) {
        return;
    }
    let w = Rc::downgrade(h);
    spawn_local(async move {
        let Some(h) = w.upgrade() else { return };
        let r = round(&h, org, applied).await;
        done(&key);
        match r {
            Ok(Some(more)) => h.arm_in(more),
            Ok(None) => {}
            Err(e) => {
                console_error!("members {}: {e}", org.0.0);
                h.arm_in(RETRY_MS);
            }
        }
    });
}

/// One round; `Some(ms)` when entries past the batch are still owed.
async fn round(h: &Rc<Host<Authz>>, org: graftyard_types::AccountId, applied: Index) -> Result<Option<i64>> {
    let (plan, through) = {
        let core = h.core.borrow();
        let c = core.as_ref().ok_or("not joined")?;
        let fold = &c.m.group_fold().fold;
        let from = id::AuthzRead::member_rows(fold).cursor;
        let through = Index(applied.0.min(from.0 + members::BATCH));
        let sql = h.state.storage().sql();
        let mut es = Vec::new();
        for i in from.0 + 1..=through.0 {
            match c.m.entry_at(Index(i)) {
                Some(e) => es.push(e.clone()),
                None => es.extend(crate::host::stored_entry::<Authz>(&sql, Index(i))),
            }
        }
        // Entries holding only the consumer's own cursor owe nothing, not even a cursor, or each cursor would wake
        // the next round.
        if members::only_cursors(&es) {
            return Ok(None);
        }
        (members::plan(fold, &es), through)
    };
    let site = SiteEnv::read(&h.env)?;
    let b = graftyard_lookup::Bindings { env: &h.env, sites: &site.sites };
    for (user, role) in plan {
        let record = record_of(&h.env, user).await.map_err(Error::RustError)?;
        let request = rid(&format!("{}/m/{}/{}", ChainId::Authz(org), through.0, user.0.0));
        let cmd = serde_json::to_value(members::set_membership(org, role))?;
        let done = graftyard_lookup::commit_as(&b, ChainId::Authz(user), &record, request, cmd)
            .await
            .map_err(Error::RustError)?;
        // A user with no chain of its own has nowhere to hold the row.
        let skipped = done.pointer("/refused/err").and_then(|e| e.as_str()) == Some("NotOpened");
        if done.get("ok").is_none() && !skipped {
            return Err(Error::RustError(format!("members on authz:{}: {done}", user.0.0)));
        }
    }
    let request = rid(&format!("{}/members-cursor/{}", ChainId::Authz(org), through.0));
    commit_here(h, request, members::cursor(through)).await?;
    Ok((through < applied).then_some(members::MEMBERS_AFTER_MS as i64))
}
