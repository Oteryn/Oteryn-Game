# GPO-3 · Character-scoped session disconnect

## §1 Acceptance and authority

**ACCEPTED for test, pre-production and staging.** Production requires a separate owner decision. Operation `character.session.disconnect` v1 is an ADM-01 R3 command with scoped permission `game.player.session.disconnect`. Game owns the effect and the receipt. Platform supplies signed intent through the polling agent. It has no Game write role.

The owner approved the Enforcement session-rule amendment on **2026-12-07 (“tak”)**. The character-scoped ADM-01 operation can end a single named session through the current Game owner of its World and Channel. An independently verified offline session receives an idempotent no-op receipt. Account-wide security causes, including ban-driven session ending, still use the account security revocation stream. The Game enforcement transport records the amendment. [Game enforcement transport](../../OTERYN_GAME_ENFORCEMENT_TRANSPORT_V1.md#character-scoped-session-ending) · [Platform proposed operations §5](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#5-character-scoped-session-disconnect)

## §2 Request and preview

Use the closed ADM-01 request envelope with `kind: "command"`, `operation_version: 1`, `risk_class: "R3"` and empty `approvals`. Supply canonical lowercase UUIDv7 references in `target.account_ref`, `target.character_id` and `target.world_id`. An optional `target.node_id` constrains routing to that node. `reason.code`, `reason.text` and `reason.ticket_ref` are required and nonblank. The signed step-up must precede or equal issuance and be under five minutes old at Game issuance. The ADM-01 request window is at most five minutes.

| Closed param | Type | Meaning |
| --- | --- | --- |
| `channel_id` | canonical lowercase UUIDv7 | Channel within the named World |
| `active_session_id` | opaque canonical lowercase UUIDv7 | Exact Game session reference, retained after offline transition |
| `session_generation` | positive canonical decimal u64 string | The session's connection generation |
| `expected_session_revision` | positive canonical decimal u64 string | The session's Game character-lease generation |
| `preview_digest` | optional unpadded base64url SHA-256 string | Omit or set null on preview. Required on execution |

First send `dry_run: true` under a distinct logical operation ID. Game returns `succeeded` with `result: null` and `dry_run_preview`. A live preview has one `session_disconnect` effect with the opaque session ID and the current lease revision as `before_revision`. Its `after_revision` is null because the effect ends that generation. An offline preview has an empty effects array. Both carry a Game-issued digest. The preview changes only short-lived Game admin metadata.

Present that digest with the same scope, case and actor in the execution request. The token is single-use and expires five minutes after the preview decision. Game binds it to the current session, connection and lease generations, World, Channel, owner registration and custody generation, proof revision and state. A reconnect that advances the generation before issuance makes the preview stale. Once issuance wins the fence, current and candidate reconnects cannot take over that generation.

## §3 Result schema v1 and delivery

The terminal result is a closed tagged union. Both variants carry the closed `session` object with `world_id`, `channel_id`, `character_id`, `active_session_id` and `session_generation`. IDs and proof status are verified by Game. The result and audit exclude reconnect proof material.

| Outcome | v1 result members in addition to `session` | Commit boundary |
| --- | --- | --- |
| Live termination | `end_state: "ended"`, `ended_at` (RFC3339 UTC), `end_event_ref` (Game audit UUIDv7) | The exact session is terminal, its guard claims are released, and the current and candidate proofs are unusable. The native terminal transaction appends the Game audit and terminal receipt. |
| Independently offline | `end_state: "already_offline"` | Game verified the same terminal session and generation with no remaining reconnect authority or replacement controller. This transaction commits a no-op receipt and audit. |

The live issuance transaction atomically reserves the operation and its pending receipt and fences the targeted generation. The Game node reports `character_disconnect_pending` to the agent until native terminal evidence commits. Platform's operation remains pending during this interval. The agent reads the terminal receipt from Game's journal and publishes it without a Platform resend. Network or database errors after issuance leave reconciliation open. A durable read failure also leaves reconciliation open. A known pre-issuance refusal may be delivered immediately. This version has no separate progress result body.

An exact execution replay resolves to the same pending decision or retained terminal receipt and original request ID. Reusing the logical operation ID for another actor, operation, version, target, case or typed intent conflicts. The ADM nonce replay check remains independent. Current agent Game trust uses one Platform issuer with a rotatable signer roster, so rotating a signer does not change the logical deduplication namespace. Platform never resends an issued logical operation ID. It advances on retained evidence.

## §4 Refusals and activation

| Code | Retryable | Meaning |
| --- | --- | --- |
| `SESSION_NOT_ACTIVE` | No | The exact scoped session cannot be established or the offline no-op cannot be independently confirmed |
| `SESSION_GENERATION_MISMATCH` | No | The observed generation or lease revision differs from the supplied selector |
| `SESSION_OWNER_SUPERSEDED` | No | The receiving owner lacks current custody of the named World and Channel/session lease |
| `SESSION_TERMINATION_UNCONFIRMED` | Yes, reconcile | Another terminal process has already fenced the exact session and terminal evidence is pending |
| `ADM_PREVIEW_STALE` | No | The digest is missing, consumed, expired or differs from the current intent and authority snapshot |
| `ADM_IDEMPOTENCY_CONFLICT` | No | The operation or request identity is retained under another intent |
| `ADM_EXPIRED` | No | The request window closed before Game issuance |
| `ADM_INVALID_PARAMS` | No | The closed request shape, identifiers or field types are invalid |
| `ADM_FORBIDDEN` | No | The actor or current Game scope grant does not authorize the command |
| `ADM_CONTROL_MISSING` | No | Reason, case reference or timely step-up is missing |
| `ADM_TARGET_NOT_FOUND` | No | The supplied World or node differs from the route |
| `ADM_BUSY`, `ADM_TARGET_UNAVAILABLE`, `ADM_INTERNAL` | Yes, reconcile before another decision | A transient pre-issuance lock, route or Game failure |
| `ADM_UNKNOWN_OPERATION`, `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_REPLAY`, `ADM_RISK_CLASS_MISMATCH`, `ADM_PRECONDITION_FAILED`, `ADM_LIMIT_EXCEEDED` | No | Shared ADM operation, authentication, replay, policy or framing checks |

Omit `character.session.disconnect` from the agent policy for the pinned Platform receiver.
Keep its v1 advertisement disabled until the Platform catalogue supports
that operation and version. With a matching World policy and node route, the
agent sends this advertisement and the pin rejects the entire `/hello` with
`400 ADM_UNKNOWN_OPERATION`. The agent exits startup before polling.
[Platform catalogue phase-2 names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other hello names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
· [HTTP error](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L142-L144)

The operation is off by default. Once the Platform catalogue supports its v1
advertisement, environment operators opt in through an ADM agent policy
entry for the named World and a Game control grant in
`game_admin_disconnect_grants` for the actor, World and Channel.
The agent needs the existing authenticated ADM node socket route. Game locks
the current grant and revalidates node registration, scoped custody, target,
lease, step-up and request window at issuance. A separately owned House or
Activity scope requires its own accepted owner route.

## §5 Fixtures

The signed Platform request and Game result examples use the public keys in `fixture-keys.json`. Each request is an independent signed envelope. The fixtures include live and offline previews, matching execute requests, terminal results, the node-pending reply and the shared/native refusal set. Copy the files from the Game commit identified in the hand-off. [GPO-3 JSON fixtures](fixtures/gpo-3/) · [params schema](character.session.disconnect.params.schema.json) · [result schema v1](character.session.disconnect.result.schema.json)
