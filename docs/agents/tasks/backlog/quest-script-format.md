# Row kind quest_script and other row fields
changed: df462cc115 (first engine commit): row kind `quest_script`; NPC-callback `self_target` with a one-item `give`.
changed: b2a77c147c: `on` reward, creature_step, death, every; checks roll, facing, outfit, boss_ready; condition fields `say`, `to`; actions `move`, `become`; `credit.behind`; a lock counts from the time of its step.
changed: cfd1fc3b70: `roll.die`; `remove` also takes objects of the map file away.
changed: 361840dbf5: action `send_back` (only `creature_step`).
All changes are additive: a row that was valid before stays valid. 

## 1. `quest_script` (from df462cc115)

New optional kind of `content/quests/mechanic-tables/r4_<name>.json` (`{"schema": 1, "rows": [...]}`).
Old rows, their format and their digests do not change. A script sits around an existing callback
row; it does not replace it. `floor` is negative below ground, as everywhere.

```json
{"kind": "quest_script",
 "key": "oteryn:quest-script/<quest>/<name>",
 "on": {"callback": "oteryn:quest-callback/<row>"},
 "require": [ ...conditions... ],
 "then": [ ...steps... ],
 "sources": ["crystal:<sha>:data-global/scripts/quests/<file>.lua:<lines>"]}
```

### `on`: what starts it (exactly one)
- `{"callback": "oteryn:quest-callback/<row>"}` USE, step in or step out of that row. `require` is asked
  before the row runs, `then` starts after its commit. A wrong key never starts anything: check it.
- `{"tool": {"items": ["oteryn:item.tibia.i22254"], "targets": [1234], "area": {"from": {...}, "to": {...}}}}`
  the "any other target" answer: this item on a map object that has NO callback row for this item.
  `targets` are appearances; leave out for every object, but then `area` is needed.
- `{"step": {"positions": [{"x": 1, "y": 2, "floor": -7}], "appearance": 1234}}` a step without a
  callback row (memory effects only).

### `require`: a message for each failed condition
The first condition that fails refuses: its `message` is shown, its `effect` appears on the player.
Set `failure_message` of the callback row to null then, or both are shown. `"not": true` turns a
check round. The conditions choose the refusal only. The row must keep its own `storage` guards.
```json
{"check": {"track": {"track": "oteryn:quest-progress/<t>", "minimum": 7, "maximum": 9}}, "message": "Not yet.", "effect": 3}
{"check": {"timer": {"track": "oteryn:quest-progress/<t>", "after_s": 60}}, "message": "Wait a minute."}
{"check": {"level": {"minimum": 150}}, "message": "You need level 150."}
{"check": {"inside": {"from": {"x":1,"y":2,"floor":-7}, "to": {"x":3,"y":4,"floor":-7}}}}
{"check": {"object": {"position": {"x":1,"y":2,"floor":-7}, "appearance": 1234}}}
{"check": {"creatures": {"creatures": ["oteryn:creature.rat"], "area": {"from":{},"to":{}}, "at_least": 1}}, "not": true, "message": "Kill it first."}
{"check": {"players": {"area": {"from":{},"to":{}}, "at_least": 2}}}
{"check": {"unlocked": {"lock": "cults/torch", "scope": "shared"}}, "message": "Somebody used it a moment ago."}
```
- `timer`: the track holds seconds since 1970. 0, -1 or no value passes. If the track already holds
  the END of the wait, use `after_s: 0`. This is also the check for STEP rows.
- `scope` of a lock: `shared` (default), `tile` (one per triggering tile), `player`.

