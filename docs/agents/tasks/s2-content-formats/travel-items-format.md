# Travel objects and item data: rows for the content session

Code: branch tip of this packet. Positions use a negative floor (donor z 9 = `"floor": -9`).

## 1. Travel objects

File: `content/quests/world-callbacks/r4_travel_objects.json` = `{"schema":1,"callbacks":[ROW, ...]}`.
At most 512 rows in one file: split into `r4_travel_wagons.json`, `r4_travel_shrines.json`, ... (names `r4_[a-z0-9_]+.json`,
mounted automatically). No file = no rows. A wrong row refuses boot. The runtime bound of all callbacks together is 2560
(about 1812 JSON rows today plus code rows); the full set below is about 350 rows (182 of them are shrine exits).

Fields of a row:
- `key`: unique, `oteryn:quest-callback/travel/<name>`.
- `quest`: owner of the tracks. All rows with one track must name one quest. The examples use
  `oteryn:quest.authored.kazordoon_ore_wagons` and `oteryn:quest.authored.world_passages`; add the quest definition if your quest index requires one.
- `trigger`: `use` or `step_in`.
- `selector`: the object. `{"action":N}` / `{"unique":N}` match OUR placement's own attribute (only if our map carries it),
  otherwise `{"position":{..},"ordinal":O,"appearance":ID}`. `native` = the same three values of our placement (ordinal 0 = ground); `return_home` rows require it.
  `step_in` rows allow `position_aliases` (at most 7 more tiles). `step_in` ordinal outside `native` is 0 or absent. A2-A3, A8-A10: replace `action`/`unique` by the position if our placements lack them.
- `teleport`: landing. `failure_teleport`: landing on refusal (absent = back to the tile the player came from).
- `minimum_level`. Without `storage` it needs `selector.position` + `"ordinal":0`, `teleport` and `return_on_failure:true`.
- `storage`: `[{track,minimum,maximum,set}]` write; `"increment":true` adds `set`; `"read_only":true` only checks (then `return_on_failure:true`, no `minimum_level`).
- `track_initials`: first value of a track. Repeat it on every row that names the track.
- `state_ops`: time check. `elapsed_less_than 604800` + `add 0` = ticket bought within a week; nothing is written.
- `requires_world_admission`: true exactly on rows that write (`storage` without `read_only`).
- `effects.teleport_effect`: effect at the landing (1-255); `teleport_departure_effect`: the same effect where the player stood;
  `magic{position,effect}`: effect at a fixed tile; `failure_teleport_effect`: at the refusal landing; `player_speech`: orange monster-say;
  `achievement_at{track,minimum,maximum}` + `achievements`: grant when the counter reaches the value; `return_home`: land in the home temple.
- `failure_message` / `success_message`; `sources`: required, `crystal:201189f871d23597b82caf88fd611454a2ddefb8:<path>:<line>`.
- `reversible:false`, `passages:[]`, `offerings:[]` are required.

### A1 ore wagon with a ticket
Rows 50136-50159 and 50230-50233: `data-global/scripts/actions/kazordoon/ore_wagons.lua:3-32`, conditions 54-64.
```json
{"key": "oteryn:quest-callback/travel/ore-wagon-50136", "quest": "oteryn:quest.authored.kazordoon_ore_wagons", "trigger": "use", "selector": {"action": 50136}, "teleport": {"x": 32618, "y": 31899, "floor": -9}, "storage": [{"track": "oteryn:quest-progress/travel/rollercoaster", "minimum": 0, "maximum": 2147483646, "set": 1, "increment": true}], "track_initials": {"oteryn:quest-progress/travel/rollercoaster": 0}, "state_ops": [{"track": "oteryn:quest-progress/travel/wagon-ticket", "from": {"kind": "elapsed_less_than", "seconds": 604800}, "effect": {"kind": "add", "value": 0}}], "requires_world_admission": true, "return_on_failure": false, "failure_message": "Purchase a weekly ticket from Gewen, Lokur in the post office, The Lukosch brothers or from Brodrosch on the steamboat.", "effects": {"teleport_effect": 11, "teleport_departure_effect": true, "achievement_at": {"track": "oteryn:quest-progress/travel/rollercoaster", "minimum": 100, "maximum": 100}}, "achievements": ["oteryn:achievement/rollercoaster"], "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/actions/kazordoon/ore_wagons.lua:3"]}
```

### A2 Lost Cavern wagon, no ticket
Rows 50245-50254: `ore_wagons.lua:34-43`. The older `actions/other/ore_wagon.lua` (uid 1042-1051) covers the same cavern with effect 10: only if our map has the uids.
```json
{"key": "oteryn:quest-callback/travel/ore-wagon-50245", "quest": "oteryn:quest.authored.kazordoon_ore_wagons", "trigger": "use", "selector": {"action": 50245}, "teleport": {"x": 32526, "y": 31840, "floor": -9}, "storage": [{"track": "oteryn:quest-progress/travel/rollercoaster", "minimum": 0, "maximum": 2147483646, "set": 1, "increment": true}], "track_initials": {"oteryn:quest-progress/travel/rollercoaster": 0}, "requires_world_admission": true, "return_on_failure": false, "effects": {"teleport_effect": 11, "teleport_departure_effect": true, "achievement_at": {"track": "oteryn:quest-progress/travel/rollercoaster", "minimum": 100, "maximum": 100}}, "achievements": ["oteryn:achievement/rollercoaster"], "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/actions/kazordoon/ore_wagons.lua:34"]}
```

