# GPO-4 account-wide session revocation

## Accepted Game consumer v1

Accepted for test, pre-production and staging under the 2026-11-28 owner decision. Production requires a separate owner decision.

The operation is the native v1 pull `POST /internal/v1/identity/security-revocations/stream/read` over the private Platform TLS 1.3 / HTTP/1.1 listener. Game presents the dedicated stream client identity and verifies the Platform origin. Platform authenticates the client by the verified certificate's single DNS SAN. Platform owns credential, status, sanction and staff authorization decisions and commits them with publication. Game owns cursor, application, receipts and session release. The stream carries no actor, approval, reason text or credentials. This profile executes already-committed Platform security facts. ADM submission, the ADM request lifetime, ADM tiers and dry-run/preview are inapplicable.

The request has exactly `schema` (literal `oteryn.security_revocation_stream_request.v1`), `after` (null or the Game checkpoint) and `limit` (integer 1–500). A cursor is `v1:<decimal>` with a positive signed 64-bit ordinal and no leading zeroes. Game asks for 200 items per poll. The closed response schema `oteryn.security_revocation_stream_page.v1` has ordered members `schema`, `items` and `next_cursor`. The table lists the item members in wire order.

| Field | Type and meaning |
| --- | --- |
| `revocation_id` | Canonical UUIDv7. Stable logical operation ID scoped to the configured Platform revocation issuer. |
| `account_id` | Canonical UUIDv7. Account scope for this revocation. |
| `native_security_generation` | Positive signed 64-bit integer. Non-decreasing per account across new records. |
| `cause` | Integer 1 credential, 2 account status or recovery, 3 effective account sanction, 4 staff kick. |
| `effective_at_ms` | Positive signed 64-bit Unix milliseconds at Platform publication. |

The v1 page follows the Platform producer's canonical JSON and 256 KiB body limit. Empty pages carry null `next_cursor` and preserve the current checkpoint. Platform assigns positions from a transactional counter, so a page of `k` records read after `v1:A` ends at `v1:(A+k)`, and from null at `v1:k`. Game refuses any other end, keeps its cursor and reports `position_gap`. Game polls again after every committed nonempty page, since the byte budget can shorten a page. A committed empty page is catch-up evidence at the time of the read.

A restored Platform backup can rewind the counter. Before the first page after a start, a wait between polls or a failed poll, Game reads one record from the position before its cursor. The page it then commits is the last thing it read from Platform. The retained journal must return the record at the cursor, and Game must hold its exact receipt. Otherwise Game commits nothing, reports `counter_rewound` and keeps retrying with backoff. The held read lets the reconnect freshness bound expire. Recovery needs a consistent Platform journal; Game never moves its cursor back.

Platform v1 transport refusals have empty response bodies. HTTP 400 means malformed request and 401 means missing or wrong peer identity. Both require correction before the request can succeed. HTTP 429 and 503 allow retry with backoff. Game honors the existing `Retry-After` handling for those statuses. A TLS, I/O, timeout, invalid content type or oversized response is a failed pull. The poller backs off on failures and reads its durable checkpoint again before its next request.

## Durable application and authority

Game checks the authenticated feed and closed page before issuing the effect. In the transaction it takes the existing admission relation fence, locks the cursor row, and compares the saved cursor with the requested cursor. A superseded read changes neither the cursor nor proof of freshness. Under the same fence it resolves the current account/session state, validates the generation order and applies each item in page order. Causes 1, 2 and 4 capture sessions admitted under a lower security generation. Cause 3 captures the account's current session even at the same generation. Game also captures a legacy session whose admission security generation cannot be established. The account-wide effect uses neither `WorldId` nor `ChannelId` as an account or session substitute.

The immutable `game_security_revocations` row is the per-event receipt. The stored typed fields are the exact intent comparison. An identical repeat retains that receipt and skips the effect. Reuse of the same ID with changed intent aborts the entire page. New receipts, account generation floors, terminal security markers and the page acknowledgement commit in the same Game transaction. The next read's `after` acknowledges the durable cursor to Platform. There is no write route or explicit acknowledgement call to Platform.

Captured sessions immediately lose current and candidate reconnect eligibility at the durable controller fence. The live owner observes the terminal marker through staff refresh and releases the exact session through the existing terminal disconnect path. The lost-session owner does the same through grace processing. This preserves session-generation fencing, activity handoff lineage and fresh Platform re-entry under normal admission. Failed polls keep current play. With pulling enabled, fast reconnect requires a committed read within the existing 30,000 ms bound, checked again at the controller decision. A failed or superseded read never renews the bound.

`OTERYN_PLATFORM_SECURITY_REVOCATION_STREAM_ENABLED` is off when unset or `false`. Set it to `true` per approved environment with `OTERYN_PLATFORM_STREAMS_URL`, `OTERYN_PLATFORM_STREAMS_PLATFORM_CA_PEM` and `OTERYN_PLATFORM_SECURITY_REVOCATION_STREAM_CLIENT_IDENTITY_PEM`. The stream identity participates in startup's private identity overlap check. A disabled poller leaves already captured terminal markers in force.

## Game acknowledgement and refusal evidence v1

