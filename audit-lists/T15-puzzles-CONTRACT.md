# Puzzle callbacks: contract for the content session

All callbacks are world callbacks. Required keys on every callback: `key`, `quest`, `trigger`,
`selector`, `reversible`, `passages`, `storage`, `offerings`, `return_on_failure`, `sources`
(`lever`, `teleport`, `failure_message`, `item_on_target` may be omitted). Examples below show only the
keys that matter; add the rest (`passages: []`, `offerings: []`, `reversible: false`, nulls).
`sources` of imported rows need the prefix `crystal:201189f871d23597b82caf88fd611454a2ddefb8:`
(`oteryn-authored:` is accepted only in the authored file). `quest`, track names, appearance ids and ordinals marked VERIFY are placeholders for the content session.
The examples were not run through the loader or a map.

## Loader and selection rules that shape these rows

Line numbers are at base b07a17d4: read-only `world_callbacks.rs:958,2408`; world admission needs
writes `world_callbacks.rs:2253`; selected source needs admission `:2688`; source prefix `:2655`;
track initials `:2899` and `counter_initials.rs:4,20`; selection `dispatch quest_callbacks.rs:446`
(an absent track reads -1 at `:458`) and `world_callbacks/phase.rs:8,27,105`.

- A `read_only` storage row makes the whole callback read-only: every row `read_only`, no
  `item_on_target`, `lever`, `preserve` or `increment`, needs `teleport` (or a native `step_in`),
  and `return_on_failure` on `step_in`.
- `requires_world_admission`, and so `item_on_target` with `selected_instance`, needs at least one
  state write. A guard that only reads is then `"preserve": true`.
- A track that starts at 0 needs `"track_initials": {track: 0}` on every callback that writes it
  (an absent track is -1), and writers must be listed before readers of the same track.
- Callbacks sharing a selector and an item need `effects.storage_branch: true` on all of them and,
  for each pair, one track with disjoint ranges. When two or more share it and none is eligible,
  the use is rejected with no `failure_message`. `step_in` callbacks sharing a selector need
  disjoint `preserve`/`read_only` ranges instead.

## New fields (all optional, inside `effects`; old content and pins are unchanged)

| Field | Type and range | Meaning and limits |
|---|---|---|
| `requires_form` | u16, nonzero; needs `selector.native` | callback matches only while the selected placement shows this appearance now |
| `reset_to` | u16, nonzero; needs `reset_after_ms` | the timed revert writes this appearance instead of the authored one |
| `timed_swap` | object | see below |
| `timed_swap_close` | string, 1..64 of `a-z0-9-_/` | restores the named swap now |
| `requires_swap` | same string | callback matches only while the named swap is open |
| `eject_players` | `{minimum, maximum, destination}`; positions `{x,y,floor}`, floor -15..0 | every player in the single-floor rectangle (span < 64 each way, destination outside it) is moved |
| `storage_branch` | bool; trigger `use`, non-empty `storage` | lets two callbacks share a selector when their storage ranges on one track are disjoint |

`timed_swap`: `{ "swap": name, "duration_ms": 1000..3600000, "refuse_while_open": bool (default
false), "tiles": [1..256 unique positions: {"position":{x,y,floor}, "items":[1..8 appearance ids,
bottom first], "blocked": bool (default false)}] }`. `timed_swap`, `timed_swap_close`,
`eject_players`: player actor, trigger `use` or `step_in`, no `scene`.

Swap behaviour: all tiles or none; refused before the durable write (nothing is spent) if a tile
is missing, a house tile, held by another swap, or an appearance is unknown to the bundle. A list
without a leading ground keeps the authored ground. Keep the authored item order (ground at
ordinal 0) for anything a later selector must hit. A swap of the same name keeps its deadline
(unless `refuse_while_open`). Dropped items and creatures stay where they are. Movement and view
use the swapped tile; spell and projectile checks still use the authored tile.
Every swap ends at its deadline, on `timed_swap_close`, when the player who opened it dies or
leaves, and on server restart (memory only; quest tracks stay). `reset_after_ms` reverts
(soil) are also memory only: after a restart the authored map shows.

