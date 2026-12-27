# Proposal 18 · Account-wide session revocation from the panel

**Status: ANSWERED BY PLATFORM, IMPLEMENTED IN GAME, NOT ADVERTISED.**
[GPO-4](gpo-4.md) is the contract of the revocation effect and of the status read, and
it wins where this file differs. This file keeps the reasons and the decisions.
Production needs a separate owner decision.

Source references are `path:line` at Game commit `7c62b4896c`. `M/` stands for
`apps/game-server/migrations/`, `D/` for `crates/gameplay/durability/src/durability/`,
`G/` for `crates/gameplay/dispatch/src/gameplay_transport/`.

## Decisions

| Question | Platform answer | In Game |
| --- | --- | --- |
| Is the generation raised in the transaction of a staff kick? | Yes. A record with cause 4 always has a generation above the one of the open session. | No change. Cause 4 always captures the open session. |
| Is polling enough? | Yes: every 2 seconds, stop at 60 seconds, keep showing the last state. | No event. |
| Is an `applied_at` column needed? | No. | No column. |

**Open for the owner:** whether players see "removed by staff". Until then the player
sees a lost connection, as today.

## 1. Proposal in short

- **The command already exists and stays on Platform.** To end all sessions of an
  account, Platform commits a revocation with cause 4 (staff kick) and publishes it on
  `POST /internal/v1/identity/security-revocations/stream/read`. Game proposes no
  second write path: two writers would give two security generations for one account.
- **The answer is a read.** `account.session.revocation.status.get` v1 tells Platform
  whether Game applied the revocation and whether the player is gone.
- To end one named session, use [`character.session.disconnect`](gpo-3.md).

## 2. The effect (accepted, restated)

Platform supplies `revocation_id`, `account_id`, `native_security_generation`, `cause`
and `effective_at_ms`. Permission, reason, case reference, step-up and approval of the
kick are Platform's: ADM risk classes do not apply to the stream.

| Cause | Meaning |
| --- | --- |
| 1 | credential |
| 2 | account status or recovery |
| 3 | effective account sanction |
| 4 | staff kick |

### 2.1 Fencing by session generation

- Each session stores the account security generation it was admitted with
  (`M/2827:14-16`). Each account has a floor that never decreases (`M/2827:10-13`,
  `D/platform_streams/security_revocation.rs:194-200`).
- Applying a revocation marks the account's open session as terminal if its generation
  is lower than `native_security_generation` or unknown (`:208-210`). Cause 3 also
  captures a session whose grant was issued at or before `effective_at_ms`, because a ban
  leaves the generation unchanged (`:211-212`, `:219-227`). An unknown generation counts as revoked (`:296-312`).
- Cause 4 does not capture a session that already has the same generation. Platform
  therefore raises the generation in the same transaction as the stream record.
- The marker is terminal. The database refuses a new transport, a new connection
  generation or a prepared reconnect for a marked session (`M/2827:40-48`) and refuses
  a new session below the floor (`M/2827:52-56`).
- A marker covers activity successors: a player inside a private activity cannot return
  to an unmarked parent (`M/2827:23-30`).
- Receipt, floor, marker and cursor commit in one transaction
  (`D/platform_streams/security_revocation.rs:94-165`).

### 2.2 What an online Character experiences

1. The stream poller applies the page. The Character still plays at that moment.
2. The live connection checks its session about every 250 ms (`G/connection.rs:1787`,
   `G/connection/serve/mod.rs:992-1022`). It sees the marker and starts the staff
   release (`G/staff_world_tools.rs:102-194`). A short database failure delays this
   to the next check. It does not cancel it.
3. The Character leaves the World at once, also in a fight
   (`G/composed_admission/release.rs:143-155`, `:553-628`). There is no logout wait and
   no reconnect grace. State is saved through the normal terminal release.
4. The connection closes. **The client gets no reason**: the protocol has no message
   for it. The player sees a lost connection.
5. An automatic reconnect with the old proof is refused as no longer current
   (`D/fresh_admission/reconnect_proof_store.rs:297-324`, `G/composed_admission/resume.rs`).
6. A new login with a new ticket at the higher generation is allowed. **A kick is not a
   ban.** To keep the player out, Platform also sends the sanction.

A Character that had already lost its connection is removed without waiting for its
grace time (`G/composed_admission/grace_expiry.rs:84`). An account that is offline gets the receipt and the
higher floor; nothing else happens.

No fixed end time is promised. It is the poll delay, plus one check, plus the release.

### 2.3 Replay