### A3 Vengoth castle
10 rows: `movements/teleport/vengoth_teleport.lua:2-11`. Effect 48 at the landing.
```json
{"key": "oteryn:quest-callback/travel/vengoth-50220", "quest": "oteryn:quest.authored.world_passages", "trigger": "step_in", "selector": {"action": 50220}, "teleport": {"x": 32943, "y": 31553, "floor": -1}, "storage": [], "return_on_failure": true, "effects": {"magic": {"position": {"x": 32943, "y": 31553, "floor": -1}, "effect": 48}}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/teleport/vengoth_teleport.lua:2"]}
```

### A4 Warzone 7-9 gate
4 rows: `actions/object/wz789_entrance.lua:2-5`. Also `actions/object/deathlings_entrance.lua`: (33584,31388,13)->(33584,31390,13), effect 11, no level (the other pair exists already).
```json
{"key": "oteryn:quest-callback/travel/wz789-32600-in", "quest": "oteryn:quest.authored.world_passages", "trigger": "step_in", "selector": {"position": {"x": 32600, "y": 31866, "floor": -9}, "ordinal": 0}, "teleport": {"x": 32600, "y": 31863, "floor": -9}, "minimum_level": 250, "storage": [], "return_on_failure": true, "failure_message": "You need level 250 to enter.", "effects": {"teleport_effect": 11}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/actions/object/wz789_entrance.lua:2"]}
```

### A5 elemental shrine entrance
52 rows: `movements/teleport/shrine_entrance.lua:2-62`; `set` = index of the town inside its element list (1 Carlin ... 13 Oramond). Destinations: ice (32192,31419,2), earth (32972,32227,7), fire (32911,32336,15), energy (33059,32716,5).
```json
{"key": "oteryn:quest-callback/travel/shrine-ice-carlin", "quest": "oteryn:quest.elemental_spheres_quest", "trigger": "step_in", "selector": {"position": {"x": 32356, "y": 31780, "floor": -9}}, "teleport": {"x": 32192, "y": 31419, "floor": -2}, "minimum_level": 30, "storage": [{"track": "oteryn:quest-progress/travel/shrine-entrance", "minimum": 0, "maximum": 13, "set": 1}], "track_initials": {"oteryn:quest-progress/travel/shrine-entrance": 0}, "requires_world_admission": true, "return_on_failure": true, "failure_message": "Only players of level 30 or higher may enter this portal.", "effects": {"failure_teleport_effect": 11}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/teleport/shrine_entrance.lua:3"]}
```

### A6 shrine exit to the stored town
13 flames x 13 towns: `movements/teleport/shrine_exit.lua:1-15` (towns) and `16-30` (flames). minimum = maximum = set = town index. All 14 rows of one flame must have the identical `selector`, copied from our placement (the native values in the example are not checked).
```json
{"key": "oteryn:quest-callback/travel/shrine-exit-ice-west-carlin", "quest": "oteryn:quest.elemental_spheres_quest", "trigger": "step_in", "selector": {"native": {"position": {"x": 32191, "y": 31419, "floor": -2}, "ordinal": 1, "appearance": 1949}}, "teleport": {"x": 32360, "y": 31781, "floor": -9}, "storage": [{"track": "oteryn:quest-progress/travel/shrine-entrance", "minimum": 1, "maximum": 1, "set": 1, "read_only": true}], "return_on_failure": true, "effects": {"teleport_effect": 11}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/teleport/shrine_exit.lua:2"], "track_initials": {"oteryn:quest-progress/travel/shrine-entrance": 0}}
```

### A7 shrine exit to the home temple
One row per flame (13): `shrine_exit.lua:44-46`.
```json
{"key": "oteryn:quest-callback/travel/shrine-exit-ice-west-home", "quest": "oteryn:quest.elemental_spheres_quest", "trigger": "step_in", "selector": {"native": {"position": {"x": 32191, "y": 31419, "floor": -2}, "ordinal": 1, "appearance": 1949}}, "storage": [{"track": "oteryn:quest-progress/travel/shrine-entrance", "minimum": 0, "maximum": 0, "set": 0, "read_only": true}], "return_on_failure": true, "effects": {"return_home": true, "teleport_effect": 11}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/teleport/shrine_exit.lua:44-46"], "track_initials": {"oteryn:quest-progress/travel/shrine-entrance": 0}}
```

### A8 Feyrist exit
4 rows: `actions/shrines/feyrist_exit.lua:2-5` with effects 46, 44, 12, 14.
```json
{"key": "oteryn:quest-callback/travel/feyrist-exit-24999", "quest": "oteryn:quest.authored.world_passages", "trigger": "use", "selector": {"action": 24999}, "teleport": {"x": 32972, "y": 32227, "floor": -7}, "storage": [], "return_on_failure": false, "effects": {"teleport_effect": 46}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/actions/shrines/feyrist_exit.lua:2"]}
```

