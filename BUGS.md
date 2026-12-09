# Gameplay defects

## S04b

- `crates/gameplay/durability/src/durability/private_channel.rs:166` and `crates/gameplay/durability/src/durability/character_chat_recipient.rs:43`. Expected a resumed owner to retain the room projection and an active resumed player to remain eligible to receive tells. The database showed an active replacement transport at generation 2 with loss epoch 1. The old predicate rejected the room projection and returned zero tell recipients. Fixed in `5ab86fb5f16860f6393fe30cd99b911c1fdfb6a9`.
- `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/dequeue.rs:54` and `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs:668`. Expected the predecessor to receive `None` and leave the new tell queued for the replacement. The predecessor instead took `Some(Private { speaker_name: "World Receiver", text: "only the replacement can read this" })`. Fixed in `57f3a5ef1f10d2c397dfa6403e0df246ec855b02`.
- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs:1556` and `crates/gameplay/durability/src/durability/character_chat_recipient.rs:42`. Crystal `201189f8` `src/game/game.cpp:6874-6883` delivers the tell to a ghost recipient and replies `NotOnline` to an ordinary sender. The live cross-node case delivered the exact line and replied `Ok`. A fix needs the staff mechanic to expose authorized cross-node ghost visibility and sender access. The failing parity test is preserved in draft commit `64206c2310c0fe4f36fe94ba0ac47840e6644733`.
- **OPEN** `crates/gameplay/durability/src/durability/private_channel/mutations.rs:83` still filters room invitation targets by an empty loss epoch. The reconnect fixture invites a fresh target and passes with this predicate restored. Coverage for inviting a resumed target is pending.

## S04c production defects

- `crates/gameplay/durability/src/durability/chat_public.rs:59` required an empty loss epoch for public-chat access. Expected a resumed session with a current transport to remain eligible. Actual result after a real Help mute and reconnect was a successful receipt replay followed by a missing Help room. Reconnect intentionally retains the historical epoch at `crates/gameplay/durability/src/durability/admission_journal.rs:481`. Fix `4f2ca0bc31b8472f3a0599610a6cf1514958ef64`.
- **OPEN** `crates/gameplay/durability/src/durability/chat_public.rs:425` still filters Help targets by an empty loss epoch. The lost-ack case resumes the moderator and retains the original mute target. Coverage for a resumed target is pending.