The Game-owned checkpoint is per Game durability store, shared by its pullers. `game_platform_stream_cursors` at stream 3 retains the latest committed cursor, page sequence, read time, applied/replayed counts and oldest effective time among newly applied records. Historical checkpoints written before migration 3640 have no per-page counters. The Game log event `security_revocation_stream_ack` reports these facts after commit:

| Field | Meaning |
| --- | --- |
| `result` | `committed` for a nonempty page (including a replay-only page), `caught_up` for an empty page. |
| `cursor` | Committed resume cursor or token `none` for a null checkpoint. |
| `page`, `read_at_ms` | Game-store page sequence and Game database Unix milliseconds. |
| `applied`, `replayed` | Newly stored and already receipted records in this page. |
| `lag_ms` | Milliseconds from the oldest newly applied record's Platform effective time to Game's read acknowledgement, clamped to zero for clock skew. Token `none` when the page applied no new record. |

The log carries neither player IDs nor claim payloads. This lag measures observed delivery, including backlog in the page. The producer v1 wire exposes no head watermark, so the consumer cannot compute the number of records still ahead of its checkpoint.

| Native evidence | Meaning | Retry |
| --- | --- | --- |
| `not_issued` | Local request cannot be issued, or the durable owner cannot allocate a write pass. | Read again after the owner recovers. Repair invalid local cursor configuration/state before resuming. |
| `read_failed` | Cursor read failed or Platform transport failed. | Back off. Correct 400/401 causes at the source. |
| `invalid_page` | Closed page or cursor progression was invalid. | Cursor held. Retry a corrected page. |
| `apply_rejected` | Database rejected application or the write transaction expired before commit. | Retry transient store failure. Correct invariant violations before resuming. |
| `idempotency_conflict` | Different immutable intent under an existing revocation ID. | Conflicting intent cannot succeed. Cursor held. |
| `issued_unknown` | Commit could have happened and the response was lost. | Reconcile by reading the durable cursor and receipts before resuming from the checkpoint. |

These refusal outcomes are logged as `result` on `security_revocation_stream_failed`.

Two outcomes need an operator and are logged at error level on `security_revocation_stream_halted`, with the cursor position `after`:

| `result` | Meaning | Action |
| --- | --- | --- |
| `position_gap` | The page ended at `received` instead of `expected`. | Cursor held. Find the missing or repeated Platform records. |
| `counter_rewound` | Platform does not return the committed record at `after`. | Cursor held. Platform was restored from an older backup, or its journal was truncated. Reconcile the Platform journal. |

Cursor supersession is a no-effect concurrency outcome. Reconnect uses its native refusal after a captured revocation or an expired read bound. No result member is added to the Platform v1 body.

## Account session revocation status

`account.session.revocation.status.get` v1 tells the panel whether Game applied one stream record and whether a revoked session of the account is still open. It is a phase 1 query, R1, permission `game.account.session.revocation.read`. It has no effect: the staff kick itself stays a Platform record with cause 4.

`target.world_id` is required; the other target members are null. The closed parameters are `revocation_id` and `account_id`, both canonical lowercase UUIDv7. The account must have a Character in the signed World. An unknown account and a receipt of another account both return `ADM_TARGET_NOT_FOUND`.

| `state` | Meaning |
| --- | --- |
| `not_received` | Game holds no receipt for this ID. `cause`, `native_security_generation` and `effective_at_ms` are null. If `stream_fresh` is false, the feed is off or late. |
| `applied_release_pending` | The receipt is stored. A revoked session of the account is still open and cannot reconnect. |
| `applied_no_revoked_session` | The receipt is stored. No revoked session of the account is open now. The account may have been offline, so this does not prove that the record ended a session. |

- `open_session` names the open revoked session in the signed World with its `session_generation` and `control` (`connected` or `lost`). If that session is in another World, `open_session` is null and `open_session_outside_scope` is true.
- `account_floor_generation` is the lowest security generation a new session of the account needs, or null.
- `stream_fresh` uses the 30-second bound of the reconnect check. `stream_last_read_at_ms` is null if the stream was never read.
- Generations and Unix milliseconds are decimal strings. All members come from one database snapshot, taken at `observed_at_ms`.

The panel polls. It waits at least 2 seconds between polls, stops after 60 seconds and keeps showing the last state. Each poll uses a new request ID. There is no Game event for a completed kick, and Game does not store when it applied a record.

Platform raises the account security generation in the same transaction as the stream record. A record with cause 4 therefore always has a higher generation than the open session, and it always captures that session.

The agent offers the operation in `/hello` only when its policy has a rule for it. The operator adds the rule after Platform has confirmed that it accepts the operation.

Signed vectors for every state are in `fixtures/gpo-4/account-session-revocation-status.v1.json`.

## Platform fixture hand-off

Copy `fixtures/gpo-4/{request,page,empty,consumer-results}.json` from the Game commit carrying this contract. The first three are byte-exact Platform v1 fixtures, including the absence of a terminal newline. The consumer results fixture projects the ordered Game log fields into JSON for comparison. Its schema is Game acknowledgement and refusal evidence v1, independent of the Platform page schema. The fixture commit SHA is the same as the Game hand-off SHA.

Platform sources at `324919d1f98c1c196cbc005a18e6566ffabc6268`

- [Account security revocation stream proposal](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_ACCOUNT_SECURITY_REVOCATION_STREAM_CONTRACT_PROPOSAL.md)
- [Panel proposed Game operations](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md)
- [Panels capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md)