### A9 Oramond passage
6 rows: `movements/oramond/oramond_teleport.lua:2-7` (effect 9). `movements/oramond/oramond_movements.lua:3-50`: same shape with effect 11 (donor shows it only at the departure). `movements/oramond/oramond_entrance.lua` (uid 50500, 50501) and `movements/oramond/teleport.lua` (uid 50510-50515, 50624, 50625): same shape, effect 9. USE rows (shape A8): `actions/oramond/elevator.lua`, `sewer_grate.lua`, `sewer_grate_teleport.lua`, `teleport_north.lua`, `teleport_west.lua` (one row per placed object, landing calculated from its tile).
```json
{"key": "oteryn:quest-callback/travel/oramond-36489", "quest": "oteryn:quest.authored.world_passages", "trigger": "step_in", "selector": {"action": 36489}, "teleport": {"x": 33559, "y": 31970, "floor": -12}, "storage": [], "return_on_failure": true, "effects": {"teleport_effect": 9, "teleport_departure_effect": true, "player_speech": "Slrrp!"}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/oramond/oramond_teleport.lua:2"]}
```

### A10 Seacrest dive
1 row: `movements/oramond/seacrest.lua:3-22`. A helmet row must not write state.
```json
{"key": "oteryn:quest-callback/travel/seacrest-1110", "quest": "oteryn:quest.authored.world_passages", "trigger": "step_in", "selector": {"unique": 1110}, "teleport": {"x": 33552, "y": 31775, "floor": -13}, "storage": [], "character_requirements": {"equipped_head_any_of": [5460, 11585, 13995]}, "return_on_failure": true, "failure_teleport": {"x": 33544, "y": 31861, "floor": -7}, "failure_message": "You must wear an underwater exploration helmet in order to dive.", "success_message": "You enter the seacrest ground.", "effects": {}, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/oramond/seacrest.lua:3-22"]}
```

### A11 Cobra Bastion rope hole
2 rows: `actions/object/rope_down.lua:3-22`, also Oskayaat (33014,32983,7)->(33014,32983,8). `quests/grave_danger/cobra_bastion/movements_access_storage.lua`: step on (33384,32627,7) sets access 1 (shape A5 without teleport and level).
```json
{"key": "oteryn:quest-callback/travel/cobra-bastion-down", "quest": "oteryn:quest.authored.world_passages", "trigger": "use", "selector": {"position": {"x": 33395, "y": 32651, "floor": -1}}, "teleport": {"x": 33394, "y": 32650, "floor": -2}, "storage": [], "return_on_failure": false, "reversible": false, "passages": [], "offerings": [], "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/actions/object/rope_down.lua:3-11"]}
```

## 2. Wagon ticket (NPC)

File: `content/quests/npc-callbacks/<name>.json`, same shape as `horse-station.json` there: a `tracks` entry for
`oteryn:quest-progress/travel/wagon-ticket` (`initial` 0, `min` 0, `max` 9223372036854775807, `writable` true, the wagon quest)
and per NPC one callback with `fee {"gold":250,"include_bank":true}` and
`state_ops [{"track":...,"from":{"kind":"elapsed_at_least","seconds":604800},"effect":{"kind":"set_now"}}]`.
Donor: `data-global/npc/gewen.lua:67-82`, `lokur.lua:73-90`, `brodrosch.lua:63-80`, `lukosch.lua:56-69`, also `dukosch.lua` and `pukosch.lua`.

## 3. Items and achievements

Item uses need no rows of their own (ids are in code). They need item profiles, same shape as the other `oteryn:item.tibia.i<ID>` profiles:
- 16097 (muck remover, 1536 of 9999 rolls; `data/scripts/actions/items/muck_remover.lua:4`) and 20182 (mended ring; `data-global/scripts/actions/other/string_of_mending.lua:3-22`).
  Until they exist that roll refuses the use and spends nothing.
- 12904, 21947 (dolls, `data/scripts/actions/items/dolls.lua`), 21323 (water pipe, `water_pipe.lua:3-8`): the item cannot be used before its profile exists.

Achievements the existing row field `effects.achievements` / reward `achievements` can grant, no code needed:
- `oteryn:achievement/rollercoaster`: `effects.achievement_at` on the wagon rows (A1).
- Final Strike, Death from Below, Gnomebane's Bane: `data-global/scripts/quests/bigfoot_burden/actions_rewards.lua:13,27,40`; the reward rows do not exist yet.
- Godslayer: `data-global/scripts/quests/wrath_of_the_emperor/actions_mission10_a_message_of_freedom_sceptre.lua:41`; add to the existing row in `content/quests/authored-world-callbacks.json`.
- Spectulation: `data-global/scripts/quests/the_secret_library_quest/liquid_death/movements_teleportTo.lua:3`; add to the existing row in `content/quests/world-callbacks.json`.