## 1. Forgotten Knowledge plant

Seed on soil (`use`, one callback per soil tile). Uses only existing fields plus `requires_form`.
A storage write is mandatory for `item_on_target`.
```json
{"key":"oteryn:quest-callback/fk/plant/seed-1","quest":"oteryn:quest.forgotten_knowledge","trigger":"use",
 "selector":{"position":{"x":32700,"y":32100,"floor":-4},"native":{"position":{"x":32700,"y":32100,"floor":-4},"appearance":23814,"ordinal":0}},
 "requires_world_admission":true,
 "item_on_target":{"item":"oteryn:item.tibia.i23811","count":1,"selected_instance":true,"target_replacement":23816},
 "effects":{"requires_form":23814,"reset_after_ms":600000},
 "storage":[{"track":"oteryn:quest-progress/fk/plant/seeded","minimum":0,"maximum":1000000,"set":1,"increment":true}],
 "track_initials":{"oteryn:quest-progress/fk/plant/seeded":0}}
```
VERIFY soil positions, floor (quests floor = 7 - z) and authored appearance.

Water on soil (`use`, same selector): `item_on_target` `{"item":"oteryn:item.tibia.i23810","count":1,
"selected_instance":true,"reusable":true,"target_replacement":23815}`, `effects`
`{"requires_form":23816,"reset_after_ms":600000,"reset_to":23814}`, storage
`fk/plant/counter` `{"minimum":0,"maximum":1000000,"set":1,"increment":true}` with
`track_initials` 0. The bird track (cage step) is written the same way.

Tree bloom (water on tree, `use`): `refuse_while_open` is the donor's "already active".
Donor: tree 6180 at 32737,32116 z10 (floor -3), needs plant >= 5 and bird >= 3.
```json
{"trigger":"use","requires_world_admission":true,
 "item_on_target":{"item":"oteryn:item.tibia.i23810","count":1,"selected_instance":true,"reusable":true},
 "storage":[{"track":"oteryn:quest-progress/fk/plant/counter","minimum":5,"maximum":1000000,"set":5,"preserve":true},
            {"track":"oteryn:quest-progress/fk/plant/bird","minimum":3,"maximum":1000000,"set":3,"preserve":true},
            {"track":"oteryn:quest-progress/fk/plant/blooms","minimum":0,"maximum":1000000,"set":1,"increment":true}],
 "track_initials":{"oteryn:quest-progress/fk/plant/blooms":0},
 "effects":{"timed_swap":{"swap":"fk/bloom","duration_ms":60000,"refuse_while_open":true,"tiles":[
   {"position":{"x":32737,"y":32114,"floor":-3},"items":[3617]},
   {"position":{"x":32736,"y":32117,"floor":-3},"items":[775,11108]}]}}}
```
List every tile of the donor bloom table (actions_plant.lua lines 6-200; 193 entries, items of
one position merged bottom first). The `blooms` row exists only to give the callback the
state write the loader requires.

Tree gate (`step_in` on the tile at 32736,32117): selector on the authored ground of that tile,
`effects.requires_swap: "fk/bloom"`, `return_on_failure: true`, `read_only` guards. Three
callbacks on one selector: counter -1..4; counter 5+ with bird -1..2 (both `teleport`
32737,32117 z10, `facing` 2); counter 5+ with bird 3+ (`teleport` 32720,32927 z14, floor -7).

Parrot cage: step 1 (item 23812 on the creature "cave parrot") is NOT supported; no callback or
route takes an item on a creature. Step 2 (cage 23813 -> 23812, bird +1) is an ordinary
`item_on_target`, but the cage 23813 cannot be obtained without step 1.

Counter reset on boss kill: the donor branch is unreachable (dead code), so none is required.
If wanted: `state_ops` `{"track":...,"from":{"kind":"any"},"effect":{"kind":"add_at_least","value":-1000000000,"minimum":0}}`.

