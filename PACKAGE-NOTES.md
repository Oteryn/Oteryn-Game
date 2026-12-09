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
