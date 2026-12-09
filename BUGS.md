# S04b

- `crates/gameplay/durability/src/durability/private_channel.rs:166`, `crates/gameplay/durability/src/durability/private_channel/mutations.rs:83`, and `crates/gameplay/durability/src/durability/character_chat_recipient.rs:43`. Expected a resumed owner to retain the room projection and an active resumed player to remain eligible for invitations and tells. The database showed an active replacement transport at generation 2 with loss epoch 1. The old predicate rejected the room projection and returned zero tell recipients. Fixed in `5ab86fb5f16860f6393fe30cd99b911c1fdfb6a9`.
