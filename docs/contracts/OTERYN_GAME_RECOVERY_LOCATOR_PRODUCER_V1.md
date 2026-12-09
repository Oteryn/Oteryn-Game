# Oteryn Game recovery locator producer v1

- **Status:** `ACCEPTED — Game owner 2026-12-09 (owner acting as architect); testing and pre-production only`
- **Scope:** Game producer contract for N4P-4 G1; testing and pre-production only.
- **Platform authority:** [Native Gateway login contract §19.6 and §19.14 at commit `13bc306f2144b96617e4bdce54b839d453b14f79`](https://github.com/Oteryn/Oteryn-Platform/blob/13bc306f2144b96617e4bdce54b839d453b14f79/docs/contracts/OTERYN_V2_NATIVE_GATEWAY_LOGIN_CONTRACT.md#196-recovery-locator-game-g1-owner-decision-u22-built-now).
- **Acceptance record:**
  `docs/architecture/reviews/OTERYN_N4P4_STEP1_ACCEPTANCE_2026-12-06.md`.

This is the deliverable `OTERYN_GAME_RECOVERY_LOCATOR_PRODUCER_V1.md` named in
the implementation packet.

This contract restates the ready-to-dispatch G1 packet from the Game producer
side. The owner decision of 2026-12-09 (§9) authorizes the G1 implementation,
including its outbox migration, for testing and pre-production only. It grants
no deployment, production, key, certificate, route or channel-transition
authority. A locator is routing
evidence only. It never authorizes admission, resume, handoff, a placement
change or channel selection.

## 1. Placement events and atomic producer

The Game node that commits a Character placement change produces the locator
in the same durability transaction as that change. Version 1 placement events
are:

1. fresh-admission COMMIT;
2. `ClientResume` COMMIT within same-session grace;
3. post-grace existing-actor `ClientResume` COMMIT;
4. the actor becoming `ABSENT`.

A future accepted channel-transition or handoff COMMIT is also a placement
change, but neither transition is authorized by this contract.

The transaction holds the Character guard and validates all of the committing
node's existing fences: `RuntimeScopeAuthority` generation,
`connection_generation`, `ControlLossEpoch`, and the Character
session-generation fence. It advances `locator_revision` by one in that same
transaction and keeps one durable latest-wins outbox row per Character. A
failed or rolled-back placement leaves no locator row; a committed placement
leaves its corresponding row. The reporter reads committed rows only and can
neither raise a generation nor change placement.

## 2. Transport, publisher and identity

- **Operation and fixed path:** `ReportRecoveryLocatorV1` is published to
  `POST /internal/v1/game-auth/native-recovery-locators`.
- **Publisher:** the reporter of the node host whose placement transaction
  committed the row. It sends durable undelivered rows asynchronously.
- **Authentication, not payload signing:** HTTP/1.1 over TLS 1.3 with a client
  certificate. Each node host has a locator-purpose certificate and private
  key. There is no locator payload-signature member.
- **Purpose separation:** the locator certificate/key is not a runtime-status,
  native-evidence, Character-projection or ownership-authority credential.
  Platform configures the `(world_id, channel_id)` scopes each locator identity
  may serve and refuses cross-purpose or out-of-scope use. The producer's
  purpose-bound descriptor refuses a certificate or a private key that another
  purpose uses (Platform login contract §19.14 item 4).
- **Transport timing:** connect timeout 1 second, handshake timeout 2 seconds,
  exchange timeout 3 seconds, following the runtime-status producer transport.
- **Capacity:** one request in flight per node, with bounded backoff. Locator
  delivery has its own capacity and never consumes or blocks an admission slot.

## 3. Exact request

The request is one JSON object, at most **1024 bytes**, with exactly these
members. Unknown, duplicate or `null` members are forbidden.

```json
{
  "contract_version": 1,
  "operation": "ReportRecoveryLocatorV1",
  "source_authority": "<the node's [readiness].source_authority>",
  "assignment_epoch": 1,
  "scope_ownership_generation": 1,
  "world_id": "<canonical lowercase non-nil UUIDv7>",
  "channel_id": "<canonical lowercase non-nil UUIDv7>",
  "account_id": "<canonical lowercase non-nil Platform AccountId UUIDv7>",
  "character_id": "<canonical lowercase non-nil UUIDv7>",
  "present": true,
  "locator_revision": 1,
  "committed_at": "<RFC 3339 UTC, whole seconds>"
}
```

| Member | JSON type | Source and bounds |
|---|---|---|
| `contract_version` | number | Integer exactly `1`. |
| `operation` | string | Exactly `ReportRecoveryLocatorV1`. |
| `source_authority` | string | Exact `[readiness].source_authority` of the producing node. No additional grammar or length is defined here. |
| `assignment_epoch` | number | Positive integer assignment epoch held by the committing transaction. Bounded to `1..=9007199254740991` (2^53−1); a value outside it is refused. |
| `scope_ownership_generation` | number | Positive integer ownership generation held by the committing transaction. Bounded to `1..=9007199254740991` (2^53−1); a value outside it is refused. |
| `world_id` | string | Canonical lowercase, hyphenated, non-nil UUIDv7 for the committing scope. |
| `channel_id` | string | Canonical lowercase, hyphenated, non-nil UUIDv7 for the committing scope. It remains distinct from `world_id`. |
| `account_id` | string | Canonical lowercase, hyphenated, non-nil Platform-issued `AccountId` UUIDv7. Game never mints it. |
| `character_id` | string | Canonical lowercase, hyphenated, non-nil UUIDv7 of the admitted actor. |
| `present` | boolean | `false` only when the actor becomes `ABSENT`; otherwise `true`. |
| `locator_revision` | number | Positive per-Character integer counter advanced once with each committed placement change. Bounded to `1..=9007199254740991` (2^53−1); a value outside it is refused. |
| `committed_at` | string | Transaction commit time in RFC 3339 UTC at whole-second precision; never future-dated. Platform refuses a value later than its time plus clock uncertainty. |

`world_id` and `channel_id` are the scope that committed the change. When
`present` is `false`, they are the scope the actor left. The first
multichannel World uses the distinct Registry channel keys `antica`,
`obscura` and `pythera`; keys and display labels are not locator members and
must not be added to this wire.

`assignment_epoch` and `scope_ownership_generation` are private evidence.
They are stored for delivery but never logged, put in a grant or returned in a
public response.

## 4. Exact response and delivery state

A success response is HTTP `200`, at most **256 bytes**, with exactly:

```json
{"contract_version":1,"result":"accepted"}
```

`result` is exactly one of `accepted`, `superseded` or `duplicate`. Each of
those results marks the row's revision delivered. Platform responses are:

| HTTP | Meaning | Game action |
|---|---|---|
| `200` | Exact success body with a recognized result. | Mark that revision delivered. |
| `400` | Malformed request. | Do not mark delivered. |
| `401` | Wrong identity, purpose or scope. | Do not mark delivered. |
| `409` | Assignment mismatch or conflict. | Leave the row for the current owner's next change. |
| `429` | Rate limited. | Keep the row and retry with bounded backoff. |
| `503` with empty body | Platform cannot verify ownership. | Keep the row and retry with bounded backoff. |

The fixed refusal-body member set referenced by Platform §19.6.2 is not
included in the supplied §19.14 producer packet and is therefore recorded as
an open gap rather than invented here. Any response other than the exact
success shape is not delivery acknowledgement, and the producer does not parse
the body of such a response (owner decision 2026-12-09).

## 5. Ordering, freshness and restore

- Platform stores one entry per Character and orders reports numerically by
  `(assignment_epoch, locator_revision)`.
- A lower report is `superseded`; an equal identical report is `duplicate`;
  equal ordering with different content conflicts until a higher revision;
  and a higher report replaces the entry.
- After a durability restore that could lower revisions, the operator raises
  `assignment_epoch` under the runtime-status restore procedure. A higher
  epoch invalidates lower-epoch locator entries.
- A locator has **no freshness expiry**. It remains evidence until a newer
  report supersedes it. Platform still checks current readiness of the target
  when issuing recovery.
- `committed_at` is an anti-future-date check, not a locator TTL.

## 6. Fail-closed behavior

1. A write that fails the Character guard or any named generation/fence leaves
   no row.
2. A deposed owner cannot steer recovery: Platform accepts only the locator
   identity and assignment values of the latest assigned node.
   Platform also requires its §5 character read model to be enabled, valid and
   live, and the report's `account_id` to equal the owner that read model lists
   for `character_id` in `world_id`; while ownership cannot be verified every
   report is refused with `503` and not stored (§19.6.3 item 5).
   At routing, an entry whose `account_id` is not the handle's account is
   ignored: it neither routes nor denies, and the handle's bound channel is the
   target (§19.4 step 5).
3. An undelivered update caused by ordinary delivery lag never gates admission,
   resume, logout or shutdown. If
   Platform already accepted a locator entry, it continues using that accepted
   entry as the routing target until a later update is delivered and accepted.
   The handle's bound-channel fallback may apply when no accepted usable entry
   exists, including an entry ignored because its `account_id` differs from the
   handle account. Fallback never bypasses recovery issuance, current readiness,
   or Game's ownership, session, placement and runtime checks. Stale routing is
   rejected by Game and grants no control. Whether fallback is permitted while
   ownership is unverifiable is an open sign-off question in §8 rather than an
   unconditional reuse rule.
4. `present = false` can only deny recovery. A conflicted entry, an entry for
   another World, or a target that fails current readiness cannot yield a
   usable recovery route.
5. Platform never substitutes another channel. The recovery grant carries no
   `channel_id`, and Game resolves current placement again before COMMIT.
6. Logs contain only the operation, scope identifiers, result class and
   timings. They omit `account_id`, `character_id`, assignment epoch and
   ownership generation under the governing privacy rules.

## 7. Rollout boundary

The reporter is off when `[platform.recovery_locator]` is absent. The outbox
migration is additive and reversible, and its rollback refuses to drop the
table while it holds undelivered rows (§19.14 item 2); this contract records
that guard, and the owner decision in §9 authorizes the implementation for
testing and pre-production. Removing
that section stops reports without deleting durable outbox rows. No Game
channel transition may be enabled together with protocol 3 recovery until G1
runs in that environment and the joint locator tests pass. This contract
authorizes neither production nor a channel transition.

## 8. Open gaps

1. Platform §19.6.2 and §19.14 do not give a grammar or member-length bound
   for `source_authority`; this contract therefore preserves the configured
   value without inventing one.
2. **Resolved (owner 2026-12-09):** `assignment_epoch`,
   `scope_ownership_generation` and `locator_revision` are integers in
   `1..=9007199254740991` (2^53−1), the largest range a JSON number carries
   exactly. Storage is PostgreSQL `BIGINT` with a `CHECK` on that range; a
   value outside it is refused.
3. **Resolved for the producer (owner 2026-12-09):** until Platform pins the
   §11.1-style refusal body, every response other than the exact §4 success
   shape is unacknowledged and its body is not parsed. This document still
   does not invent that body.
4. The concrete locator certificate subjects, scope lists and PKI issuance
   remain operator/deployment inputs and are not repository data in this step.
5. Resource-limit registry rows, the cross-repository contract lock,
   persistence schema, reporter implementation and qualification tests belong
   to the G1 implementation task authorized in §9.
6. **Open sign-off question:** reconcile the apparent tension between Gateway
   contract §19.4 step 4, §19.6.3 item 5 and §19.6.4: does an unverifiable
   ownership state forbid bound-channel fallback, or may fallback proceed only
   as routing input to the otherwise unchanged issuance, readiness and Game
   checks? The same sign-off covers ordinary delivery lag: §19.4 step 5 reads
   as keeping a previously accepted entry as the target (item 3 above), while
   §19.6.4 says an undelivered row leaves Platform on the fallback hint. This
   contract does not assert Platform behavior: the owner left this question
   to Platform (2026-12-09), and it does not block the Game producer.

## 9. Acceptance

The Game owner accepted this contract on 2026-12-09, acting also as Game
architect, for testing and pre-production only. The owner's words:
„Masz zgody na to co wyżej pytałeś” (“You have the consents you asked for above”),
answering the questions on the sign-off, the numeric bounds (open gap 2), the
refusal body (open gap 3) and this file's name. The acceptance record is
`docs/architecture/reviews/OTERYN_N4P4_STEP1_ACCEPTANCE_2026-12-06.md`.
