# Quest puzzle rows for the content session

Code: commits 141 to 143 on 16889dba55723bd76e8670166a0ab846f4f9371b. Verdict per donor script: quest-puzzles.md in this directory.
Donor paths are below data-global/scripts/quests/ at ref `pin`. A donor z = 11 is written `"floor": -11`.
New callback rows: `content/quests/world-callbacks/r4_<name>.json` = `{"schema": 1, "callbacks": [ ... ]}`.
Hazard rows: `content/quests/mechanic-tables/r4_<name>.json` = `{"schema": 1, "rows": [ ... ]}`.
Files named `r4_*.json` in these two directories load by themselves. No file means no rows. A wrong row refuses boot.
`...` in an example stands for the ordinary callback fields (selector, lever, passages, storage, offerings, sources).

## 1. `effects.chance_band`: one of several drawn outcomes (use rows)

    {"key": "oteryn:quest-callback/ancient-tombs/oasis-hat-wrong", "trigger": "use", ...,
     "effects": {"chance_band": {"from": 2, "to": 3, "of": 3},
       "vitals": {"harm": {"element": "physical", "minimum": 200, "maximum": 200, "effect": 3}}}}

- `of`: size of the draw, 2 to 100. `from`, `to`: this row runs when the draw 1..of falls in the band.
- Rows of one object use the same `of` and bands that do not overlap. A draw that no row covers does nothing.
- The draw belongs to the command: a repeated command draws the same value. Not together with `random_outcome`.
- At most 8 rows for one object, storage phases included.

Copy from: the_ancient_tombs/actions_oasis_lever_door.lua:17-47 (aid 12107, three hats: 1 of 3 opens the door 1662 to 1663 at 33122,32765,14 and shows the carrot 3595; the other two cost 200);
ferumbras_ascension/actions_color_levers.lua (aids 54381-54385, 1 of 4 each); the_dream_courts/actions_sacrophagus_use.lua (30 %: of 10, 1..3); the_dream_courts/actions_golden_axe.lua (1 of 10); shadows_of_yalahar_quest/movements_mission05.lua (1 of 6; a step script, so author it as rows of its charge object or leave the draw out).

## 2. `effects.vitals`: a used object hurts or heals its user (use rows)

    "effects": {"vitals": {"refill": true}}
    "effects": {"vitals": {"harm": {"element": "physical", "minimum": 10, "maximum": 30, "effect": 3}}}

- `refill`: only `true`; life and mana become full.
- `harm.element`: physical, fire, earth, energy, ice, holy, death. `minimum`, `maximum`: 1 to 100000, drawn. `effect`: magic effect on the player, 1 to 255, may be left out.
- It runs once, after the row committed. Not with `reversible`, `encounter`, `party_transfer` or `scene`.

Copy from: the_pits_of_inferno_quest/actions_fountain.lua (aid 8815 at 32805,32319,11 and three more: refill, once by storage, achievement Fountain of Life);
barbarian horn 7174 (10-30 physical, effect 3); ruins instruments aid 12106 (wrong one: 20 physical, effect 35, storage back to 0; order 3255, 3261, 3258, 3260, 3257 through `storage_branch`).

## 3. `step_hazard`: a tile that hurts whoever steps on it (mechanic table)

    {"kind": "step_hazard", "key": "oteryn:step-hazard/pits-of-inferno/sorcerer-1200",
     "positions": [{"x": 32830, "y": 32345, "floor": -11}],
     "harm": {"element": "physical", "minimum": 1200, "maximum": 1200, "effect": 37},
     "vocation": {"vocation": "sorcerer", "harm": {"element": "fire", "minimum": 300, "maximum": 300, "effect": 16}},
     "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_pits_of_inferno_quest/movements_fire_tile.lua:1-60"]}
    {"kind": "step_hazard", "key": "oteryn:step-hazard/demon-oak/roots", "appearance": 918, "one_in": 24,
     "harm": {"element": "earth", "minimum": 270, "maximum": 310, "effect": 51}, "sources": ["..."]}

