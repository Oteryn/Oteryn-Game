# ADD-0240

- **NOT FIXED** — `apps/client/src/features/0007-chat/console.rs:423` adds Party Chat to the channel dialog for a fresh nonmember. Crystal 201189f8 `src/creatures/interactions/chat.cpp:626-635` only lists the channel for a character in a party. The wire-admitted parity case `party_channel_is_unavailable_to_a_character_without_a_party` expected the entry to be absent and observed `["Party Chat", "Loot: closed", "Server Log: closed", "NPC: closed"]`. The change requires editing the shared channel dialog owned by mechanic 0007.
