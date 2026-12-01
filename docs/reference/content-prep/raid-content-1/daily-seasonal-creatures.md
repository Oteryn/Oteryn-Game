# Daily seasonal raid creature bindings

Crystal `201189f871d23597b82caf88fd611454a2ddefb8` has `data-global/monster/event_creatures/grynch_clan_goblin.lua:1`. The existing canonical Grynch Clan Goblin is used unchanged. Neither the 168-file pinned Crystal raid capture nor the Crystal and Canary raid trees contain a Grynch or Undead Jester wave definition. The city anchors, announcements, wave choices and analogous donor values for those records are in [daily-seasonal-raids.json](daily-seasonal-raids.json).

Crystal's `data-global/scripts/spells/monster/undead_jester_summon.lua` and `undead_jester_paralyze.lua` are loose spell definitions. The Crystal tree and Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` contain no Undead Jester monster registration. The fallback creature is the retained [Undead Jester source profile](../prey-content-1/creature-source-profiles/undead_jester.json), from Forgotten Server `098641981400f8ff89959f427f0e8718d9dd22e2`, `data/monster/monsters/undead_jester.xml`. The producer checks the capture's digest and stages its definitions through the existing Creature mapper.

| Native values | Evidence |
| --- | --- |
| Name, description, experience, blood residue and hit points | `undead_jester.xml:2–3`. Crystal `data/items/items.xml:6192` identifies pool 2886. |
| Speed 112, mitigation 0.2%, 10 charm points, pushable, poison traversal | TibiaWiki [Undead Jester rev. 440797](https://www.tibiawiki.com.br/index.php?title=Undead_Jester&oldid=440797), retained profile `undead_jester.json:43–144`. These community observations take precedence over conflicting TFS values. |
| Outfit 273, colors 0/0/114/0, addon 2 | `undead_jester.xml:4`. |
| Retarget interval/chance, push items/creatures, attack chance, distance and fire/energy traversal | `undead_jester.xml:5–14`. |
| Undead classification, trivial and very rare, thresholds 2/3/5 | `undead_jester.xml:16`. |
| Melee 0–3, drunkenness attack and energy projectile | `undead_jester.xml:17–22`. TFS `src/monsters.cpp:420–433` supplies the 10-second default condition duration. The native condition carries the duration. |
| Armor and defense, invisibility and its impact effect | `undead_jester.xml:23–27`. |
| Cave Rat summon, interval, chance and total cap | `undead_jester.xml:28–30`. |
| Conditions, sense invisible and elemental resistances | `undead_jester.xml:31–44`. |
| Voices and voice cadence | `undead_jester.xml:45–62`. |
| Single-item loot rolls and probabilities | `undead_jester.xml:63–81`, with TFS item identities resolved below. |
| Corpse 18241 | TFS `data/items/items.xml:29477–29483` identifies 20522 as the fresh ten-second blood corpse. Crystal `data/items/items.xml:37828–37849` identifies the equivalent fresh corpse and decay chain. |
| Fish, marlin, suspicious bag, six doll parts, six cloth pieces, trout and perch | TFS `data/items/items.xml:4649,15015,16798,17235–17256`; Crystal `data/items/items.xml:3099,11364,15966–15983,18789–18795,23460–23481,23544–23546`. |
| Other Creature and movement flags | The XML supplies no optional gameplay admission flags, light, explicit flee-health value, critical chance, or additional loot counts. Use the stage's ordinary inactive/zero/default values. |

The Wiki lists healing, paralyze and a flee threshold described as low health. The pinned monster has no healing or paralyze schedule and gives no numeric flee threshold. The projection keeps the executable donor schedule and default flee threshold.
