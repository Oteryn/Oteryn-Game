# Gameplay coverage fill package

## Package notes

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`. PostgreSQL regressions run against the retained local cluster. A smaller local test partition is used when a repository shard exceeds the Cloud memory limit.

### S04b Private rooms and tells

- `crates/gameplay/durability/src/durability/private_channel.rs` keeps the room projection accessible after a same-session reconnect. `lost_create_invite_and_tell_acknowledgements_replay_once_after_reconnect` failed with a missing resumed owner projection when the old predicate was restored.
- `crates/gameplay/durability/src/durability/character_chat_recipient.rs` keeps a player with an active replacement transport reachable by tell. The same test returned `NotOnline` for the resumed player when the old recipient predicate was restored.
- `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/dequeue.rs` and `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs` fence tell dequeue to the current transport and the classified queue entry. `superseded_connection_cannot_take_the_reconnected_recipients_tell` failed because the predecessor consumed the tell when these changes were restored to staging.
- The initial package reverted the unproved invitation target predicate change. The [review follow-up](#pr-3937-review-follow-up) covers resumed Invite and Exclude targets and ghost tell delivery.
- The existing guild-chat custody test also failed on the pre-merge production code with `Unavailable(RootNotReady)`. Its fixture now gives the exclusion writer a separate ready database holder while preserving the original concurrency assertions.
- Validation passed in dispatch and durability with all targets checked and 35 distinct tests passed (4 new, 31 existing). The corrected guild-chat case was rerun individually.

### S04c Public chat

- `crates/gameplay/durability/src/durability/chat_public.rs` keeps public room access available to a resumed session with an active transport and a historical loss epoch. `public_chat_replays_committed_help_mute_after_lost_ack_without_extending_it` failed because Help disappeared after replay when the old predicate was restored.
- The initial package reverted the unproved Help target lookup change. The [review follow-up](#pr-3937-review-follow-up) now exercises a resumed target for both moderation actions.
- Validation passed with all touched crates checked for all targets and 7 tests passed (5 new, 2 existing).

### S05 Housing auctions and rent

- `crates/gameplay/dispatch/src/gameplay_transport/house_intent.rs` reports an unfunded personal house bid. The [review follow-up](#pr-3937-review-follow-up) tests the generic rejection and negotiated `InsufficientFunds` detail for a house-only client.
- All production changes from this member are retained.
- Open in the [gameplay defects](#gameplay-defects) are a distinct expired-auction reply (a wire contract change) and the seven-day rent warning schedule (a migration).
- Validation passed with all touched crates checked for all targets and 17 tests passed (7 new, 10 existing).

### S13a Party spell recipients

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs` lowers the exact actors from the qualified party roster, so an eligible member on an adjacent floor receives the spell. `party_presence_includes_other_floor_at_36_and_excludes_37` returned `Rejected` with the staging bindings and asserts the exact installed recipients.
- All production changes from this member are retained. Its the [gameplay defects](#gameplay-defects) entry is fixed.
- Validation passed with all touched crates checked for all targets and 33 tests passed (8 new, 25 existing).

### S14a Team Finder leader

- `crates/gameplay/durability/src/durability/team_finder/listing.rs` requires an active controller when authoring a listing. `expired_reconnect_grace_cannot_publish_a_leader_advertisement` received `Some(true)` with the old gate and asserts that both listing and receipt tables stay empty after refusal.
- All production changes from this member are retained.
- The existing membership fixture failed on the pre-merge code during the initial snapshot and busy-holder probe. It now sequences cold snapshots and sends the busy attempt through the existing retry budget.
- Open in the [gameplay defects](#gameplay-defects) is repopulating the relogged editor from the retained template without advertising it.
- Validation passed with all touched crates checked for all targets and 27 tests passed (6 new, 21 existing).

### S19 Player typing

- `crates/gameplay/dispatch/src/gameplay_transport/player_typing.rs` queues a stop for observers that already received a start when the author reconnects. `resumed_author_cannot_republish_from_the_old_generation_and_observer_gets_stop` failed because no stop reached the observer with the old runtime.
- `crates/client-ui/src/features/0233-player-typing/state.rs` clears the previous typing indicators when initializing a new session view. `resumed_snapshot_clears_lost_stop_and_ignores_a_predecessor_start` found a stale indicator in the resumed view with the old initialization.
- All production changes from this member are retained. Both of its the [gameplay defects](#gameplay-defects) entries are fixed.
- Validation passed with all touched crates checked for all targets and 24 tests passed (5 new, 19 existing).

### Package validation

`cargo fmt --all` and `cargo fmt --all --check` passed. `cargo clippy --locked` with `-D warnings` passed for dispatch, durability, client, and client UI. The six member runs recorded 143 test passes with local PostgreSQL for the database cases.

## Gameplay defects

### S04b

- `crates/gameplay/durability/src/durability/private_channel.rs:166` and `crates/gameplay/durability/src/durability/character_chat_recipient.rs:43`. Expected a resumed owner to retain the room projection and an active resumed player to remain eligible to receive tells. The database showed an active replacement transport at generation 2 with loss epoch 1. The old predicate rejected the room projection and returned zero tell recipients. Fixed in `5ab86fb5f16860f6393fe30cd99b911c1fdfb6a9`.
- `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/dequeue.rs:54` and `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs:668`. Expected the predecessor to receive `None` and leave the new tell queued for the replacement. The predecessor instead took `Some(Private { speaker_name: "World Receiver", text: "only the replacement can read this" })`. Fixed in `57f3a5ef1f10d2c397dfa6403e0df246ec855b02`.
- The [review follow-up](#pr-3937-review-follow-up) fixed cross-node ghost tell visibility and room Invite and Exclude for resumed targets.

### S04c production defects

- `crates/gameplay/durability/src/durability/chat_public.rs:59` required an empty loss epoch for public-chat access. Expected a resumed session with a current transport to remain eligible. Actual result after a real Help mute and reconnect was a successful receipt replay followed by a missing Help room. Reconnect intentionally retains the historical epoch at `crates/gameplay/durability/src/durability/admission_journal.rs:481`. Fix `4f2ca0bc31b8472f3a0599610a6cf1514958ef64`.
- The [review follow-up](#pr-3937-review-follow-up) fixed Help Mute and Unmute for resumed targets.

### S05 defects

- A 90-gold bid plus 20 gold in rent against a 100-gold balance exercises the unfunded path. The [review follow-up](#pr-3937-review-follow-up) applies the reply negotiated by the peer.
- NOT FIXED. `crates/gameplay/dispatch/src/gameplay_transport/house_intent.rs:160` returns the generic house rejection for an expired personal auction. HOUSE-OWN-0 §11 specifies AuctionClosed. The durable owner exposes AuctionClosed, but a distinct client reply requires extending the wire contract.
- NOT FIXED. `apps/game-server/migrations/3611_house_rent_warning_text.sql:160` schedules the next warning one monthly billing period after warning 1. The PostgreSQL reproduction expected overdue warning 2 in the seven-day grace window and the worker returned false. Matching Crystal 201189f8 `src/map/house/house.cpp:1000-1035` and Tibia Wiki's seven-day grace requires a migration. The reproduction is in the branch history at `af5b151c7`.

### S13a bugs

- crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:529 and crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:916 (base). Protect Party should cast with the caster and the adjacent-floor member at distance 36, excluding the member at 37. Resolution selected two recipients, but lowering returned Rejected because it looked up the off-floor member in the same-floor combat bindings. Fixed by 74a8c015649d86803d52d15d4b0b8b4f7c02f88e.

### S14a Team Finder

- **NOT FIXED — The relogged Team Finder editor loses the retained template.** Expected the previous listing values to populate the editor after relog, with no active advertisement until a new upsert. The client resets discovery state at `apps/client/src/features/0098-quick-loot/protocol.rs:53` and builds the editor from the active confirmation at `apps/client/src/bevy_shell/game_ui/team_finder.rs:166`. The applicants query returns an empty listing when the advertisement has ended, even though PostgreSQL retains the template (`crates/gameplay/durability/src/durability/team_finder/query.rs:61`). A fix needs a protocol representation for the template separate from active status, or a change to the neighboring Team Finder query mechanic.

- **FIXED — An expired reconnectable session could publish an advertisement.** Expected the upsert to remain unsettled and leave the listing and receipt tables empty. The PostgreSQL regression received `Some(true)` from the authoring owner at `crates/gameplay/durability/src/durability/team_finder/listing.rs:97` because the shared item fence admits reconnectable sessions. Commit `40559f1d76af65689f975510a6b5ec0370944188` requires an active session under that transaction’s existing session-row lock.

### S19 defects

- `crates/gameplay/dispatch/src/gameplay_transport/player_typing.rs:126` — After the author disconnected and resumed, an eligible observer that had already received start should receive stop. The baseline returned `None` and left the observer showing start. Fixed in `f098cf83f724a0b637597a7de2c955c8d5ea7613`.
- `crates/client-ui/src/features/0233-player-typing/state.rs:24` — A resumed session should clear the previous indicator for a speaker still in its spatial snapshot. The baseline preserved the indicator through session initialization. Fixed in `c6e89c00503e1da50412c0744ae89bf771b063b5`.

## PR #3937 review follow-up

### Production P1

- `house_intent.rs` preserves disposition 2 for `HOUSE_V1` peers lacking `GUILDHALL_V1`, and sends typed `InsufficientFunds` detail to peers that negotiated refusal details. `f_s05_refused_house_intents_leave_title_and_escrow_unchanged` received `[8, 8, 16, 0]` before the fix and `[8, 2, 16, 0]` afterward. It also checks the detail, title, and escrow.
- `private_channel/mutations.rs` and `chat_public.rs` resolve targets from their active transport. A same-session resume retains the loss epoch written by `admission_journal.rs`. The private room reconnect test received `NotOnline` on Invite before the fix and afterward verifies Invite, Join, Exclude, and membership removal. The Help lost-ack test received `NotOnline` on Mute before the fix and afterward verifies Mute and Unmute both apply to the resumed target. Crystal `201189f8` resolves the live named player for these actions in `src/game/game.cpp:3862` and `data/chatchannels/scripts/help.lua:20`.
- `character_chat_recipient.rs` and `chat_intent.rs` deliver tells to ghosts and conceal the recipient's presence from ordinary senders, matching Crystal `201189f8` `src/game/game.cpp:6861`. `superseded_connection_cannot_take_the_reconnected_recipients_tell` received `Ok` for the ghost tell before the fix and afterward verifies `NotOnline` together with the exact line queued for the recipient.

### Tests P1

- The S04b, S04c, S05, S13a, S14a, and S19 PostgreSQL fixture runners release both database and recovery directory after a scenario returns an error or unwinds. When cleanup also fails, the scenario's original error or panic is preserved.
- The five chat relay cases seed a ready replay window while using the real PostgreSQL listener and relay path. Public delivery waits for the relay without a 50 ms poll delay.
- The S13a party read-failure case freezes its owner clock for the cast and cooldown assertions before injecting the roster revision fault.
- The S13a refusal replay case records through a second ordered cast result and checks for vitals across the refusal interval, including frames emitted after the original result.
- The S13a bundle fixture installs the party room in the combat slot. The qualified slot stays empty, as in `apps/game-server/src/node/serve.rs`.

### Review validation

Local PostgreSQL verification passed 36 cases across the updated mechanics and their existing chat and party coverage. The same dispatch test run passed `a_bundle_world_seam_has_no_qualified_room` and `every_gate_call_is_inventoried`. It used a smaller local test partition to fit the Cloud memory limit. The failing pre-fix Help assertion also completed cleanup without adding a database or recovery directory to the local cluster fixtures.

Both shard layouts cover all 4,331 named tests exactly once. The largest per-shard increase from `9788a09f` is 7,743 bytes, within the 20,000-byte allowance.

`cargo fmt --all --check` and `cargo clippy --locked` with `-D warnings` passed for the review changes. Clippy checked dispatch, durability, and game-server individually.

### P2 backlog

- Control the rent worker timestamp to test the exact 30-day comparison.
- Lose the first reply in the party-spell replay test and exercise the original socket in the superseded-generation test.
- Change the tell queue head between classification and dequeue to exercise the queue-head guard independently of the generation fence.
- Classify guild custody frame prefixes before releasing the exclusion writer. Acknowledge liveness probes in the private-chat, public-chat, and Team Finder fixture readers.