- The key is `revocation_id`. The same record again keeps the receipt and has no
  effect, also if the player has logged in again since: the stored receipt decides
  (`D/platform_streams/security_revocation.rs:183-193`).
- A lower generation than the stored floor also aborts the page.
- The same ID with other content aborts the whole page, keeps the cursor and reports
  `idempotency_conflict`. Later records wait until Platform corrects it.
- After an unknown commit Game reads its cursor and receipts before it continues.
- To kick again, Platform publishes a new `revocation_id` with a higher generation.

### 2.4 When the stream is off or late

The stream is off by default (`OTERYN_PLATFORM_SECURITY_REVOCATION_STREAM_ENABLED`).
While off, a new revocation has no effect in Game; existing markers stay. While on, Game
refuses reconnects and session recovery if the last successful read is older than
30 seconds (`D/platform_streams.rs:78`, `G/composed_admission/resume.rs:122-139`). A
fresh login does not check this age: it is admitted, and the revocation ends it once the
page is applied, if its generation is too low. Players already online continue.

## 3. `account.session.revocation.status.get` v1

Kind `query`, **R1**, permission `game.account.session.revocation.read` (new). Closed
parameters, no pagination.

| Param | Type |
| --- | --- |
| `revocation_id` | canonical lowercase UUIDv7 |
| `account_id` | canonical lowercase UUIDv7 |

`target.world_id` is required for routing and scope. As for `sanction.list`, the account
must have a visible Character in the signed scope.

### 3.1 Result

| Field | Type | Game owner |
| --- | --- | --- |
| `state` | see below | derived in one read snapshot |
| `cause`, `native_security_generation`, `effective_at_ms` | as published, null for `not_received` | `game_security_revocations`, `M/2827:2-9` |
| `account_floor_generation` | decimal string or null | `M/2827:10-13` |
| `open_session` | null, or `world_id`, `character_id`, `session_generation`, `control` (`connected`, `lost`) | `game_durability_reconnect_sessions`, `M/2827:14-16`; only a session that is revoked and still open |
| `open_session_outside_scope` | boolean | true if that session is in a World outside the signed scope; then `open_session` is null |
| `stream_last_read_at_ms` | Unix milliseconds or null | stream cursor 3, `D/platform_streams.rs:232` |
| `stream_fresh` | boolean | 30-second bound, `D/platform_streams.rs:79` |
| `observed_at_ms` | Unix milliseconds | database clock |

| `state` | Meaning | Panel |
| --- | --- | --- |
| `not_received` | Game holds no receipt for this ID. | Wait. If `stream_fresh` is false, the feed is off or late. |
| `applied_release_pending` | Receipt stored; a revoked session of the account is still open. | Wait. The session cannot reconnect. |
| `applied_no_revoked_session` | Receipt stored; no revoked session is open now. | Done. |

`applied_no_revoked_session` does not prove that this revocation ended a session: the
account may have been offline. If a second revocation follows, an open session counts
for both, because Game evaluates the account and not the single receipt.
A receipt that exists for another account returns `ADM_TARGET_NOT_FOUND`, without more
detail.

### 3.2 Refusals

All codes exist. `ADM_TARGET_NOT_FOUND` (account not visible in scope, or the ID belongs to
another account), `ADM_FORBIDDEN`, `ADM_INVALID_PARAMS`, `ADM_EXPIRED`, `ADM_REPLAY`,
`ADM_UNKNOWN_OPERATION`; retryable: `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY`, `ADM_INTERNAL`.

### 3.3 Idempotency, audit, limits

- A read has no effect. Each poll uses a new request ID; it never publishes or repeats
  the revocation.
- Audit: actor, case reference if given, `revocation_id`, account reference and returned
  `state`. No Character ID, token or reconnect material.
- One account per request. Poll interval: not below 2 seconds, stop after
  60 seconds and show the last state.
- Indexed point reads on the read-only connection. No gameplay lock is taken.

## 4. Not available

- Which sessions a revocation captured, and when Game applied it. The receipt stores
  neither (`M/2827:2-9`). An `applied_at` value is not planned.
- A push from Game when the player is gone. The panel must poll.
- A typed close reason for the client. It needs a change of the game protocol.
- A selective kick of one World or Channel through the stream. Use
  `character.session.disconnect`.

## 5. Enablement

The stream stays off per environment until the owner approves it. The pinned Platform
receiver refuses the whole `/hello` for an unknown operation, so the read is not
advertised by default. Game merges the schemas and the signed vectors, Platform pins and
deploys them and confirms, and then the operator adds the policy rule.
