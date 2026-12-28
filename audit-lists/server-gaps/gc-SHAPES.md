# Content shapes (lane gc). Crystal pin 201189f871d23597b82caf88fd611454a2ddefb8

1. content/quests/world-callbacks.json, row `oteryn:quest-callback/hellgate-bridge`, `effects.eject_players.creatures`
   bool, default false (new field, slice 3). Row: `"eject_players": {"minimum":{"x":32627,"y":31699,"floor":-10},
   "maximum":{"x":32629,"y":31699,"floor":-10},"destination":{"x":32630,"y":31699,"floor":-10},"creatures":true}`
   (data-global/scripts/actions/quests/hellgate/actions_hellgate_lever.lua:1-34).
2. content/quests/mechanic-tables/<any>.json, existing `quest_script`, `on.reward` = key of a TALK row (works since slice 6):
   {"kind":"quest_script","key":"oteryn:quest-script/dark-trails/seance",
    "on":{"reward":"oteryn:quest-reward/dark-trails-barnabas-seance"},
    "then":[{"do":[{"move":{"to":{"position":{"x":33467,"y":32048,"floor":-8}},"effect":12}}]}],
    "sources":["crystal:<pin>:data-global/npc/barnabas_dee.lua:116-121"]}
   Check the client id of CONST_ME_ENERGYHIT against the effect ids of the other rows. The PG journey
   `dark_trails_journey` has no World bundle: give it one, or the talk is refused there after this row lands.

## 3. Shame of the arena portal (slice 7)
File `content/encounters/arenas/svargrond-access.json`, optional object `surrender`: `look` u16 (above 0), `look_for_ms` u32 (above 0), `say` text (1..255 bytes). Absent = the values below, so today's file stays valid.
Row: `"surrender": {"look": 111, "look_for_ms": 120000, "say": "Coward!"}` (Crystal movements_arena_pit.lua:1-3,20).

## 4. Ratmiral's fire wave and the water that weakens it (slice 8)
File `content/quests/mechanic-tables/<new>.json`, action `wave` of a `quest_script`: `creature` key, `area` box, `widths` 1..14 odd numbers (each up to 29, nearest tile first), optional `effect` 1..255, `harm` {element, minimum, maximum, effect?}, optional `text` (255 bytes), optional `guard` {`lock` player-lock name, `uses` u16 above 0, `harm`, `text`?}. No old row changes.
Rows (Crystal ratmiral_fire_wave.lua:5-16,38-58; ratmiral_blackwhiskers.lua attacks "ratmiral fire wave" interval 2000 chance 35):
`{"kind":"quest_script","key":"oteryn:quest-script/pirates-tail/ratmiral-wave","on":{"every":{"every_ms":2000,"near":AREA}},"then":[{"only_if":[{"roll":{"from":1,"to":35,"of":100}}],"do":[{"wave":{"creature":"oteryn:creature.ratmiral_blackwhiskers","area":AREA,"widths":[1,3,3,3,5,5,5],"effect":37,"harm":{"element":"fire","minimum":1000,"maximum":1500,"effect":7},"text":"You are hit by the full power of the ratmirals flaming attack!","guard":{"lock":"ratmiral-water","uses":6,"harm":{"element":"fire","minimum":500,"maximum":1000,"effect":7},"text":"Your wetness spares you of most of the ratmirals flaming attack!"}}}]}],"sources":[..]}` with AREA = 33898,31344,-14 .. 33914,31358,-14 (check effect numbers for CONST_ME_FIREATTACK / FIREAREA against the effect list).
Refill (creaturescripts_blue_shield.lua:14-41): a `use` callback row on item 26100 at 33903,31345,-14 plus a script `on.callback` with require `{"check":{"unlocked":{"lock":"ratmiral-water","scope":"player"}},"message":"You must use your water supply before taking more."}` and then `{"lock":{"lock":"ratmiral-water","scope":"player","for_ms":86400000}}`, effect LOSEENERGY on_player, message "A high rankning crewmember is nearby and won't let you!".

# Batch 1
## 5. Craft feedback (a75363db)
File `content/craft/conversion-feedback.json`: the object of today, or a list of objects `{recipe, effect 1..=255, message? (not blank; without it the success text of the recipe)}`; one row for each recipe.
Row (Crystal the_tainted_soul/actions_star_herb.lua:9-13): `{"recipe":"oteryn:item-conversion.tainted-souls-antler-talisman","effect":15,"message":"You entwine the antler with fresh star herb."}`
## 6. Hive objects of the map (bcd0fa16)
File `content/quests/shared-progress/*.json`, field `objects` on a Hive task row done with a tool (not Kollos, not Deeplings): `others` list of [x,y,floor] with at most 63 places (floor -15..=7, no repeats), `spent` appearance (not 0, not the fresh one), `reset_ms` 1..=3600000. `position` is the first object and `appearance` the fresh one; the server then shows no object of its own there.
Example: `"position":[X,Y,F],"appearance":14064,"objects":{"others":[[X2,Y2,F]],"spent":14065,"reset_ms":60000}`. Fresh/spent: monolith 14074/14075, pore 14064/14065, antenna 13295/13296.
More than 8 places add a transition for each further group of 8: the definition hash changes and unfinished quests are refused. Up to 8 places keep it.
The spent appearance must be in the base palette or in the movement appearances document, else the use is refused.
## 7. Share of the current life (a15aa31e)
Field `effects.vitals` of a world callback: `{"harm_current":{"element":"death","percent":1..=99,"effect":1..=255 optional}}`. Rounded down, past every protection, never the last point. `harm` and `refill` are unchanged.
