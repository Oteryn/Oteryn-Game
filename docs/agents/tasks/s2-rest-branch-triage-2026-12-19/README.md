# S2-REST branch triage (2026-12-19)

`branches.tsv` classifies all 210 `claude/happy-davinci-ijz3wy-*` branches against
`origin/staging` b241d958d0. Verdicts: `ON_STAGING` (every commit's surviving code is on staging,
with one anchor `path:line`), `OBSOLETE`, `DROPPED_BY_OWNER` (owner decisions 2026-12-19),
`PORTED_S2REST` (ported to the s2rest1/s2rest2 train). Branches with at least one commit
without a staging anchor are listed separately as `KEEP`, with each unanchored commit and its
`hit/total` count of surviving lines found on staging.

A commit counts as anchored when at least 80% of its surviving lines are on staging, when all
its test functions are on staging and at least 50% of its lines are, or when its subject is on
staging. Generated paths (content index, pins, task records, `Cargo.lock`, registries) are
excluded.
