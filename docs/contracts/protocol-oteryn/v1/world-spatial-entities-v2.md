# Spatial actor display names (S-ENTNAME)

All actor, creature, corpse and item positions use Tibia Global z. The floor is an
integer from 0 through 15, ground is 7, and negative floors are invalid.

Capability 286 `WORLD_SPATIAL_ENTITIES_V2` requires capability 6
`WORLD_SPATIAL_ENTITIES`. It extends the existing domain 1 snapshot/delta type 2
entry with field 13 `display_name`; it adds no command or state domain.

When selected, every player, creature/monster and NPC entry (including the own
player and House hirelings) must carry a nonblank UTF-8 name of at most 64 bytes,
without control characters. Objects must omit the field. Missing, repeated,
invalid UTF-8, misplaced and overbound names fail closed on decoding; encoding
validates the same bound. Names are never truncated. Without capability 286, the decoder rejects field 13.

Capability 286 adds 66 bytes to the entry limit and capability 502 (actor motion)
adds 51. For type 2 snapshots and deltas the payload limit is 256 times the entry
limit plus 1,024 bytes.

| Capabilities | Max entry bytes | Max payload bytes |
| --- | ---: | ---: |
| Neither | 128 | 33792 |
| 286 only | 194 | 50688 |
| 502 only | 179 | 46848 |
| 286 and 502 | 245 | 63744 |

Capability 803 (hidden creature health) adds 3 bytes to the entry limit of each row.

The server reads player Character names through the existing admitted chat-name
cache or durable Character name reader, monster names from the runtime creature
policy's display name, static NPC names from the installed NPC catalogue, and
hireling names from their current House projection. Only the observer's existing
interest set is enriched. No database schema or persistence format changes.
Names travel with enter/update entries and every snapshot/resync; a stationary
name change is an update. Capability negotiation, entity identity/generation,
visibility, ordering and leave entries retain their existing meanings.

SRV6 owner decision: a player with active invisibility is omitted from other
players' entity and appearance observations, with or without capability 286 or
empty-outfit support. Existing visibility deltas emit a leave for a previously
visible player; expiry permits a new enter with the same current identity and
generation. The invisible player's own observation remains available. A retained
entity reference, position or player name cannot bypass direct-target visibility;
held attack targets are cleared before observation, chase or damage. Untargeted
area effects retain their source rules. This deliberately differs from Crystal
`201189f8 src/creatures/players/player.cpp:1383-1396`, which keeps invisible players
observable to other players, and is the explicit C17b requirement of SRV6.

The native client's world-view rendering is owned by C04. The client registration
for this capability declares that rendering unsupported until C04 implements it.

Capability372 `NATIVE_CREATURE_ICONS_V1` extends the existing entity entry with
repeated field14 native icons. Each nested entry requires category(field1),
icon ID(field2) and uint16 count(field3), including an explicit zero. The complete
visible list has at most three entries; order and duplicate icon IDs are
preserved. A new full entity observation without icons removes the old list.
There is no new command or domain. Without372, field14 is rejected and encoders
omit it, preserving legacy bytes.

Source-qualified values are Quests category0 on players: RedCross2(count0..111),
ArrowUp17(count1..100), Hazard22(nonzero uint16 count); Modifications category1 on creatures:
ReducedHealth6(count1/5/15), ReducedHealthExclamation7(count0). These are pinned
Crystal `201189f` native definitions, with Soulpit selection from
`src/creatures/monsters/monster.cpp:2341–2348` and
`src/creatures/creatures_definitions.hpp:1470–1483`. The server retains source
keys for independently updated Rotten Blood modifiers, sorts those keys and
publishes the first three current icons. Client duplicate IDs remain distinct;
a count of zero is visible and never means removal.

General `hazard` points use nonzero uint16 counts in pinned Crystal
`src/creatures/players/player.cpp:5573–5583` (Canary same path:5628–5638);
`data/libs/systems/hazard.lua:163` publishes the selected level and Crystal
`data-global/scripts/systems/hazard_primal.lua:1–5` (Canary
`data-otservbr-global/scripts/systems/hazard_primal.lua:1–5`) permits level12.
The native count ABI is uint16 in Crystal `src/creatures/creatures_definitions.hpp:1549–1557`.
Rotten Blood's distinct `rotten-hazard` source key remains limited to
1..4 by its gameplay owner. That regional limit does not narrow the general
wire icon. Both Hazard22 entries may coexist under separate source keys.

Native presentation uses the existing glyph atlas to display ordered labels and
counts beside the actor name (or alone when the name is absent). This is a
presentation difference: it displays authoritative native icon IDs/counts
without inventing an official icon sprite identity. Both RedCross entries are
shown, including count0; a full update without icons clears their labels.

## Hidden creature health (capability 803)

Capability 803 `CREATURE_HEALTH_HIDDEN_V1` requires capability 6 and extends the entity entry with
field 17 `health_hidden`, a varint whose only value is 1. It stands at most once, on creatures only,
and marks a creature whose name and health bar the source hides. Another value, a repeated field or
the field on another kind fails closed. Without 803 the field is rejected and encoders omit it. There
is no new command or domain.

The server never sends the real health of such a creature: `health_percent` is 100 while it lives,
with or without 803, and 0 only from its death until its corpse replaces it. Field 13 still carries
its name under capability 286, because that field is never blank; a client that selected 803 draws
neither the name nor the bar over the creature.

Capability 803 also admits one quest icon on a creature: field 14 with category 0, id 9
(PurpleShield) and count 1..20, the shields of The Monster (Crystal
`data-global/scripts/quests/cradle_of_monsters/the_monster_fight.lua:57,180-195`). Without 803 the
encoder omits it and a decoder refuses it, so the bytes under capability 372 alone stay the same. On
a player this icon fails closed.

Source: Crystal `201189f8 src/server/network/protocol/protocolgame.cpp:7883-7894` and
`:9204-9229` (hidden type, empty name, health byte 0). The mark follows the creature type's
`healthHidden` flag. Scripts that switch the flag on a living creature are not modelled.
