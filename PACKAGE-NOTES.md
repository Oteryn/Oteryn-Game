# Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`. PostgreSQL regressions run against the retained local cluster. A smaller local test partition is used when a repository shard exceeds the Cloud memory limit.

## S04b Private rooms and tells

- `crates/gameplay/durability/src/durability/private_channel.rs` keeps the room projection accessible after a same-session reconnect. `lost_create_invite_and_tell_acknowledgements_replay_once_after_reconnect` failed with a missing resumed owner projection when the old predicate was restored.
- `crates/gameplay/durability/src/durability/character_chat_recipient.rs` keeps a player with an active replacement transport reachable by tell. The same test returned `NotOnline` for the resumed player when the old recipient predicate was restored.
- `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/dequeue.rs` and `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs` fence tell dequeue to the current transport and the classified queue entry. `superseded_connection_cannot_take_the_reconnected_recipients_tell` failed because the predecessor consumed the tell when these changes were restored to staging.
- Reverted the invitation target predicate change in `crates/gameplay/durability/src/durability/private_channel/mutations.rs`. The reconnect test stays green with the old predicate because it invites a fresh target.
- Open in `BUGS.md` are cross-node ghost visibility for tells and invitation eligibility for resumed targets.
- The existing guild-chat custody test also failed on the pre-merge production code with `Unavailable(RootNotReady)`. Its fixture now gives the exclusion writer a separate ready database holder while preserving the original concurrency assertions.
- Validation passed in dispatch and durability with all targets checked and 35 distinct tests passed (4 new, 31 existing). The corrected guild-chat case was rerun individually.

## S04c Public chat

- `crates/gameplay/durability/src/durability/chat_public.rs` keeps public room access available to a resumed session with an active transport and a historical loss epoch. `public_chat_replays_committed_help_mute_after_lost_ack_without_extending_it` failed because Help disappeared after replay when the old predicate was restored.
- Reverted the Help-target lookup change in the same file. The test resumes the moderator and uses the original mute target throughout. It does not exercise a resumed target.
- Open in `BUGS.md` is Help target eligibility after reconnect.
- Validation passed with all touched crates checked for all targets and 7 tests passed (5 new, 2 existing).

## S05 Housing auctions and rent

- `crates/gameplay/dispatch/src/gameplay_transport/house_intent.rs` reports an unfunded personal house bid using the existing `InsufficientFunds` disposition. `f_s05_refused_house_intents_leave_title_and_escrow_unchanged` received generic rejection with the old mapping and checked that title and escrow did not change.
- All production changes from this member are retained.
- Open in `BUGS.md` are a distinct expired-auction reply (a wire contract change) and the seven-day rent warning schedule (a migration).
- Validation passed with all touched crates checked for all targets and 17 tests passed (7 new, 10 existing).

## S13a Party spell recipients

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs` lowers the exact actors from the qualified party roster, so an eligible member on an adjacent floor receives the spell. `party_presence_includes_other_floor_at_36_and_excludes_37` returned `Rejected` with the staging bindings and asserts the exact installed recipients.
- All production changes from this member are retained. Its `BUGS.md` entry is fixed.
- Validation passed with all touched crates checked for all targets and 33 tests passed (8 new, 25 existing).

## S14a Team Finder leader

- `crates/gameplay/durability/src/durability/team_finder/listing.rs` requires an active controller when authoring a listing. `expired_reconnect_grace_cannot_publish_a_leader_advertisement` received `Some(true)` with the old gate and asserts that both listing and receipt tables stay empty after refusal.
- All production changes from this member are retained.
- The existing membership fixture failed on the pre-merge code during the initial snapshot and busy-holder probe. It now sequences cold snapshots and sends the busy attempt through the existing retry budget.
- Open in `BUGS.md` is repopulating the relogged editor from the retained template without advertising it.
- Validation passed with all touched crates checked for all targets and 27 tests passed (6 new, 21 existing).

## S19 Player typing

- `crates/gameplay/dispatch/src/gameplay_transport/player_typing.rs` queues a stop for observers that already received a start when the author reconnects. `resumed_author_cannot_republish_from_the_old_generation_and_observer_gets_stop` failed because no stop reached the observer with the old runtime.
- `crates/client-ui/src/features/0233-player-typing/state.rs` clears the previous typing indicators when initializing a new session view. `resumed_snapshot_clears_lost_stop_and_ignores_a_predecessor_start` found a stale indicator in the resumed view with the old initialization.
- All production changes from this member are retained. Both of its `BUGS.md` entries are fixed.
- Validation passed with all touched crates checked for all targets and 24 tests passed (5 new, 19 existing).

## Package validation

`cargo fmt --all` and `cargo fmt --all --check` passed. `cargo clippy --locked` with `-D warnings` passed for dispatch, durability, client, and client UI. The six member runs recorded 143 test passes with local PostgreSQL for the database cases.
