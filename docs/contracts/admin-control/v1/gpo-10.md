# GPO-10 private incident evidence timeline

## 8. Accepted Game receipt profile

`incident.evidence.timeline.list` version **1**, ADM `query`, **R1**, accepted for test, pre-prod and staging for case-linked Game receipts. Production enablement requires a separate owner decision. Platform submits signed ADM requests through the outbound agent and uses a new operation ID for every continuation or retry it initiates. [Platform §8](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#8-private-incident-evidence-timeline)

The v1 params and success body are closed. The linked schemas and signed fixtures pin the portable field names and types. The profile returns a terminal `succeeded`, `rejected`, or `expired` envelope. A synchronous page has no progress or dry-run variant. [Params](incident.evidence.timeline.list.params.schema.json) · [Result](incident.evidence.timeline.list.result.schema.json) · [Fixtures](fixtures/gpo-10/)

### Request and authority

- The canonical non-nil UUIDs are `case_id`, `world_id`, `subject_id` and `retention_scope_ref`. Send the same world in ADM `target.world_id` and leave its remaining targets empty. Channel IDs have no role in this profile.
- Send `subject_type: "character"` and `event_families: ["case_linked_game_receipt"]`. Account scope and session/sanction transition families require additional Game producers and policy. Private messages and raw journals stay outside the projection.
- Set `from` and `through` to UTC RFC 3339 whole seconds with a trailing `Z`. A page covers the half-open interval `[from, through)`, with a maximum span of seven days and a strictly past upper bound. Both bounds must lie within the live 30-day retention window and the scope's proven coverage.
- Send `page_size` from 1 through 100 and omit or null `cursor` on the first page. Continuations reuse the case, subject, world, retention scope, window, event family, page size and disclosure mode. Omit `include_restricted` or send `false` for the default masked result.
- The agent policy must allow `game.incident.evidence.read` in the exact world. Game must also hold a current assignment for the actor, case, world, character and retention scope. For `include_restricted: true`, Game checks the assignment's separate `game.incident.evidence.restricted.read` grant. Game checks both grants under a database lock through commit and checks them again when recovering a pending reply.

### Journal, retention and disclosure

Game projects successful, case-linked native ADM enforcement receipts with a canonical case UUID as the signed `reason.ticket_ref` and an exact character/world target. The projection is written in the enforcement ledger transaction. A scope starts coverage when Game enables it. Requests for earlier history return `EVIDENCE_CUT_INCOMPLETE`. Game serializes writes for each case scope, assigning ascending source revisions within its evidence epoch. The Game enforcement ledger owns the source identity and canonical bytes. The projection records the immutable request digest and has unique keys for its event, source operation and source ledger identities.

Results contain approved event summaries, the fixed-cut `watermark`, `cut_state: "complete"`, and `next_cursor`. The watermark gives the Game evidence epoch, scope high-water source revision at the cut, and `covered_through` for the query. Revisions are decimal strings. Occurrence time is the Game database time when the receipt enters the projection. Source revision establishes order. A continuation cursor is opaque to clients. Its Game signature binds its position and fixed cut to the actor, exact page query, evidence epoch, scope policy revision and grant revision. A new page rechecks the retention window. The profile refuses incomplete cuts.

A masked event omits `restricted`. An approved restricted event includes `source_event_ref` and `evidence_ref`. The audit commits with the durable page receipt before the agent discloses the result. It records actor, scope, subject, time bounds, family, count, policy revision, cursor digest and revealed field classes. The audit, retained page metadata and delivery journal carry no restricted values. Pending replies restore those values through the same authorization and retention checks. The receipt expires by the earlier of envelope expiry or window expiry. The durable identity claim remains after expiry.

Game owns scope assignments and retention maintenance. Provision a new `incident_evidence_scopes` row with the actual Game case, world and character, then grant a specific actor in `incident_evidence_assignments`. The `restricted_allowed` column is the separate disclosure grant and defaults to false. Updating or deleting an assignment invalidates the affected actor's previous cursor. Scopes default to disabled. Set `enabled` to true to start collection and access. Re-enabling a scope starts a new evidence epoch and coverage window. Game's database owner runs `incident_evidence_purge_expired()` in bounded maintenance transactions. Each call removes up to 1,000 expired events and 1,000 expired page receipts. The live read path enforces expiry even before cleanup. Legal-hold evidence stays with the source owner and requires a separately approved access route. Before restoring service after a database recovery, disable affected scopes and rotate their evidence epoch and coverage after Game has reconciled the source.

### Replay and refusals

ADM v1 uses the Platform issuer's stable trust domain. Game binds the logical operation ID to the signed actor, permission, page query and intent. An authorized equivalent request with a fresh transport nonce returns the original signed receipt while it is live. A repeated transport nonce gives `ADM_REPLAY`. A different intent on a reserved identity gives `ADM_IDEMPOTENCY_CONFLICT`.

| Code | Condition | Retryable |
| --- | --- | --- |
| `CASE_SCOPE_REQUIRED` | No current Game assignment for the exact case and character scope, or retained assignment revision changed | No |
| `EVENT_FAMILY_DENIED` | A requested family is outside this receipt profile or the family list duplicates the approved family | No |
| `WINDOW_OUTSIDE_RETENTION` | Invalid time order/span, future upper bound, or old material | No |
| `CURSOR_STALE` | Invalid cursor signature or changed actor, scope, query, epoch, policy revision or grant revision | No |
| `EVIDENCE_CUT_INCOMPLETE` | Requested history predates proven coverage, or the retained source is incomplete | No |
| `ADM_FORBIDDEN` | Missing operation, world or requested disclosure grant | No |
| `ADM_INVALID_PARAMS` | Invalid shape, value, query identity, target or page size | No |
| `ADM_PRECONDITION_FAILED` | Dry-run or approval controls supplied to the R1 profile | No |
| `ADM_EXPIRED` | Signed envelope or retained reply window expired | No |
| `ADM_IDEMPOTENCY_CONFLICT`, `ADM_REPLAY` | Conflicting use of an operation identity, or used delivery nonce | No |
| `ADM_UNKNOWN_OPERATION`, `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_RISK_CLASS_MISMATCH` | ADM admission refusals | No |
| `ADM_BUSY`, `ADM_TARGET_UNAVAILABLE`, `ADM_INTERNAL` | Contention or unavailable Game dependencies | Yes |

A failed durable read or unconfirmed commit carries no page or fabricated terminal result. The agent reconciles from the durable receipt while the request and read grants remain current.

### Environment enablement

Game-side activation requires provisioned scopes and assignments and an R1
policy rule allowing `game.incident.evidence.read` in the served Worlds.

Omit `incident.evidence.timeline.list` from the agent policy for the pinned Platform receiver.
The operation is absent from the pinned hello catalogue. A policy opt-in
would cause the receiver to reject the entire `/hello` with
`400 ADM_UNKNOWN_OPERATION`. Enable the policy only with a receiver that
supports the operation and its version.
[Pinned phase-2 catalogue](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other advertised operations](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Pinned hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
