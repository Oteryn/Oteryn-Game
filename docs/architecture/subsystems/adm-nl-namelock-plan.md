# ADM-NL character namelock

Owner decision 1 (2026-12-07) places namelock truth in the Game Enforcement store. The ADM-01 R3 command binds a character, operation, stream and decision revision. Apply writes an indefinite restriction and fences the character's current sessions in the same transaction. Revoke advances the stream revision and records an enforcement receipt.

Authenticated fresh admission checks the character's Game Enforcement streams before reserving a player. The durable session insert repeats the check under the admission locks. Both use the existing security-state refusal. Existing session consumers honor the durable fence for play and reconnect.

The existing offline Character Services rename command validates ownership, revision and the requested name. Its commit lifts the character's active namelocks and links each lift to the committed rename receipt. Rename preserves the last ADM decision revision for ordering subsequent ADM commands. Rejected renames and immutable receipt replays leave current locks intact.

Focused coverage exercises apply and the live fence, refused admission, invalid and valid rename, and explicit revoke through the Game callers. PostgreSQL cases live in the dispatch mount and return successfully when the database route is absent.