### `then`: any number of effects, messages and later steps
Steps are written in the order of `after_ms` (from the trigger, at most one hour). `only_if` has the
same conditions as `require` (their messages are not shown) and is asked when the step runs:
`"otherwise": "skip"` (default) goes on with the next step, `"cancel"` ends the script. This is the
position check and the cancel rule. Write a restoring step with `skip`, never after a `cancel`.
```json
{"after_ms": 2000,
 "only_if": [{"check": {"inside": {"from": {"x":1,"y":2,"floor":-7}, "to": {"x":1,"y":2,"floor":-7}}}}],
 "otherwise": "cancel",
 "do": [ ...actions... ]}
```
Actions. Without `positions` the tile of the trigger is meant; without `area` the triggering player.
```json
{"effect": {"effect": 15, "positions": [{"x":1,"y":2,"floor":-7}], "on_player": true}}
{"message": {"text": "You hear a click.", "area": {"from":{},"to":{}}}}
{"say": {"text": "The snake is happy.", "position": {"x":1,"y":2,"floor":-7}}}
{"transform": {"positions": [{"x":1,"y":2,"floor":-7}], "from": 100, "to": 200}}
{"place": {"positions": [{"x":1,"y":2,"floor":-7}], "appearance": 300, "for_ms": 30000}}
{"remove": {"positions": [{"x":1,"y":2,"floor":-7}], "appearance": 300}}
{"spawn": {"creature": "oteryn:creature.rat", "positions": [{"x":1,"y":2,"floor":-7}]}}
{"remove_creatures": {"creatures": ["oteryn:creature.rat"], "area": {"from":{},"to":{}}, "limit": 1, "effect": 3}}
{"harm": {"harm": {"element": "fire", "minimum": 100, "maximum": 200, "effect": 7}}}
{"harm_percent": {"element": "death", "percent": 30, "effect": 18, "area": {"from":{},"to":{}}}}
{"lock": {"lock": "cults/torch", "scope": "shared", "for_ms": 306000}}
{"credit": {"callback": "oteryn:quest-callback/<other row>", "area": {"from":{},"to":{}}}}
```
- `remove` takes away every object with this look, also one of the map file (from cfd1fc3b70). The ground stays. `place` puts the object back.
- `harm_percent` ignores protections, `harm` does not.
- `lock` with `for_ms: 0` opens it. Locks of the first step are taken before the commit.
- `credit` writes the `storage` of another callback row for the player, or for each player in the
  area, if that player's stored values allow it. A row that a script pays never answers a use or a
  step itself. One script may name one row once.

### Restart
Locks and waiting steps are in the memory of the Channel. A restart drops them and the map shows its
file again. So: nothing that a player must keep may exist ONLY in a later step. Write it in the
callback row at the trigger, or store a time there and compare it with `timer`.

### Bounds
24 conditions, 32 steps, 32 actions in a step, 256 positions in an action, 32 spawn positions, area
side at most 256, text at most 255 bytes, lock at most 24 h.

## 2. Self-target item exchange
Existing NPC-callback field `self_target` with `carried_item` may now have a `give` of one plain item
(count 1, no contents, no additional items).
```json
{"carried_item": "oteryn:item.tibia.i23813",
 "self_target": {"minimum": {"x":32737,"y":32117,"floor":-10}, "maximum": {"x":32737,"y":32117,"floor":-10}},
 "take": [{"item": "oteryn:item.tibia.i23813", "count": 1}],
 "give": {"item": "oteryn:item.tibia.i23812", "count": 1}}
```

## 3. Second engine commit (b2a77c147c, extended by cfd1fc3b70)

More `on`:
```json
{"reward": "oteryn:quest-reward/<row>"}
{"creature_step": {"creatures": ["oteryn:creature.<c>"], "positions": [{"x":1,"y":2,"floor":-7}], "appearance": 1234}}
{"death": {"creatures": ["oteryn:creature.<c>"], "area": {"from":{},"to":{}}}}
{"every": {"every_ms": 60000, "near": {"from":{},"to":{}}}}
```
- `reward`: around an NPC-callback row that a carried item starts (`creature_target`, `self_target`,
  corpse). The tile of the trigger is the target creature's, else the player's. A refusal takes no item.
- `creature_step` and `death` have no player: no `message`/`effect`/`say` in `require`, no player check
  (`track`, `timer`, `level`, `inside`, `facing`, `outfit`, `boss_ready`, player locks), and
  message/harm/move/credit need an `area` (credit may use `behind`). The dead creature's tile is the trigger tile.
- `every` (1 s to 1 h) runs while a player is in `near`; like above, and every action names its positions.

