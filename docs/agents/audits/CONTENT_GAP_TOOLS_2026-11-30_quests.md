# Quest content-gap audit

This first pass records the reward-claim checker results at `c942431e12ecf46eda1b2dbd79df1d809b09b321`. Quest-level classification and gameplay traces are in progress.

| Domain item | In-scope total | Implemented | REAL gaps | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| Quests | Pending | Pending | Pending | Pending | Pending | Pending |

The reward checker identifies the Wrath of the Emperor chest `oteryn:reward-claim.quest.u8_6.wrath_of_the_emperor.chest_items` as awaiting exact World binding and native Item admission qualification. The Dawnport key and torn log book have explicit owner exclusions. Chest qualification covers the reward Use path. A quest also needs its gameplay callbacks.

## Tools run

Commands are relative to the repository root.

- `git rev-parse HEAD` → `c942431e12ecf46eda1b2dbd79df1d809b09b321`.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/check_quest_claim_qualification.py --check` → `validated 1 supported_unqualified claim keys`.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/quest_callback_coverage.py --canary qlane-meta/questpc7/sources/canary --crystal qlane-meta/questpc7/sources/crystal --check` → `quest callback coverage is stale`.
- `jq -c '.counts' /tmp/oteryn-quest-audit/coverage.json` → `{"dispatch_pg_qualified":333,"not_playable":2,"supported_unqualified":1}`. The scratch file was written by the coverage tool with its output path redirected to `/tmp`.