- `key`: unique, starts with `oteryn:step-hazard/`. `sources`: at least one.
- `appearance`: the tile must show this object or ground. `positions`: only these tiles, up to 512 in a row. At least one of the two; without `positions` it hurts everywhere on the map.
- `harm`: as in section 2. `vocation`: optional other harm for one base vocation (sorcerer, druid, paladin, knight, monk; the promoted one counts as its base).
- `one_in`: 1 step in this many hurts, 1 to 255, default 1.

Copy from: the_pits_of_inferno_quest/movements_fire_tile.lua (aids 2040-2069, positions in the donor startup table; six amounts 300, 600, 1200, 2400, 3600, 7200; own vocation 300 fire effect 16; others fire when the amount is 300, else physical, effect 37);
dangerous_depth/movements_lava_damage.lua (22675: 500 fire, effect 16); demon_oak/movements_area_damage.lua (918: 1 in 24, 270-310 earth, effect 51).
Please add `step_hazard` to the kinds in content/quests/mechanic-tables/README.md (optional kind).

## 4. `effects.endurance` and `effects.requires_endurance`: stay in a room for a time

    {"key": "oteryn:quest-callback/cults-of-tibia/tar-enter", "trigger": "step_in", ...,
     "step_requirements": {"previous_positions": [{"x": 32748, "y": 31488, "floor": -8}]},
     "success_message": "...",
     "effects": {"endurance": {"trial": "cults-of-tibia/tar",
       "areas": [{"minimum": {"x": 32737, "y": 31489, "floor": -8}, "maximum": {"x": 32761, "y": 31512, "floor": -8}}],
       "seconds": 90, "effect": 16,
       "messages": [{"at_seconds": 30, "text": "..."}, {"at_seconds": 60, "text": "..."}, {"at_seconds": 90, "text": "..."}]}}}
    {"key": "oteryn:quest-callback/cults-of-tibia/tar-first", "trigger": "step_in", ...,
     "storage": [{"track": "oteryn:quest-progress/quest/u11_40/cults_of_tibia/barkless/tar", "minimum": 0, "maximum": 1, "set": 2}],
     "effects": {"requires_endurance": "cults-of-tibia/tar"}}

- `trial`: lower case letters, digits, `-`, `_`, `/`, up to 64. `areas`: 1 to 4 boxes, both corners included, one floor each.
- `seconds`: 2 to 600, even. One beat every 2 seconds; the first beat falls on the entry and counts 2.
- `effect`: magic effect of every beat, optional. `messages`: up to 8, rising even `at_seconds` up to `seconds`; a message may carry its own `effect` for its beat.
- Leaving the areas before the end starts over. A passed trial holds until the player logs out.
- `requires_endurance`: on a step_in or use row that writes storage. The row that starts the trial must exist.
- The 60-second window for the second tile is a `state_ops` time with `elapsed_less_than` (example: spike-objectives.json).

Copy from: cults_of_tibia/movements_tar.lua:4-128 (tar aid 5531, texts there; sulphur aid 5530: enter 32693,31479 from 32693,31478, area 32647,31479 to 32710,31519, first tile 32680,31485, second 32664,31504, effect 8);
cults_of_tibia/movements_ice.lua (aid 5532: enter 32706-32710,31440 from y 31441, areas 32677,31393 to 32722,31440 and 32696,31429 to 32728,31435, first tile 32698,31405, 120 s, effect 53);
bigfoot_burden/movements_task_ear.lua:1-50: area one tile 32767,31771,10, 30 s, eight messages at 2, 6, 10, 14, 18, 22, 26, 30 with their effects (2, none, 3, none, none, 32, none, 4), no beat effect; the quest line 10 to 11 goes on `requires_endurance` step rows of the tiles beside the chair.