More checks and refusal fields:
```json
{"check": {"roll": {"from": 1, "to": 5, "of": 100}}, "not": true, "say": "Still unwilling."}
{"check": {"facing": "north"}}
{"check": {"outfit": {"looks": [5, 2, 6]}}, "message": "You must look like an orc."}
{"check": {"boss_ready": {"boss": "oteryn:boss.<b>"}}, "message": "You have to wait {time}.", "to": {"x":1,"y":2,"floor":-10}}
```
- `roll`: all bands with the same `of` in one trigger read ONE draw. For independent draws add
  `"die": 1`, `"die": 2` (0 to 255, from cfd1fc3b70).
- `outfit` is a temporary look (disguise, transformation), not the player's own outfit.
- `boss_ready` only in `require`; `{time}` becomes "1 hour, 5 minutes".
- `say` is spoken by the refused player. `to` takes the refused player there, only with `on.step`; rows
  of the callback format have `failure_teleport` for this.

More actions:
```json
{"move": {"to": {"position": {"x":1,"y":2,"floor":-10}}, "area": {"from":{},"to":{}}, "effect": 11}}
{"move": {"to": {"shift": {"x": 0, "y": 0, "floors": 1}}}}
{"become": {"creatures": ["oteryn:creature.<a>"], "area": {"from":{},"to":{}}, "to": "oteryn:creature.<b>", "health": "keep", "effect": 3}}
{"credit": {"callback": "oteryn:quest-callback/<row>", "behind": true}}
```
- `shift.floors`: positive goes up. `health`: `full` (default) or `keep` (at most the new maximum).
- `{"send_back": {"effect": 11}}` puts the creature back on the tile it came from (only `creature_step`): energy
  fences and other tiles that monsters may not cross.
- `behind`: the players on the tile that the creature came from (only `creature_step`).
- The time of a `lock` counts from its step: `lock` 30000 at 0 and a step at 30000 with
  `only_if unlocked` reverts, and a second use in between makes the first revert do nothing.

### Recipes (donor script -> rows)
Ferumbras' Ascendant
- Spirit flute: one `reward` row for each creature (`creature_target`, takes 22254) + script `on.reward`:
  `inside`, then `roll` 1..50 of 100 with `say` "This one's still unwilling reveal whether it's your spirit
  animal.", then `roll` 1..5 of 100 with `say` "This one has shaken its head. This probably means it's not
  your spirit animal."; `then` `say` "Finally this one reveal your spirit animal.". Item goes only on success.
- Habitat match 34315-34322: `creature_step` with the right creatures on the tiles: `remove_creatures`, effect,
  `say`, `credit` with the area round the pillar.
- Habitat levers: script on the lever row: `spawn` at 0, terrain `transform`s in a step at 2000 ms.
- Flowers (`remove` + `place` of 3676-3678): one `step` script for each form (22538 to 22541, `appearance` + `transform`; one step changes one
  form only). Lever: `require` nine `object` checks, `then` place the way, step at 30000 ms reverts.
- Seals 24839-24846: `on.step`, `require` track and `boss_ready` with `message` and `to`, `then` `move`.
- Desperate soul: `creature_step`, `remove_creatures`, `effect`, `credit` with `behind`; the 120 s are a
  stored time in the paid row.
Cults of Tibia
- Gareth lever: script on the lever row (which flips the lever and clears access_door_gareth). First a step
  that `remove`s 15487 on x33300-33305 of the three rows; then for each stone (`die` 1, 2, 3) six steps with
  `only_if` `roll` n..n of 6: `place` 15487, `effect` 3, `credit` a row that stores that offset.
- Corruptor/Source exposure: `reward` row takes 25774 on the creature, script `become` with `keep`, `lock`
  30000, step at 30000 `only_if unlocked` `become` back.
- Carlin vortices: `on.death`, two steps with `roll` 1..1 and 2..2 of 2, `place` 32414 / 32415 `for_ms` 60000;
  the vortex itself is `on.step` with `appearance` 32414.
- Orc rifts: `outfit`. River 5517: two `on.step` scripts are not needed: first `boss_ready`, then `track`
  with `to`, then `move`. Boss entrances: `boss_ready` + `move`.
Forgotten Knowledge
- Teleport tree: `facing`. Rod: `move` with `shift`. Energy fence and similar: `creature_step`.
  Challenger portals: `on.step` + `boss_ready`.
Not covered by rows: worn items (boots of homecoming, the Misguided amulet and its drops).
