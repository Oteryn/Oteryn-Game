# Content contract: unit `bosses` (Grave Danger x4, crackler room)

The Rust loads today's content unchanged. Every item below is content-lane work.
Positions use negative floors (donor z13 = -13). Donor values are Crystal `head`.
Each JSON block is the complete `effects.encounter` of one callback; the same JSON is parsed and
validated by `boss_phase_tests` in `world_callbacks/effects.rs`.

## A. Grave Danger levers

File: `content/quests/questpc7-world-callbacks.json`, four new `callbacks[]` entries.
The keys must be exactly these (Rust maps each key to the 20 h boss cooldown):
`oteryn:quest-callback/questpc7-grave-krule-lever`, `...-grave-osam-lever`,
`...-grave-azaram-lever`, `...-grave-scarlett-lever`.
Copy every other top-level field from `...questpc7-grave-zelos-lever`
(`trigger:"use"`, `lever:[8911,8912]`, `reversible:true`, empty/null rest, own `sources`).
`selector.position` (verify the lever item against the map): Krule 33454,31493,-13;
Osam 33515,31444,-13; Azaram 33421,31493,-13; Scarlett 33395,32660,-6.

Common fields: `exit` outside the room, `limit_ms` 1..3600000, `after_kill_ms` 0..limit_ms,
`players` 1..5, exactly one monster (the boss), `fight` = exactly one of the four below.

### Duke Krule
`first_cycle_ms` 0..60000, `cycle_ms` 1000..600000, `active_ms` 1..cycle_ms, `pulse_ms`
1..active_ms, `pulses` 1..8, `radius_squared` 1..65535, `min_damage` 1..max_damage, `max_damage`
..100000, `fire_look`, `water_look` 1..65535.
```json
{"minimum_level":250,"players":[{"from":{"x":33455,"y":31493,"floor":-13},"to":{"x":33455,
"y":31464,"floor":-13}},{"from":{"x":33456,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,
"floor":-13}},{"from":{"x":33457,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}},
{"from":{"x":33458,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}},
{"from":{"x":33459,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.duke_krule","position":{"x":33456,"y":31473,
"floor":-13}}],"room_min":{"x":33447,"y":31464,"floor":-13},"room_max":{"x":33464,"y":31481,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":32347,"y":32167,"floor":-12},
"limit_ms":1200000,"after_kill_ms":60000,"fight":{"duke_krule":{"first_cycle_ms":3000,
"cycle_ms":16000,"active_ms":6000,"pulse_ms":2000,"pulses":3,"radius_squared":10,
"min_damage":1100,"max_damage":2000,"fire_look":49,"water_look":286}}}}}
```

### Earl Osam
`center` in room, `channel_creature`, `sphere_creature` (both differ from the boss), `spheres` 1..8
distinct in room and not the centre, `threshold_percent` 1..99, `step_ms` 100..60000,
`sphere_heal` 1..10000000, `return_after_ms` 0..60000, `scatter_radius` 3..8.
`channeling_earl_osam` maximum health must be >= `earl_osam` (both 300000 in the donor).
```json
{"minimum_level":250,"players":[{"from":{"x":33516,"y":31444,"floor":-13},"to":{"x":33488,
"y":31430,"floor":-13}},{"from":{"x":33517,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,
"floor":-13}},{"from":{"x":33518,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}},
{"from":{"x":33519,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}},
{"from":{"x":33520,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.earl_osam","position":{"x":33488,"y":31441,
"floor":-13}}],"room_min":{"x":33479,"y":31429,"floor":-13},"room_max":{"x":33497,"y":31446,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":33261,"y":31986,"floor":-8},
"limit_ms":1200000,"after_kill_ms":60000,"fight":{"earl_osam":{"center":{"x":33488,"y":31438,
"floor":-13},"channel_creature":"oteryn:creature.channeling_earl_osam",
"sphere_creature":"oteryn:creature.magical_sphere","spheres":[{"x":33480,"y":31438,"floor":-13},
{"x":33488,"y":31430,"floor":-13},{"x":33496,"y":31438,"floor":-13},{"x":33488,"y":31446,
"floor":-13}],"threshold_percent":15,"step_ms":4000,"sphere_heal":80000,"return_after_ms":3000,
"scatter_radius":4}}}}}
```