## 5. `effects.target_range` and `effects.target_hit`: a shooting lane

    {"key": "oteryn:quest-callback/bigfoot/lane-1", "trigger": "step_in", ... selector 32751,31789,-10 ...,
     "effects": {"target_range": {"position": {"x": 32751, "y": 31784, "floor": -10}, "every_seconds": 4}}}
    {"key": "oteryn:quest-callback/bigfoot/hit-1", "trigger": "use", ... selector of the cannon 15709 of this lane ...,
     "storage": [{"track": "oteryn:quest-progress/quest/u9_60/bigfoots_burden/shooting", "minimum": 0, "maximum": 0, "set": 1}],
     "effects": {"target_hit": {"position": {"x": 32751, "y": 31784, "floor": -10}, "appearance": 15710}}}

- `target_range.position`: tile of the target; `every_seconds`: 1 to 60, a new target 15710 or 15711 each time while the player stands on the lane tile. The lane row needs `selector.position`.
- `target_hit`: the row runs only while this target is up in the user's own lane, and takes it down. `appearance`: 15710 (target dummy) or 15711 (innocent target). The row must write storage.
- Both rows of a cannon may share the object: different targets never clash.

Copy from: bigfoot_burden/movements_task_shooting.lua:27-31 (lanes x 32751, 32753, 32755, y 31789, target 5 tiles north; needs quest line 13, else back) and actions_shooting.lua:1-41 (dummy: +1, the fifth sets quest line 14, "Hit!"; innocent: count 0, "You've hit the wrong target and have to start all over!"; effect 37 on the target).

## 6. Escort, one more row in an existing file

content/quests/world-callbacks/dangerous-depths-escort.json takes a third row for the captured dwarf (dangerous_depth/movements_lost_exiles.lua: aid 57231 at 33773,32249,14 and its second tile, cap 3, radius 5, effect 3, notice "Your escort has end."). Our test no longer counts the rows.

## 7. CONTENT ONLY steps that open or finish a quest first

Every line `CONTENT ONLY` of quest-puzzles.md is a row to author; donor id and position stand there. Existing kinds that fit:

- Bigfoot's Burden recruit line, blocked at quest line 8: x-ray (movements_task_x_ray.lua, `condition` outfit 33 for 2 s, tiles y 31763 set 10), ear and shooting (sections 4, 5), endurance aids 7816-7818 (entry and exit teleports; pushes with `chance_band` are use only, so leave the pushes out), melody (four crystals, `storage_branch` over seven tones), then spores, stones, golems, pig, extractor, mouthpiece.
- Cults of Tibia: sections 4; exits x 32736 (tar) and 32717 (sulphur) as step_in rows with return.
- Dangerous Depths: warzone entrances aid 57230: 33829,32128,14 to 33367,32307,15; 33777,32192,14 to 33208,32119,15; 33827,32172,14 to 33534,32184,15; 8 h with `state_ops` `elapsed_less_than` 28800. Chest uid 57234.
- Pits of Inferno: throne lever uid 50106 (ground 410 and 21477), maze stone aid 50160, stone lever uid 3300, walls uids 2025-2028, oil lever uid 1037 (oil 2886 subtype 7, bridge 622 to 5770 for 10 min), drawbridge aid 4002, trap aid 7799, second trap uid 3303, bazir mirror and tiles, tile teleports from aid 28810.
- Ferumbras Ascension: habitat levers and tiles, flower puzzle, three gems, bone flute wall, statue, the four levers.
- Kilmaresh: masks uids 40033 at 33841,31682,3; 40034 at 33780,31664,7; 40035 at 33793,31553,8; statues uids 40036-40040 with item 31414.
- Dream Courts, Secret Library, Yalahar, Forgotten Knowledge, Wrath of the Emperor, Targuna, Ice Islands, Shattered Isles, Banshees: as listed there.
- Purified soul 22698 and time waster 23729: `RewardCallback` rows with `carried_item`, `creature_target` and `capture_creature` in content/quests/npc-callbacks/ (example: gravedigger-of-drefia.json).
- Kill counts (quara leaders, husky, lion order, targuna): content/quests/kill-counters rows.
