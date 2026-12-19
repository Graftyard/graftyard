# Pricing options

> **DRAFT for Ben's review.** This page offers options, not prices. Graftyard commits to no number here. `FRAME.md`,
> "Out of scope", leaves contract pricing out until Ben decides it, and so does `build/BUILD-PLAN.md`, M8-WP10.

## The cost floor

These are Cloudflare's list costs for one install at three sizes, from `python3 scripts/cost.py` (default `Tri`
placement, Pro zone) and `python3 scripts/cost_agents.py`. Both price every line from `research/prices.json`. Most
per-operation figures are still [guess] until measured (`design/DESIGN.md`, "Cost").

| Developers | Install, per month | Per developer | With SSH on | With agents | Evaluation (`Solo`, no availability target) |
| --- | --- | --- | --- | --- | --- |
| 50 | $487 | $10 | +$33 | +$23 | $258 |
| 300 | $3,793 | $13 | +$114 | +$364 | $1,986 |
| 2,000 | $38,231 | $19 | +$664 | +$3,194 | $19,842 |

At every size about 85% of the bill is container memory and disk for the git cache shards ($416 of $487 at 50
developers, `scripts/cost.py --detail small design`). The model prices them as the code runs them: one container per
network used each day on each of two sites, warm 24 h after its last request, at 0.1 networks a developer a day
[guess] (`decisions/OPEN-QUESTIONS.md`, K14). The floor moves almost in proportion to that guess:

| Networks used a day per developer [guess] | 50 developers | 300 developers | 2,000 developers |
| --- | --- | --- | --- |
| 0.0125 (as the fixed pool priced before K14 at 2,000) | $154 | $907 | $9,350 |
| 0.05 | $321 | $2,128 | $21,727 |
| **0.1 (the table above)** | **$487** | **$3,793** | **$38,231** |
| 0.2 | $903 | $7,124 | $71,239 |

Stopping a shard an hour after its last request (K15, not built) would cut the 2,000-developer default to about
$17,601 at 0.1. A design partner's audit export, or LR-6's run, measures the networks a day.

**The floor leaves out** (`design/DESIGN.md`, "Cost"; `FRAME.md`, "Out of scope"):

- an Enterprise zone contract, which managed and pushes over 200 MB need, and which has no list price;
- Actions runner compute, for hosted runners;
- the Sandbox compute and model tokens of Graftyard-run agents;
- support staff, the vendor's own accounts, and margin.

In BYOC and self-hosted, the customer pays Cloudflare directly. In managed, Graftyard pays Cloudflare, so a managed
price has to cover the floor for the customer's size.

## Options

Each option needs Ben's decision. None is recommended here.

1. **Per developer a month.** The simplest to quote and close to how GitHub Enterprise sells. The cost per developer
   is not flat ($5, $3, $5 at the three sizes), so one rate over-charges or under-covers at some size. Tiers or a
   minimum handle that.
2. **Per install, by size band** (for example up to 50, 300 and 2,000 developers). This follows the cost floor's own
   steps, which come from the shard instance size and count per band (`design/DESIGN.md`, "Cost", the shard table).
3. **BYOC and self-hosted as a license or support fee only.** The customer already pays Cloudflare. The fee covers
   signed releases, security fixes and support (`docs/support-policy.md`).
4. **Add-ons priced on top:** SSH, the agent layer, hosted runners, Graftyard-run agents, and a lifeboat setup. Each
   has its own cost line above, or is outside the floor.
5. **Evaluation (`Solo`) free or at cost,** for a fixed time. It carries no availability target and needs a signed
   flag (`design/DESIGN.md`, "Tradeoffs accepted"). `LeaveEvaluation` moves it to `Tri`.

## Questions for Ben

- Which modes are sold at launch: managed, BYOC, self-hosted, or a subset?
- Which basis: per developer, per install, or a license fee?
- Is the agent layer included or an add-on?
- How are hosted runner minutes and Graftyard-run agent compute billed, and at what markup?
- Billing period, currency, taxes, and the refund terms the [terms of service](terms-of-service.md) need.