### Lord Azaram
`soul_creature`, `splinter_creature`, `splinters` 1..8 distinct in room, `threshold_percent` 1..99,
`soul_health_percent` 1..99 (of the soul profile's maximum), `absorbs` 1..splinter count,
`return_after_ms` 0..60000. The cleansed splinter item 31160 is shown by Rust.
```json
{"minimum_level":250,"players":[{"from":{"x":33422,"y":31493,"floor":-13},"to":{"x":33423,
"y":31465,"floor":-13}},{"from":{"x":33423,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,
"floor":-13}},{"from":{"x":33424,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}},
{"from":{"x":33425,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}},
{"from":{"x":33426,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.lord_azaram","position":{"x":33424,"y":31473,
"floor":-13}}],"room_min":{"x":33416,"y":31463,"floor":-13},"room_max":{"x":33432,"y":31481,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":32192,"y":31819,"floor":-8},
"limit_ms":1200000,"after_kill_ms":60000,
"fight":{"lord_azaram":{"soul_creature":"oteryn:creature.azaram_s_soul",
"splinter_creature":"oteryn:creature.tainted_soul_splinter","splinters":[{"x":33422,"y":31470,
"floor":-13},{"x":33427,"y":31470,"floor":-13},{"x":33422,"y":31476,"floor":-13},{"x":33427,
"y":31476,"floor":-13}],"threshold_percent":20,"soul_health_percent":30,"absorbs":3,
"return_after_ms":500}}}}}
```

### Scarlett Etzel
`armor` in room, `armor_item` >0, `window_ms` 100..60000, `armor_cooldown_ms` window_ms..600000,
`shuffle_after_ms` 100..600000, `squares_min` (north-west mirror), `square_size` 2..8, `squares`
1..4 (the far corner must be in room), `mirrors` 4 distinct ids in turning order (also TL, TR, BR,
BL of a solved square), `reduction_percent` 1..100, `lock_ms` 100..60000, `burst_health_percent`
1..99, `blast_damage` 1..100000. `minimum_level` is 0 (the donor sets none).
```json
{"minimum_level":0,"players":[{"from":{"x":33395,"y":32661,"floor":-6},"to":{"x":33396,
"y":32651,"floor":-6}},{"from":{"x":33394,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,
"floor":-6}},{"from":{"x":33396,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}},
{"from":{"x":33395,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}},
{"from":{"x":33395,"y":32663,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}}],
"monsters":[{"creature":"oteryn:creature.scarlett_etzel","position":{"x":33396,"y":32643,
"floor":-6}}],"room_min":{"x":33385,"y":32638,"floor":-6},"room_max":{"x":33406,"y":32660,
"floor":-6},"phase":{"grave_danger":{"exit":{"x":33395,"y":32665,"floor":-6},"limit_ms":1200000,
"after_kill_ms":60000,"fight":{"scarlett_etzel":{"armor":{"x":33398,"y":32640,"floor":-6},
"armor_item":31482,"armor_cooldown_ms":20000,"window_ms":2000,"shuffle_after_ms":10000,
"squares_min":{"x":33390,"y":32642,"floor":-6},"square_size":4,"squares":3,"mirrors":[31474,
31475,31476,31477],"reduction_percent":99,"lock_ms":4000,"burst_health_percent":25,
"blast_damage":7500}}}}}
```

Required with it:
- `scarlett_etzel` has 100 % resistance to every damage type in our content; set all to 0 (donor
  `elements` are all 0), or she cannot be damaged.
- The 16 mirrors (31474..31477 at x 33390/33394/33398/33402, y 32642/32646/32650/32654) and the
  chestplate 31482 at 33398,32640,-6 must be on the map, and 31474..31477 must be transformable
  appearances of the bundle.
- `...questpc7-grave-reward` (use, 33398,32640,-6, 31482) stays: a fight participant's use goes to
  the fight while she lives, every other use goes to the reward.
- `...questpc7-grave-scarlett-passage` (step_in 33395,32646,-6 -> 33398,32639,-6) stays; it leads
  into the lever's room, so check it against the donor when the lever replaces the guardian.

Remove with the levers, in the same change: in `content/quests/questpc7-death-objectives.json`
only the `guardian` member of the `duke_krule`, `earl_osam`, `lord_azaram` and `scarlett_etzel`
objectives (keep the objectives: they give kill credit), and any other spawn of these four bosses.

## B. Crackler room

1. A callback in `content/quests/questpc7-world-callbacks.json` (or another loaded world-callback
   file), any unused key, quest `oteryn:quest.heart_of_destruction_quest`, `trigger:"use"`,
   `lever:[8911,8912]`. Selector position: the map lever with Crystal action id 14326 (find on the
   map; it is not in the donor script).
```json
{"minimum_level":0,"players":[{"from":{"x":32079,"y":31313,"floor":-13},"to":{"x":32219,
"y":31325,"floor":-14}},{"from":{"x":32079,"y":31314,"floor":-13},"to":{"x":32219,"y":31325,
"floor":-14}},{"from":{"x":32079,"y":31315,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}},
{"from":{"x":32079,"y":31316,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}},
{"from":{"x":32079,"y":31317,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}}],
"monsters":[{"creature":"oteryn:creature.crackler","position":{"x":32200,"y":31322,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32202,"y":31327,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32199,"y":31330,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32201,"y":31334,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32207,"y":31335,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32211,"y":31334,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32215,"y":31332,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32208,"y":31327,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32207,"y":31323,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32213,"y":31323,
"floor":-14}}],"room_min":{"x":32192,"y":31311,"floor":-14},"room_max":{"x":32225,"y":31343,
"floor":-14},"phase":{"crackler_vortex":{"exit":{"x":32078,"y":31320,"floor":-13},
"limit_ms":900000,"minimum_players":4,"rotation_ms":10000,"pad_sets":[[{"x":32197,"y":31322,
"floor":-14},{"x":32202,"y":31328,"floor":-14},{"x":32208,"y":31324,"floor":-14},{"x":32210,
"y":31334,"floor":-14}],[{"x":32202,"y":31325,"floor":-14},{"x":32201,"y":31334,"floor":-14},
{"x":32215,"y":31332,"floor":-14},{"x":32208,"y":31320,"floor":-14}],[{"x":32199,"y":31329,
"floor":-14},{"x":32207,"y":31335,"floor":-14},{"x":32208,"y":31327,"floor":-14},{"x":32213,
"y":31322,"floor":-14}],[{"x":32203,"y":31319,"floor":-14},{"x":32205,"y":31325,"floor":-14},
{"x":32212,"y":31330,"floor":-14},{"x":32219,"y":31328,"floor":-14}]],"pad_active_item":23471,
"pad_idle_item":23051,"polarized_creature":"oteryn:creature.depolarized_crackler","kills":10,
"transition":"oteryn:quest-transition/heart-destruction/crackler-charges"}}}
```

   `exit` outside room, `limit_ms` 1..3600000, `minimum_players` 1..station count, `rotation_ms`
   1000..60000, `pad_sets` 1..8 sets of 1..8 distinct in-room tiles in activation order,
   `pad_active_item` / `pad_idle_item` >0 and different (the ground of the active set / of the
   others; both must be transformable appearances of the bundle and the pads must show
   `pad_idle_item` on the map), `polarized_creature` differs from the monsters (all one creature),
   `kills` 1..monster count, `transition` = key of the rule below. The lever's refusal text always
   says 4 players.

2. `content/quests/native-death-bindings/quest-batch3-c-heart_of_destruction.json`, new rule
   (and add track `oteryn:quest-progress/storage/14322` initial 0, min 0, max 1 to its `tracks`
   if absent):
```json
{"creature":"oteryn:creature.depolarized_crackler","define_transition":true,
 "effects":[{"default":0,"from":{"kind":"lt","value":1},"set":1,"track":"oteryn:quest-progress/storage/14322"}],
 "room":[32192,31311,32225,31343,-14],
 "sources":["crystal:...:data-global/scripts/quests/heart_of_destruction/creaturescripts_depolarized_death.lua"],
 "transition":"oteryn:quest-transition/heart-destruction/crackler-charges"}
```
   Add this rule only together with the callback: without the room phase the rule would credit
   on any one depolarized death.
3. Remove any other crackler / depolarized crackler spawn inside the room bounds.
