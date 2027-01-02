# ADM-G14 Combat query

## `analytics.query` version 1, `kills_by_creature`

This named query is R0 and requires `game.analytics.read`. It returns one
World's retained counts of physical creature deaths at UTC day grain. Its
source is the existing native death collector and its generation-fenced,
occurrence-deduplicated rollup in migration 1355. One physical death
contributes one count regardless of party credit or reward admission.
`target.world_id` is required and must be a Game World UUID. Other target
members must be absent or null.

The closed parameter object requires `query_id` (`"kills_by_creature"`),
`params` (an object with optional or null `creature_type_id`),
`from` and `to` (RFC 3339 UTC midnights), and `grain` (`"day"`). The time
interval includes `from` and excludes `to`, with a maximum length of 400 days.
The optional filter matches one exact creature definition key. Keys are
1–255 ASCII characters from `[A-Za-z0-9:._/-]`.

The closed success body has `query_id`, `filters` (the applied, typed
parameter object), `metric_revision` (`"adm-g14-retained-physical-creature-deaths-v1"`),
`watermark` (null), `completeness` (`"PARTIAL"`), `context` (the existing
World analytics context), and `rows`. Each closed row contains `bucket_start`
(RFC 3339 UTC midnight), `creature_type_id`, `boss` (boolean), and `kills`
(an unsigned decimal string). Rows sort by day, creature key and boss flag.
There are at most 2,000 rows. The result contains no occurrence, session,
Channel, character or account identifiers.

The view only reads retained days at or after source coverage begins.
Erased days and days past the producer's 400-day retention cutoff are
excluded. Empty rows represent no retained matching observations. Capture
gaps, historical content metadata, and complete-minute coverage are
unproven in this read model, so the result uses `PARTIAL` and a null
watermark even when some rows are present. The context describes the
operator-configured World metadata at read time.

| Refusal | Retryable | Condition |
|---|---|---|
| `ADM_UNKNOWN_OPERATION` | No | Wrong operation version or the named query is disabled. |
| `ADM_INVALID_PARAMS` | No | Invalid signed target, closed parameters, span or grain. A dry run or a supplied preview digest also refuses with `result: null`. |
| `ADM_FORBIDDEN` | No | Game policy refuses the signed permission or World. |
| `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING`, `ADM_PREVIEW_STALE` | No | Common verifier controls if local policy raises the risk class. This R0 query has no preview or effect. |
| `ADM_TARGET_NOT_FOUND` | No | The World is outside the agent's configured scope. |
| `ADM_TARGET_UNAVAILABLE` | Yes | The Game read DB, view or analytics World context is unavailable. |
| `ADM_LIMIT_EXCEEDED` | No | The exact filtered result has more than 2,000 rows. |
| `ADM_IDEMPOTENCY_CONFLICT` | No | The retained operation ID is reused with a different binding. |
| `ADM_EXPIRED`, `ADM_REPLAY` | No | The query delivery lifetime is invalid or its nonce was already claimed. |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | No | The ADM-01 signer or signature fails verification. |
| `ADM_INTERNAL` | Once | An unexpected store or decoding failure. |

This query makes no gameplay mutation. The existing read finalizer commits
the durable signed result, idempotency binding and audit entry together.
The same verified operation and intent with a fresh nonce can recover the
same receipt for conformance. Platform should recover an existing delivery
without issuing the operation ID again. The binding includes the signed
target and actor plus the agent and policy scope. Permission and scope are
checked against one immutable agent configuration for the whole attempt.
The read and the receipt finalizer both honor the signed deadline.

Enable explicitly with `analytics_combat_kills_enabled = true` in the
Game agent's environment-specific TOML, after migration 3659, configuring
`[analytics_worlds."<World UUID>"]` and the `analytics.query` policy rule.
Omission leaves this named query disabled. The ADM-01 hello entry remains
`analytics.query` version 1. Platform needs the new named-query schema and
a consumer before it dispatches this metric.

No GPO-0 changes are required by this slice. It uses the base ADM verifier,
read finalizer and delivery journal. It has no host or node admin command.

## `analytics.query` version 1, `house_occupancy`

This R0 query requires `game.analytics.read` and a signed World UUID.
Node, Character and Account targets must be absent or null. The closed
request carries `query_id: "house_occupancy"`, `params: {}`, `grain: "day"`
and a half-open `from`/`to` interval between UTC midnights of at most 400
days. The interval must contain the read transaction time. Historical-only
requests, dry runs and supplied preview digests return `ADM_INVALID_PARAMS`
with a null result.

Success includes `query_id`, applied `filters`, World `context`,
`metric_revision: "adm-g14-current-nonretired-property-ownership-v1"`,
`watermark` (the snapshot time) and `completeness: "PARTIAL"` because one
snapshot cannot establish historical occupancy. The closed `rows` array
contains one row with the snapshot's UTC day `bucket_start` and decimal
strings `occupied` and `total`. The property spine contributes one count
per active private house, shop or guildhall. Owned states count as
occupied, including grace and release-pending. Retired properties are
excluded. A World with no nonretired property rows returns two zeroes.
The aggregate includes no property or owner identifiers.

Shared ADM refusals and retryability are as described above. The current
snapshot has a fixed row count. The base ADM read finalizer commits the
signed response, replay binding and ledger entry together and uses the same
signed World scope. This query reads Game state without changing it.
Enable using `analytics_house_occupancy_enabled = true` in the agent's
environment-specific TOML with migration 3659 and the World and policy
configuration described above. ADM-G8 is the dependency for future spool
emission and historical telemetry. This snapshot uses the existing
property spine.

## `analytics.query` version 1, population

Three R0 queries of `game.analytics.read` over one signed World share one closed
shape. The names of the metrics are the names Platform uses. The request carries
`params: {}`, `grain: "day"` and a half-open `from`/`to` interval between UTC
midnights of at most 400 days. Other targets, dry runs and preview digests return
`ADM_INVALID_PARAMS`.

| `query_id` | `key` of a row | `value` |
| --- | --- | --- |
| `level_distribution_daily` | `1_7`, `8_19`, `20_49`, `50_99`, `100_199`, `200_499`, `500_999`, `1000_plus`, `unknown` | Characters of the World now |
| `characters_created_daily` | `all` | Characters created on the day |
| `player_deaths_daily` | Creature key of the final blow, `player` or `unknown` | Deaths on the day |

`value` is a decimal string, or null when fewer than five different accounts are
behind the number. A null value is withheld and must not be shown as zero. No row
holds a total, so a withheld number cannot be computed from the others.

The level distribution is a snapshot. Its interval must contain the read time, it
always has the nine rows, `watermark` is the read time and `bucket_start` its UTC
day. Deleted characters are not counted, and `unknown` is a character without a
progression record. Game keeps no levels of earlier days.

The two daily counts read retained receipts. A day is released 24 hours after it
ended, so the last released day is the one before yesterday. A day without a row has
no retained event. `watermark` is null. `completeness` is `PARTIAL` for all three.
More than 2,000 rows return `ADM_LIMIT_EXCEEDED`; ask for a shorter interval.

The reads use the read role only, on views of migration 5249 that hold no account
or character identifier. Enable them with `analytics_population_enabled = true` in
the agent's TOML together with the World and policy configuration described above.