Seed then water on one soil: the seed's pending revert is dropped by revision (a stale decay
does not apply), and the water's own revert writes `reset_to` (read, not tested).

## 2. Ferumbras' Ascendant riddle

Tracks: `fa/elements/stage` (0 none; gem colour * 10 + levers done: red 10 after the gem, then 11,12,13,14) and
`fa/elements/since` (time of the gem step, `state_ops` only, no `track_initials`). Every
callback that writes `stage` carries `"track_initials": {"oteryn:quest-progress/fa/elements/stage": 0}`
(left out below for brevity).

Red gem (`step_in`, donor aid 53812, gem 8646 -> 8648, 60 min token):
```json
{"trigger":"step_in","requires_world_admission":true,
 "storage":[{"track":"oteryn:quest-progress/fa/elements/stage","minimum":0,"maximum":99,"set":10}],
 "state_ops":[{"track":"oteryn:quest-progress/fa/elements/since","from":{"kind":"elapsed_at_least","seconds":3600},"effect":{"kind":"set_now"}}],
 "success_message":"You hear a whisper: 'You will not be guided but your path shines in the colours red, blue and green. Heed this hierarchy.'",
 "effects":{"timed_swap":{"swap":"fa/gem-red","duration_ms":3600000,"tiles":[
   {"position":{"x":1,"y":1,"floor":-6},"items":[8648]},
   {"position":{"x":0,"y":0,"floor":-6},"items":[19092],"blocked":true}]}}}
```
The swap holds the gem tile and the four basins (x-1,y-2)=19092, (x,y-2)=19093, (x-1,y-1)=19094,
(x,y-1)=19095, donor positions relative to the gem. VERIFY gem position. NOTE: the donor lever
order is red, green, blue (action ids 53821, 53822, 53823) but its whisper says red, blue, green.
The order is content data (which lever callback guards which stage); the content session decides.

Lever (`use`, one success and one wrong-order callback per lever and gem; same `selector`, both
`storage_branch: true`, disjoint ranges on `stage`). Red gem, red lever at 33651,32661 z13 (floor -6):
```json
[{"trigger":"use","lever":[9110,9111],"requires_world_admission":true,
  "storage":[{"track":"oteryn:quest-progress/fa/elements/stage","minimum":10,"maximum":10,"set":11}],
  "state_ops":[{"track":"oteryn:quest-progress/fa/elements/since","from":{"kind":"elapsed_less_than","seconds":3600},"effect":{"kind":"add","value":0}}],
  "success_message":"Something clicked.",
  "effects":{"storage_branch":true,"reset_after_ms":2000}},
 {"trigger":"use","lever":[9110,9111],"requires_world_admission":true,
  "storage":[{"track":"oteryn:quest-progress/fa/elements/stage","minimum":11,"maximum":14,"set":0}],
  "state_ops":[{"track":"oteryn:quest-progress/fa/elements/since","from":{"kind":"any"},"effect":{"kind":"add_at_least","value":-1000000000000,"minimum":0}}],
  "success_message":"Something clicked at same time a booming sound almost deafens you.",
  "effects":{"storage_branch":true,"reset_after_ms":2000,"eject_players":{
     "minimum":{"x":33642,"y":32655,"floor":-6},"maximum":{"x":33660,"y":32667,"floor":-6},
     "destination":{"x":33646,"y":32654,"floor":-6}}}}}]
```
The wrong-order branch clears `since`, so the gem can be stepped again at once.
Each lever needs success and wrong-order rows for all three gems (up to six on one selector,
all `storage_branch`). For lever k (1..4) and base 10, 20 or 30: success range base+k-1 to
base+k-1, set base+k; lever 1 wrong range base+1..base+4; levers 2..4 wrong range
base..base+k-2 (donor: lever 1 is wrong once any lever is done; 2..4 are wrong while the
earlier ones are not done).
Donor exit 33646,32654 z14 (floor -7); VERIFY rectangle and floors. The message goes to
the user only, not to each ejected player. Fourth lever: red 33671, blue 33672, green 33673,
y 32688 (choose by stage 13/23/33, success sets 14/24/34).
A swap belongs to whoever opened it first: a second player taking the same gem keeps their own
progress and token but loses the scene when the first player leaves or at the first deadline.

