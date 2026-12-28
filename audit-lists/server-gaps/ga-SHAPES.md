# ga: JSON shapes (every field optional unless said; today's content loads unchanged)
Texts: 1 to 255 characters unless said, no control characters. Code that reads each file is in the named slice.

1. P1 — Towncryer (`towncryer.json`) and World Board (`world-board.json`): `"changes": {"<key>": "<text>"}`, text at most 1020 bytes, no braces.
   Keys: fury_gates; seasonal keys; down_the_drain fire_from_the_earth grimvale nomads oriental_trader river_runs_deep spirit_grounds stampede swamp_fever thawing their_masters_voice twisted_waters; nightmare_isle/<variant>; encounter and recipe keys (spider_nest). `thawing` is refused in the Towncryer's `changes` (it has its own field).
   Example (Crystal data-global towncryer.lua:35-40): `"oriental_trader": "Hear ye! Hear ye! What a lucky and beautiful day! Visit Carlin, Ankrahmun, or Liberty Bay. Yasir, the oriental trader might be there. Gather your creature products, for this chance is rare."`
2. P3 — raid catalogue.json: `"schedule": {"kind":"save_interval","interval_ms":14400000,"window":{...as other seasonal rows...}}`; interval_ms >= 60000. It fires at the save that opens the World inside the window and then once in each interval from that save.
3. P5 — quest World callback, inside `effects` (content/quests/world-callbacks/*.json):
   `"ambush": [{"position": {"x":32397,"y":31048,"floor":-7}, "creatures": ["oteryn:creature.chakoya_toolshaper","oteryn:creature.chakoya_tribewarden","oteryn:creature.chakoya_windcaller"], "effect": 11}]`
   `effect` optional and not 0; 1..8 different places on the floor of the used object and within 16 tiles of it; 1..8 creatures each (one is drawn). Only for a personal, durable, non-reversible player `use` with a fixed position and `requires_world_admission`; an item on target must use `selected_instance`; not together with `effects.encounter`. (Crystal register_actions.lua:721-752)
4. P6 — content/interactions/terrain-use.json `"gobble": {"gobbled": T, "qualified": T, "wave_called": T}` (all three required inside; at most 1020 bytes).
   Crystal lib/quests/their_masters_voice.lua:124-146: "The slime gobbler gobbles large chunks of the slime fungus with great satisfaction." / "You gobbled enough slime to get a good grip on this dungeon's slippery floor." / "COME! My servants! RISE!"
5. P7 — content/encounters/world-changes/cake-actions.json
   `"isle_achievement": "oteryn:achievement/cake_conqueror"` (movements_cake_base_isle.lua:11-13)
   `"errand": {"armed":"You feel ready to head to the next extraction machine.","armed_shout":"SPLASH!","visited":"{city} machine visited. Head back to the Cake Base isle.","visited_shout":"SWOOSH!","unarmed":"Go step on the Cake Base at the isle first.","repeated":"You already visited this machine for Brutus' errand.","effect":52}` (movements_cake_base_isle.lua:25-31, movements_extraction_spot.lua:51-75; all seven required inside)
6. P8 — same file, `"news"` (all required inside; texts at most 900 bytes; golem_step, bite_step, bite_goal > 0; progress_every_ms >= 60000):
```json
"news": {
  "golems": "A Piece of Cake: {golems}/200 Cake Golems extracted!", "golem_step": 20,
  "progress": "A Piece of Cake progress: {substances}/200 substances, {golems}/200 golems lured.", "progress_every_ms": 600000,
  "bridge": "The bridge to the Cake Keep Isle has been built! The tower of cake awaits - go take a bite!",
  "window": [
    "A new 30-minute eating window has started (round {round}/4)! Eat away at the ground floor - if you succeed, the first layer will crumble away! Bite goal: 1116 bites.",
    "A new 30-minute eating window has started (round {round}/4)! Eat away at the ground floor - if you succeed, the second layer will crumble away! Bite goal: 1116 bites.",
    "A new 30-minute eating window has started (round {round}/4)! Eat away at the ground floor - if you succeed, the third layer will crumble away! Bite goal: 1116 bites.",
    "A new 30-minute eating window has started (round {round}/4)! Eat away at the ground floor - if you succeed, the last layer will crumble away! Bite goal: 1116 bites."],
  "bites": "A Piece of Cake: layer progress {bites}/1116!", "bite_step": 100, "bite_goal": 1116,
  "time_up": "Time's up! Only {bites}/1116 bites were taken. The cake pieces grow back on the ground floor - try again!",
  "eaten": ["One layer of the cake tower has been eaten!","Two layer of the cake tower has been eaten!","Three layer of the cake tower has been eaten!",
    "All layers of the cake tower have been eaten! You can now step where the cake was and start extracting your mark at each city's machine."],
  "bonus": "The whole cake is gone! As thanks, the world gains +25% health/mana regeneration and premium accounts +50% experience for the next 7 days.",
  "ended": "The World Quest has ended for this year - the bridge to the Cake Keep Isle crumbles away, and Brutus The Baker departs. See you next year!"
}
```
   Crystal: a_piece_of_cake_config.lua:352,363-371,463,483; movements_extraction_spot.lua:42-44; globalevents_stage_check.lua; actions_cake_bite.lua:59-62; globalevents_cake_eating_window.lua.

## Batch 1

All fields are optional; today's content loads unchanged.

1. World-callback wave (`effects` wave of a quest callback), `cries`: `{at:{x,y,floor}, lines:[1..16 texts, each up to 255 bytes], blow:text?}`. One random line at a cut. Example: at (32716,32349,-7), "CURSE YOU!", blow "-krrrrak-" (actions_demon_oak.lua:4-13,122-124).
2. Same wave, entrance only, `lure`: `{at, lines, every_ms: 1000..=3600000}`. Example: 15000 (globalevents_demon_oak_voices.lua:6-14).
3. `effects.scene.idle_turn: bool`, only with `ground_move`, a lever and `reversible:false`. The lever turns even if the scene does not match (actions_power_switch.lua:9-14).
4. content/encounters/bosses/death-achievements.json `listed`: `[{creature, achievements:[1..8 keys]}]`; not one of the three wired bosses. Example: Bibby Bloodbath, achievement 297.
5. content/encounters/world-changes/rotating-passages.json, passage `premium_message`: text of 1..255 bytes; default "This entrance requires Premium.".
