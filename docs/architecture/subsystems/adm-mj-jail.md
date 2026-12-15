# adm-mj JAIL runtime plan

Accepted by the lead under owner decision 1 of 2026-12-07. The Game
Enforcement store owns jail truth and is the only login sanction source.
Candidate parent is 17550ec3ae4e7fdb96b250ebac058584a9512ee9. The accepted
Enforcement Command revision 2 uses the existing command stream, outbox and
receipt vocabulary. ADM-01 catalog and socket changes are outside this design.

The World owns a default-off jail destination policy. A Channel may serve JAIL
for its World only when it can qualify the configured cell against the pinned
active map. The cell must allow exit after release and must avoid automated
teleports and scope transfers. Platform supplies character and account identity
and sanction times. Game resolves the World, Channel and destination.

S1 continues to bind operation bytes and stream high-water in the existing
decision transaction. A future replacement preserves an effective previous
window until the switch or its own end. A live effect starts with durable
ACCEPTED_PENDING. A bounded current-owner consumer reconciles that operation
without another Platform submission. It shares the existing admission relation
lock order and checks the current incarnation, account, character, World,
Channel, lease and connection generation. After the actor owner accepts the
physical placement, its last position and the terminal ONLINE_APPLIED receipt
commit in one transaction with the existing outbox. A lost response replays
the terminal bytes. A configured offline restriction may return ON_NEXT_ADMISSION.

S2 installs a confinement guard on the exact actor while relocating it under
the Channel owner. The carrier position commit checks the guard for normal,
forced and scripted movement. Respawn selects the jail placement while active.
Fresh and replacement sessions apply the restriction before the join snapshot
and before accepting movement. House and Activity custody transitions
recheck the durable restriction under the admission lock. The first profile
returns LIFECYCLE_CONFLICT for a character already in a House or Activity
Instance. Revocation and expiry send the character to the configured temple
once the last effective JAIL ends. WorldId and ChannelId retain their separate
authority bindings. Movement at the temple stays fenced until the durable
release settles. Migration 4138 adds the World configuration, retained windows
and release obligations.

Production consumer tests need online apply/replacement/revoke, offline apply
and revoke followed by admission, natural and commanded expiry, scheduled
replacement without a gap, wrong or missing target, a stale generation at
completion, stale decision, exact replay and conflicting bytes, plus attempted
walk, forced relocation, respawn and custody transfer during confinement.

Consumer map for review

- GameNode ingress and worker ownership are in apps/game-server/src/node/serve.rs
  at lines 4005 and 4391. The existing stream transaction is in
  crates/gameplay/durability/src/durability/platform_streams/enforcement.rs at
  line 275. A different Channel owner can consume the same World's work.
- The selected actor's position commit, existing landing proof and live
  visibility refresh are in crates/gameplay/entities/src/carrier/positions.rs
  at line 1216, crates/gameplay/world/src/map/floor/quest_callback.rs at line 24,
  and crates/gameplay/dispatch/src/gameplay_transport/connection/serve/refresh.rs
  at line 622. A blocked landing remains pending. Two concurrent sanctions on
  different characters must exercise the selected landing occupancy policy.
- Fresh placement is in crates/gameplay/dispatch/src/gameplay_transport/
  composed_admission/first_entry.rs at line 333. The join snapshot boundary
  under the active controller is connection/serve/setup.rs at line 31.
  Respawn placement calls the carrier position commit from
  crates/gameplay/entities/src/carrier/runtime_actor_death.rs at line 31.
- Instance and House transfer ownership is separate from the normal Channel
  move. Review crates/gameplay/durability/src/durability/activity_handoff/
  entry.rs at line 545 and the native House transfer receipt path under
  crates/gameplay/durability/src/durability/house_transfer/.
# adm-mj JAIL runtime plan

Accepted by the lead under owner decision 1 of 2026-12-07. The Game
Enforcement store owns jail truth and is the only login sanction source.
Candidate parent is 17550ec3ae4e7fdb96b250ebac058584a9512ee9. The accepted
Enforcement Command revision 2 uses the existing command stream, outbox and
receipt vocabulary. ADM-01 catalog and socket changes are outside this design.

The World owns a default-off jail destination policy. A Channel may serve JAIL
for its World only when it can qualify the configured cell against the pinned
active map. The cell must allow exit after release and must avoid automated
teleports and scope transfers. Platform supplies character and account identity
and sanction times. Game resolves the World, Channel and destination.

S1 continues to bind operation bytes and stream high-water in the existing
decision transaction. A future replacement preserves an effective previous
window until the switch or its own end. A live effect starts with durable
ACCEPTED_PENDING. A bounded current-owner consumer reconciles that operation
without another Platform submission. It shares the existing admission relation
lock order and checks the current incarnation, account, character, World,
Channel, lease and connection generation. After the actor owner accepts the
physical placement, its last position and the terminal ONLINE_APPLIED receipt
commit in one transaction with the existing outbox. A lost response replays
the terminal bytes. A configured offline restriction may return ON_NEXT_ADMISSION.

S2 installs a confinement guard on the exact actor while relocating it under
the Channel owner. The carrier position commit checks the guard for normal,
forced and scripted movement. Respawn selects the jail placement while active.
Fresh and replacement sessions apply the restriction before the join snapshot
and before accepting movement. House and Activity custody transitions
recheck the durable restriction under the admission lock. The first profile
returns LIFECYCLE_CONFLICT for a character already in a House or Activity
Instance. Revocation and expiry send the character to the configured temple
once the last effective JAIL ends. WorldId and ChannelId retain their separate
authority bindings. Movement at the temple stays fenced until the durable
release settles. Migration 3664 adds the World configuration, retained windows
and release obligations.

Production consumer tests need online apply/replacement/revoke, offline apply
and revoke followed by admission, natural and commanded expiry, scheduled
replacement without a gap, wrong or missing target, a stale generation at
completion, stale decision, exact replay and conflicting bytes, plus attempted
walk, forced relocation, respawn and custody transfer during confinement.

Consumer map for review

- GameNode ingress and worker ownership are in apps/game-server/src/node/serve.rs
  at lines 4005 and 4391. The existing stream transaction is in
  crates/gameplay/durability/src/durability/platform_streams/enforcement.rs at
  line 275. A different Channel owner can consume the same World's work.
- The selected actor's position commit, existing landing proof and live
  visibility refresh are in crates/gameplay/entities/src/carrier/positions.rs
  at line 1216, crates/gameplay/world/src/map/floor/quest_callback.rs at line 24,
  and crates/gameplay/dispatch/src/gameplay_transport/connection/serve/refresh.rs
  at line 622. A blocked landing remains pending. Two concurrent sanctions on
  different characters must exercise the selected landing occupancy policy.
- Fresh placement is in crates/gameplay/dispatch/src/gameplay_transport/
  composed_admission/first_entry.rs at line 333. The join snapshot boundary
  under the active controller is connection/serve/setup.rs at line 31.
  Respawn placement calls the carrier position commit from
  crates/gameplay/entities/src/carrier/runtime_actor_death.rs at line 31.
- Instance and House transfer ownership is separate from the normal Channel
  move. Review crates/gameplay/durability/src/durability/activity_handoff/
  entry.rs at line 545 and the native House transfer receipt path under
  crates/gameplay/durability/src/durability/house_transfer/.