Seal gate (`step_in`, donor aid 24844): read-only `stage` 14..14 (plus the other colours as
separate callbacks), `teleport` 33593,32658 z14, `failure_teleport` two tiles south,
`failure_message` "You not proven your worth. There is no escape for you here.".

## 3. Blood well

Tracks `fa/well/{bones,ring,teeth,flower}` (0/1), `fa/well/count`, `fa/well/statue`; every
writer declares each of them it writes in `track_initials` as 0 (left out below for brevity).
Offering (`use`, one callback per item: 3661, 9685, 22158, 22170). The fourth offering is a
second callback on the same selector with a disjoint `count` range that also carries the swap.
```json
[{"trigger":"use","requires_world_admission":true,
  "item_on_target":{"item":"oteryn:item.tibia.i3661","count":1,"selected_instance":true},
  "storage":[{"track":"oteryn:quest-progress/fa/well/bones","minimum":0,"maximum":0,"set":1},
             {"track":"oteryn:quest-progress/fa/well/count","minimum":0,"maximum":2,"set":1,"increment":true}],
  "effects":{"storage_branch":true}},
 {"trigger":"use","requires_world_admission":true,
  "item_on_target":{"item":"oteryn:item.tibia.i3661","count":1,"selected_instance":true},
  "storage":[{"track":"oteryn:quest-progress/fa/well/bones","minimum":0,"maximum":0,"set":1},
             {"track":"oteryn:quest-progress/fa/well/count","minimum":3,"maximum":3,"set":1,"increment":true}],
  "effects":{"storage_branch":true,"timed_swap":{"swap":"fa/well","duration_ms":3600000,"tiles":[
    {"position":{"x":33421,"y":32383,"floor":-5},"items":[22166],"blocked":true},
    {"position":{"x":33422,"y":32383,"floor":-5},"items":[22167],"blocked":true},
    {"position":{"x":33421,"y":32384,"floor":-5},"items":[22168],"blocked":true},
    {"position":{"x":33422,"y":32384,"floor":-5},"items":[22169],"blocked":true},
    {"position":{"x":33415,"y":32379,"floor":-5},"items":[22161],"blocked":true}]}}}]
```
Donor transforms founts 2094..2097 and statue 22163 -> 22161 (z12, floor -5). VERIFY the order of
founts and the statue's authored appearance. The donor never reverts them until the statue is
used; here the swap is bounded to 60 minutes.

Statue (`use`, donor actions_statue.lua):
```json
{"trigger":"use","selector":{"position":{"x":33415,"y":32379,"floor":-5},"native":{"position":{"x":33415,"y":32379,"floor":-5},"appearance":22163,"ordinal":1}},
 "requires_world_admission":true,
 "storage":[{"track":"oteryn:quest-progress/fa/well/count","minimum":4,"maximum":4,"set":4,"preserve":true},
            {"track":"oteryn:quest-progress/fa/well/statue","minimum":0,"maximum":0,"set":1}],
 "success_message":"You douse the sacred statue's flame. The room darkens.",
 "effects":{"timed_swap_close":"fa/well"}}
```
The statue has no `requires_swap`, so a player whose swap already ended (logout, death, 60
minutes, restart) can still douse it and keep the progress. `selector.native` must name the
authored placement (VERIFY appearance and ordinal).
The donor leaves the well unusable for everyone after dousing until restart; here the swap closes
and others can offer again (owner question). Donor offerings are refused while the founts flow:
an offering callback cannot say "swap not open", so a swap held by another player keeps its
deadline and the offering is still accepted.

Gate (`step_in`, aid 53802): `return_on_failure: true`, read-only `statue` 1..1, `teleport` 33414,32379 z13 (floor -6),
`failure_teleport` two tiles south, `success_message` "You have performed the Blood Well Ritual
and now are worthy to enter the lower tunnels.".
