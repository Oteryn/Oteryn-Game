# CTGAP-QUEST evidence · 2026-12-02

Base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. The inventories reproduce the quest counts in MECHAUDIT-1202’s **Content gap counts**. [Audit](https://github.com/Oteryn/Oteryn-Game/blob/9c9fc7fa357da9224462f07f90b88555abc52fdc/docs/architecture/reviews/MECHANICS-GAP-AUDIT-2026-12-02.md#content-gap-counts) · [Quest index](../../../content/quests/definitions/index.json)

| Source | Reference | Exact matches | Gaps | REAL | ALIAS | NOT-GLOBAL |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Crystal | 122 | 90 | 32 | 0 | 27 | 5 |
| Canary | 113 | 82 | 31 | 0 | 28 | 3 |
| TibiaWiki archive | 372 | 345 | 27 | 0 | 27 | 0 |
| Total source rows | | | 90 | 0 | 82 | 8 |

The 90 rows count each source membership. There are 61 distinct literal directory names and article titles, with 56 ALIAS and 5 NOT-GLOBAL.

## Reproduction and classification

- Enumerate direct subdirectories of `data-global/scripts/quests/` at Crystal `201189f871d23597b82caf88fd611454a2ddefb8` and `data-otservbr-global/scripts/quests/` at Canary main `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. Exclude the catch-all `others` in both packs. Both GitHub recursive trees returned `truncated=false`. Crystal supplies the primary script witnesses. [Crystal](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests) · [Canary](https://github.com/opentibiabr/canary/tree/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/quests)
- Read the retained archive at `/workspace/oteryn-env/share/tibia-fandom/pages.sqlite3`. Its 93,392 pages and latest timestamp `2026-11-07T23:27:18Z` match the audit export. Keep namespace 0 and a case-insensitive `\{\{\s*Infobox[ _]Quest\b` template invocation. Exclude the example page and the deprecated Sanctuary of the Lizard God Quest. This reproduces the audit’s 372 denominator and 27 gap names. Three other pages marked deprecated in the retained archive (Magic Sword, The Beginning and Torch) are exact matches. Excluding those as well yields 369 titles and the same 27 gaps.
- Casefold each name, turn underscores into spaces, remove a terminal space followed by `quest` or `quests`, then remove characters outside ASCII `a-z0-9`. Keep leading articles. Compare against `display_name` in all 352 records across the four index shards.
- **REAL** requires a distinct Global quest without an existing canonical owner or mapped representation. **ALIAS** includes names for existing owners, components and partially represented missions. **NOT-GLOBAL** means the directory supplies no separately identifiable Global Quest definition. A Global encounter, world feature or pickup can fall in this category. Treat donor scripts as `OTS_HYPOTHESIS_ONLY` and the archive as structured reference evidence. These are catalogue classifications. Playability requires separate evidence.

## Script-family gap rows

A source column marks a name gap in that donor. Canonical key suffixes use the prefix `oteryn:quest.`.

| Directory | Crystal | Canary | Class | Canonical key and finding | Donor witness |
| --- | --- | --- | --- | --- | --- |
| `assassin_outfit` | yes | yes | ALIAS | `assassin_outfit`. Assassin Outfits. | [`movements_erayo_house.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua#L1) |
| `bigfoot_burden` | yes | yes | ALIAS | `bigfoot_s_burden_quest`. Bigfoot’s Burden. | [`actions_extractor.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/bigfoot_burden/actions_extractor.lua#L1) |
| `candia_bosses` | yes | — | NOT-GLOBAL | Sugar Daddy encounter in Candia. | [`sugar_daddy_lever.lua:3`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/candia_bosses/sugar_daddy_lever.lua#L3) |
| `chayenne_realm` | yes | yes | ALIAS | `chayenne_realm`. Realm of Dreams. | [`movements_enter_realm.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/chayenne_realm/movements_enter_realm.lua#L1) |
| `cradle_of_monsters` | yes | yes | ALIAS | `cradle_of_monsters`. The Cradle of Monsters. | [`the_monster_fight.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/cradle_of_monsters/the_monster_fight.lua#L1) |
| `dangerous_depth` | yes | yes | ALIAS | `dangerous_depths_quest`. Dangerous Depths. | [`actions_crude_lava_pump.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua#L1) |
| `demon_oak` | yes | yes | ALIAS | `demon_oak`. The Demon Oak. | [`actions_demon_oak.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/demon_oak/actions_demon_oak.lua#L1) |
| `desert_dungeon_quest` | yes | yes | ALIAS | `desert_dungeon_quest`. The Desert Dungeon. | [`actions_desert_dungeon_lever.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/desert_dungeon_quest/actions_desert_dungeon_lever.lua#L1) |
| `edron_rope` | yes | yes | NOT-GLOBAL | Step-in hint with a message cooldown. The callback has no quest progress or grant. | [`movements_rope.lua:9`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/edron_rope/movements_rope.lua#L9) |
| `extension_mota` | yes | yes | NOT-GLOBAL | Museum of Tibian Arts entrance and exit movement. | [`movements_extension_mota.lua:8`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/extension_mota/movements_extension_mota.lua#L8) |
| `fathers_burden` | yes | yes | ALIAS | `a_father_s_burden_quest`. A Father’s Burden. | [`actions_corpse.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/fathers_burden/actions_corpse.lua#L1) |
| `formogar_mine_hoist` | yes | yes | ALIAS | `formogar_mine_hoist`. Formorgar Mines Hoist. The Formorgar Mines archive title maps to the Ice Islands journal missions. | [`movements_hoist.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/formogar_mine_hoist/movements_hoist.lua#L1) |
| `marapur` | yes | yes | ALIAS | `within_the_tides_quest`. Marapur is the wiki alias. Timira belongs to Within the Tides and the ramp is world movement. | [`actions_boss_timira_fight.lua:201`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/marapur/actions_boss_timira_fight.lua#L201) |
| `mintwallin_quest` | yes | yes | ALIAS | `devil_helmet_quest`. Devil Helmet lever. | [`actions_devil_helmet_lever.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/mintwallin_quest/actions_devil_helmet_lever.lua#L1) |
| `mysterious_ornate` | yes | yes | ALIAS | `opticording_sphere_quest`. Mysterious Ornate Chest Quest redirects to Opticording Sphere. | [`actions_mysterious_metal_egg.lua:7`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/mysterious_ornate/actions_mysterious_metal_egg.lua#L7) |
| `raging_mage_tower` | yes | yes | ALIAS | `the_mages_tower_world_change`. The Mage’s Tower World Change. | [`creaturescripts_raging_mage_kill.lua:3`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/raging_mage_tower/creaturescripts_raging_mage_kill.lua#L3) |
| `rookgaard_quests` | yes | — | NOT-GLOBAL | Generic bucket containing a Quiver pickup. The archive describes a weekly chest while Crystal uses a one-time flag. | [`quiver.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/rookgaard_quests/quiver.lua#L1) |
| `rottin_wood_and_married_men` | yes | yes | ALIAS | `rottin_wood_and_the_married_men_quest`. Rottin Wood and the Married Men. | [`actions_corpse.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/rottin_wood_and_married_men/actions_corpse.lua#L1) |
| `soulpit` | yes | yes | NOT-GLOBAL | Soul Core encounter system with an existing server owner. | [`soulpit_fight.lua:96`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/soulpit/soulpit_fight.lua#L96) |
| `spike_tasks` | yes | yes | ALIAS | `spike_task`. Spike Task objective scripts. | [`actions_fertilizer.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/spike_tasks/actions_fertilizer.lua#L1) |
| `svargrond_arena` | yes | yes | ALIAS | `barbarian_arena_quest`. Barbarian Arena. | [`movements_arena_enter.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/svargrond_arena/movements_arena_enter.lua#L1) |
| `thais_quest` | yes | yes | ALIAS | `life_ring_quest`. Life Ring lever. | [`actions_life_ring_lever.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/thais_quest/actions_life_ring_lever.lua#L1) |
| `the_djinn_war_quest` | yes | yes | ALIAS | `the_djinn_war_efreet_faction`. Djinn War water fountain component. The canonical faction split also includes the Marid definition. | [`action_water_fountain.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_djinn_war_quest/action_water_fountain.lua#L1) |
| `the_great_dragon_hunt_quest` | yes | yes | ALIAS | `adventurers_guild`. The Great Dragon Hunt is a journal mission. | [`actions_treasure.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_great_dragon_hunt_quest/actions_treasure.lua#L1) |
| `the_lost_brother` | yes | yes | ALIAS | `adventurers_guild`. The Lost Brother is a journal mission. | [`movement-find-remains.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_lost_brother/movement-find-remains.lua#L1) |
| `the_order_of_lion` | — | yes | ALIAS | `the_order_of_the_lion_quest`. Canary spelling of The Order of the Lion. | [`action-bounac_entrance.lua:1`](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/quests/the_order_of_lion/action-bounac_entrance.lua#L1) |
| `the_order_of_lion_quest` | yes | — | ALIAS | `the_order_of_the_lion_quest`. Crystal spelling of The Order of the Lion. | [`action-bounac_entrance.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_order_of_lion_quest/action-bounac_entrance.lua#L1) |
| `the_primal_ordeal` | yes | yes | ALIAS | `primal_ordeal_quest`. Primal Ordeal boss callbacks. | [`creaturescripts_the_primal_menace_killed.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_primal_ordeal/creaturescripts_the_primal_menace_killed.lua#L1) |
| `the_spike_tasks` | yes | yes | ALIAS | `spike_task`. Spike Task movement scripts. | [`movements_geomantic_charges.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_spike_tasks/movements_geomantic_charges.lua#L1) |
| `the_tainted_soul` | yes | yes | ALIAS | `the_tainted_soul`. The Tainted Souls uses a plural display title. | [`actions_star_herb.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_tainted_soul/actions_star_herb.lua#L1) |
| `their_masters_voice` | yes | yes | ALIAS | `their_masters_voice`. Their Master’s Voice World Change. | [`actions_slime_gobbler.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/their_masters_voice/actions_slime_gobbler.lua#L1) |
| `thieves_guild` | — | yes | ALIAS | `the_thieves_guild_quest`. Canary bucket for the Thieves Guild mission 04 callback. | [`creaturescripts_nomad_kill.lua:4`](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/quests/thieves_guild/creaturescripts_nomad_kill.lua#L4) |
| `tinder_box_quest_chyllfroest` | yes | yes | ALIAS | `tinder_box_quest_chyllfroest`. Tinder Box drops the location from its display title. | [`actions_tinder_box.lua:1`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/tinder_box_quest_chyllfroest/actions_tinder_box.lua#L1) |
| `white_pearl` | yes | yes | ALIAS | `serpentine_tower_quest`. Serpentine Tower component with an authored world binding. | [`movements_white_pearl.lua:7`](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/white_pearl/movements_white_pearl.lua#L7) |

The archive corroborates [Marapur as an alias of Within the Tides](https://tibia.fandom.com/index.php?curid=98526), [the Mysterious Ornate Chest Quest redirect](https://tibia.fandom.com/index.php?curid=83813), [the Candia encounter](https://tibia.fandom.com/index.php?curid=105189), and [Rookgaard Quiver acquisition](https://tibia.fandom.com/index.php?curid=92656). Oteryn records the [Soulpit encounter owner](../../../docs/architecture/reviews/SRX-3-SOULPIT-2026-11-06.md) and the [Serpentine Tower callback association](../../../content/quests/authored-bindings/serpentine_tower_journey.json#L76).

## Archive gap rows

Each listed title has one canonical owner in the completion matrix. The per-title links can cover only selected missions. In particular, Loose Ends has a Venore source witness and chosen Tibia Tales contact stages, and Exchange Quests has witnesses for the Sweaty Cyclops and Mermaid Marina exchanges. The archive link identifies the page and the timestamp identifies the retained revision. [Completion matrix](../../../tools/content-schema/quest-authoring/samples/completion-matrix/all373.json)

| Archive title | Archive revision (UTC) | Class | Canonical key suffix | Reviewed link |
| --- | --- | --- | --- | --- |
| [Against the Spider Cult Quest](https://tibia.fandom.com/index.php?curid=20036) | `2021-05-26T19:06:38Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:238](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L238) |
| [Arito's Task Quest](https://tibia.fandom.com/index.php?curid=20494) | `2026-04-21T16:20:21Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:285](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L285) |
| [Barbarian Outfits Quest](https://tibia.fandom.com/index.php?curid=8573) | `2016-11-28T14:09:30Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:5](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L5) |
| [Citizen Outfits Quest](https://tibia.fandom.com/index.php?curid=8591) | `2020-03-09T16:42:50Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:20](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L20) |
| [Exchange Quests](https://tibia.fandom.com/index.php?curid=9667) | `2017-04-25T13:59:25Z` | ALIAS | `friends_and_traders` | [wiki_quest_links.json:692](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L692) |
| [Formorgar Mines Quest](https://tibia.fandom.com/index.php?curid=17388) | `2021-05-28T03:28:19Z` | ALIAS | `the_ice_islands_quest` | [wiki_quest_links.json:332](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L332) |
| [Into The Bone Pit Quest](https://tibia.fandom.com/index.php?curid=20027) | `2025-02-20T15:05:19Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:382](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L382) |
| [Jack to the Future Quest](https://tibia.fandom.com/index.php?curid=50739) | `2021-05-26T20:58:26Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:429](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L429) |
| [Loose Ends Quest](https://tibia.fandom.com/index.php?curid=54680) | `2021-05-26T21:07:59Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:800](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L800) |
| [Mage Outfits Quest](https://tibia.fandom.com/index.php?curid=8593) | `2025-02-11T11:03:51Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:36](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L36) |
| [Norseman Outfits Quest](https://tibia.fandom.com/index.php?curid=17073) | `2021-05-26T18:42:30Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:53](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L53) |
| [Pirate Outfits Quest](https://tibia.fandom.com/index.php?curid=8585) | `2018-09-26T17:54:46Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:68](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L68) |
| [Research and Development Quest](https://tibia.fandom.com/index.php?curid=50757) | `2021-05-26T20:59:33Z` | ALIAS | `spirithunters_quest` | [wiki_quest_links.json:675](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L675) |
| [Rest in Hallowed Ground Quest](https://tibia.fandom.com/index.php?curid=20033) | `2021-05-26T19:30:19Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:476](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L476) |
| [Shaman Outfits Quest](https://tibia.fandom.com/index.php?curid=8587) | `2016-11-28T14:18:56Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:83](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L83) |
| [Spike Tasks Quest](https://tibia.fandom.com/index.php?curid=65390) | `2021-09-18T09:59:51Z` | ALIAS | `spike_task` | [wiki_quest_links.json:99](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L99) |
| [Summoner Outfits Quest](https://tibia.fandom.com/index.php?curid=8776) | `2022-10-30T02:03:25Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:116](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L116) |
| [The Blessed Stake Quest](https://tibia.fandom.com/index.php?curid=27471) | `2016-11-28T14:20:45Z` | ALIAS | `friends_and_traders` | [wiki_quest_links.json:133](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L133) |
| [The Exterminator Quest](https://tibia.fandom.com/index.php?curid=20028) | `2021-05-26T19:33:52Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:524](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L524) |
| [The Great Dragon Hunt Quest](https://tibia.fandom.com/index.php?curid=75167) | `2021-05-26T22:47:36Z` | ALIAS | `adventurers_guild` | [wiki_quest_links.json:148](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L148) |
| [The Lost Brother Quest](https://tibia.fandom.com/index.php?curid=75165) | `2022-06-25T15:42:00Z` | ALIAS | `adventurers_guild` | [wiki_quest_links.json:163](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L163) |
| [The Mermaid Marina Quest](https://tibia.fandom.com/index.php?curid=27470) | `2016-11-28T14:21:50Z` | ALIAS | `friends_and_traders` | [wiki_quest_links.json:178](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L178) |
| [The Sweaty Cyclops Quest](https://tibia.fandom.com/index.php?curid=27469) | `2016-11-28T14:22:35Z` | ALIAS | `friends_and_traders` | [wiki_quest_links.json:193](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L193) |
| [The Ultimate Booze Quest](https://tibia.fandom.com/index.php?curid=20029) | `2021-05-26T19:34:06Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:581](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L581) |
| [To Appease the Mighty Quest](https://tibia.fandom.com/index.php?curid=20030) | `2021-05-26T19:34:27Z` | ALIAS | `tibia_tales` | [wiki_quest_links.json:628](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L628) |
| [Warrior Outfits Quest](https://tibia.fandom.com/index.php?curid=8778) | `2016-11-28T14:24:20Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:208](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L208) |
| [Wizard Outfits Quest](https://tibia.fandom.com/index.php?curid=8579) | `2025-04-05T21:14:29Z` | ALIAS | `outfit_and_addon_quests` | [wiki_quest_links.json:223](../../../tools/content-schema/quest-authoring/wiki_quest_links.json#L223) |

## Definition readiness

The index has 43 `definition_ready`, 241 `waiting_data` and 68 `waiting_native_bindings`. All 241 waiting-data keys occur in the reviewed completion242 source snapshot. Of those, 225 carry at least one native quest or claim lowering hold. The other 16 carry only source or data holds.

The generator assigns readiness from typed holds and always adds a quest lowering hold to non-reward-only donor definitions. The completion pass requires exactly the historical 242 waiting SOURCE keys and verifies their full-core digests. The approved source overlay accepts a narrow set of graph and counter corrections while preserving requirements, readiness and other core fields. Direct shard edits would fail deterministic regeneration. The existing chosen-requirement followup updates the chosen recipe only. [Quest generator](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L247) · [Completion guard](../../../tools/content-schema/quest-authoring/quest_completion_authoring.py#L45) · [Source change guard](../../../tools/content-schema/quest-authoring/source_fix_guard.py#L173) · [Chosen requirement followup](../../../tools/content-schema/quest-authoring/quest_requirement_followup.py#L15)

### Data evidence available for reconciliation

Eight quests have ready live RewardClaims with source provenance in each claim record. Their only canonical Quest hold is `claim_item_semantics_missing` from the historical SOURCE projection. Reconciliation after the snapshot, as with Botany, requires changes to the quest generator and its dependent checks. The base generator had no data-only input for that reconciliation. The overlay described below provides that input. [Historical claim projection](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L68) · [Botany projection](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L388)

| Quest | Live RewardClaim key suffix | Claim witness | Crystal reward |
| --- | --- | --- | --- |
| Edron Goblin Quest | `kv.edrongoblin1` | [reward-claims-00000-00099.json:1](../../../content/interactions/reward_claims/reward-claims-00000-00099.json#L1), `/records/42/definition` | 3054 at [chest.lua:839](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L839) |
| Mad Mage Room Quest | `kv.madmageroom3` | [reward-claims-00000-00099.json:1](../../../content/interactions/reward_claims/reward-claims-00000-00099.json#L1), `/records/68/definition` | 3081 at [chest.lua:1211](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L1211) |
| Power Ring Quest | `kv.powerring2` | [reward-claims-00000-00099.json:1](../../../content/interactions/reward_claims/reward-claims-00000-00099.json#L1), `/records/84/definition` | 3056 at [chest.lua:1766](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L1766) |
| Silver Amulet Quest | `kv.silveramulet` | [reward-claims-00000-00099.json:1](../../../content/interactions/reward_claims/reward-claims-00000-00099.json#L1), `/records/91/definition` | 3054 at [chest.lua:1784](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L1784) |
| Stealth Ring Quest | `kv.stealhring1` | [reward-claims-00000-00099.json:1](../../../content/interactions/reward_claims/reward-claims-00000-00099.json#L1), `/records/95/definition` | 3084 at [chest.lua:1953](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L1953) |
| Time Ring Quest | `kv.timering3` | [reward-claims-00100-00199.json:1](../../../content/interactions/reward_claims/reward-claims-00100-00199.json#L1), `/records/3/definition` | 3082 at [chest.lua:966](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L966) |
| Troll Cave Quest | `kv.trollcave1` | [reward-claims-00100-00199.json:1](../../../content/interactions/reward_claims/reward-claims-00100-00199.json#L1), `/records/4/definition` | 3083 and 3372 at [chest.lua:877–885](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L877-L885) |
| Wedding Ring Quest | `kv.weddingring1` | [reward-claims-00100-00199.json:1](../../../content/interactions/reward_claims/reward-claims-00100-00199.json#L1), `/records/7/definition` | 3085 at [chest.lua:907](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/startup/tables/chest.lua#L907) |

- The cached BR witness supplies chosen-recipe minimum levels for Battle Mage Outfits (250), Falconer Outfits (100), and Makeshift Warrior Outfits (100). All three still have SOURCE requirement and native lowering holds. [Reviewed level change packet](../../../tools/content-schema/quest-authoring/samples/recipe-followup/requirements.json#L1)
- Newhaven Legion Helmet is the sole quest with just a requirement hold. The archive leaves its level field blank. The repository distinguishes the older Dawnport reward-claim association from the Newhaven route. A Global minimum remains unknown. [Archived infobox](https://tibia.fandom.com/index.php?curid=111269) · [Existing Dawnport evidence](OTV2-20261102-quests-2-20261102.md#L49)
- Reported source-gap counters track interaction rows and unresolved item operands. Closing them requires occurrence-level source evidence for the item identities and rule semantics. The three kind/log conflicts need corroborated classification and mission ownership. [Readiness report](../../../tools/content-schema/quest-authoring/samples/readiness/readiness.json#L1) · [Readiness producer](../../../tools/content-schema/quest-authoring/ots_readiness.py)

### All outstanding waiting-data definitions

Each key appears once under its exact set of holds. The table counts definitions. Multiple claim occurrences within a definition count once for that kind.

| Hold | Definitions |
| --- | ---: |
| `reported_source_gap / unresolved_items` | 181 |
| `quest_native_lowering_missing` | 179 |
| `reported_source_gap / interactions_with_gaps` | 111 |
| `claim_native_lowering_missing` | 59 |
| `requirement_unknown / min_level` | 25 |
| `claim_item_semantics_missing` | 21 |
| `requirement_unknown / premium` | 8 |
| `source_kind_log_flag_conflict` | 3 |
| `claim_source_data_missing` | 2 |

**Interaction gaps + Quest lowering + Unresolved items (71)**

`25_years_of_tibia_quest`, `a_father_s_burden_quest`, `a_piece_of_cake`, `a_pirates_tail`, `adventures_of_galthen_quest`, `assassin_outfit`, `barbarian_test`, `between_the_lines_quest`, `blood_brothers_quest`, `brotherhood_outfits_quest`, `chayenne_realm`, `children_of_the_revolution_quest`, `cradle_of_monsters`, `cults_of_tibia_quest`, `dangerous_depths_quest`, `deeplings_worldchange`, `demon_oak`, `elemental_spheres_quest`, `feaster_of_souls_quest`, `forgotten_knowledge_quest`, `formogar_mine_hoist`, `giant_smithhammer_quest`, `grave_danger_quest`, `grimvale_mini_world_change`, `grimvale_quest`, `heart_of_destruction_quest`, `hot_cuisine_quest`, `in_service_of_yalahar_quest`, `kilmaresh_quest`, `krailos_quest`, `lions_rock`, `liquid_black_quest`, `newhaven_quest`, `nightmare_outfits_quest`, `no_rest_for_the_wicked_quest`, `oramond_quest`, `oriental_outfits_quest`, `primal_ordeal_quest`, `roshamuul_quest`, `rotten_blood_quest`, `rottin_wood_and_the_married_men_quest`, `sea_of_light_quest`, `serpentine_tower_quest`, `shadows_of_yalahar_quest`, `soul_war_quest`, `spirithunters_quest`, `steal_from_thieves_quest`, `thais_lighthouse_quest`, `the_ancient_tombs_quest`, `the_ape_city_quest`, `the_cursed_crystal`, `the_djinn_war_efreet_faction`, `the_dream_courts_quest`, `the_explorer_society_quest`, `the_first_dragon_quest`, `the_gravedigger_of_drefia_quest`, `the_hunt_for_the_sea_serpent`, `the_isle_of_evil_quest`, `the_mages_tower_world_change`, `the_order_of_the_lion_quest`, `the_outlaw_camp_quest`, `the_paradox_tower_quest`, `the_rookie_guard_quest`, `the_shattered_isles_quest`, `the_travelling_trader_quest`, `the_way_of_the_monk_quest`, `threatened_dreams_quest`, `tinder_box_quest_chyllfroest`, `tower_defence_quest`, `troll_sabotage_quest`, `unnatural_selection_quest`.

**Quest lowering + Unresolved items (63)**

`afflicted_outfits_quest`, `ancient_aucar_outfits_quest`, `awash_world_change`, `bored_mini_world_change`, `cave_explorer_outfits_quest`, `chyllfroest_mini_world_change`, `citizen_outfits_quest_on_rook`, `crystal_warlord_outfits_quest`, `decaying_defender_outfits_quest`, `demon_outfits_quest`, `dream_warden_outfits_quest`, `dream_warrior_outfits_quest`, `druid_outfits_quest_on_rook`, `elementalist_outfits_quest`, `festive_outfits_quest`, `fiend_slayer_outfits_quest`, `fire_fighter_outfits_quest`, `formal_dress_outfits_quest`, `fury_gates_mini_world_change`, `glooth_engineer_outfits_quest`, `goblin_merchant_quest`, `golden_outfits_quest`, `hand_of_the_inquisition_outfits_quest`, `horse_station_world_change`, `hunting_for_tokens`, `hydra_egg_quest`, `illuminator_outfit_quest`, `illuminator_outfits_quest`, `machinery_of_war_quest`, `marlin_trophy_quest`, `nightmare_isles_mini_world_change`, `nobleman_outfits_quest`, `obsidian_knife_quest`, `opticording_sphere_quest`, `oriental_trader_mini_world_change`, `overhunting_world_change`, `pick_quest`, `pilgrimage_of_ashes`, `rapier_quest`, `revenant_outfits_quest`, `rift_warrior_outfits_quest`, `royal_costume_outfits_quest`, `sanctuary_of_the_lizard_god`, `sinatuki_quest`, `skull_of_ratha`, `small_health_potion`, `soil_guardian_outfits_quest`, `stampede_mini_world_change`, `steamship_world_change`, `swamp_fever_world_change`, `thawing_mini_world_change`, `the_mummys_curse_world_change`, `the_order_of_the_stag_quest`, `the_roost_of_the_graveborn_quest`, `the_scatterbrained_sorcerer_quest`, `the_spirit_will_get_you_quest`, `thornfire_world_change`, `treasure_island_quest`, `tutorial`, `twenty_miles_beneath_the_sea_quest`, `warmaster_outfits_quest`, `wayfarer_outfits_quest`, `yalaharian_outfits_quest`.

**Claim lowering (31)**

`bear_room_quest`, `berserk_potion_quest`, `berserker_treasure_quest`, `black_knight_quest`, `dead_archer_quest`, `dragon_corpse_quest`, `dragon_tower_quest`, `emperor_s_cookies_quest`, `fanfare_quest`, `fishing_box_quest`, `frost_dragon_quest`, `geomancer_quest`, `inukaya_quest`, `iron_helmet_quest`, `katana_quest`, `lion_trophy_quest`, `longsword_quest`, `minotaur_hell_quest`, `orc_shaman_quest`, `panpipe_quest`, `parchment_room_quest`, `poison_daggers_quest`, `power_bolts_quest`, `scale_armor_quest`, `shaman_treasure_quest`, `short_sword_quest`, `silver_brooch_quest`, `skeleton_decoration_quest`, `steel_helmet_quest`, `strong_potions_quest`, `vampire_shield_quest`.

**Quest lowering (10)**

`bloody_tusks_quest`, `poltergeist_outfits_quest`, `sam_s_old_backpack_quest`, `the_beginning_quest`, `the_djinn_war_marid_faction`, `the_postman_missions_quest`, `the_tainted_soul`, `the_white_raven_monastery_quest`, `their_masters_voice`, `too_hot_to_handle_quest`.

**Claim item (8)**

`edron_goblin_quest`, `mad_mage_room_quest`, `power_ring_quest`, `silver_amulet_quest`, `stealth_ring_quest`, `time_ring_quest`, `troll_cave_quest`, `wedding_ring_quest`.

**Claim lowering + Interaction gaps + Quest lowering + Unresolved items (7)**

`barbarian_arena_quest`, `dawnport_quest`, `secret_service_quest`, `the_ice_islands_quest`, `the_inquisition_quest`, `the_secret_library_quest`, `the_thieves_guild_quest`.

**Minimum level + Quest lowering + Unresolved items (7)**

`battle_mage_outfits_quest`, `falconer_outfits_quest`, `feral_trappers_quest`, `makeshift_warrior_outfits_quest`, `rascoohan_outfits_quest`, `treasure_hunt_quest`, `winterlight_solstice`.

**Interaction gaps + Unresolved items (6)**

`alawar_s_vault_quest`, `demon_helmet_quest`, `hidden_threats_quest`, `hunter_outfits_quest`, `koshei_the_deathless_quest`, `to_blind_the_enemy_quest`.

**Claim item + Claim lowering (5)**

`deeper_fibula_quest`, `fire_axe_quest`, `ghoul_room_quest`, `goblin_temple_quest`, `present_quest`.

**Interaction gaps + Minimum level + Quest lowering + Unresolved items (5)**

`an_uneasy_alliance_quest`, `hero_of_rathleton_quest`, `killing_in_the_name_of_quest`, `the_new_frontier_quest`, `within_the_tides_quest`.

**Claim lowering + Interaction gaps + Unresolved items (4)**

`behemoth_quest`, `devil_helmet_quest`, `the_annihilator_quest`, `waterfall_quest`.

**Interaction gaps + Minimum level + Premium + Quest lowering + Unresolved items (4)**

`adventurers_guild`, `spike_task`, `the_ultimate_challenges`, `tibia_tales`.

**Claim item + Claim lowering + Interaction gaps + Quest lowering + Unresolved items (3)**

`desert_dungeon_quest`, `dreamer_s_challenge_quest`, `life_ring_quest`.

**Claim lowering + Interaction gaps + Minimum level + Quest lowering + Unresolved items (3)**

`the_hidden_city_of_beregar_quest`, `what_a_foolish_quest`, `wrath_of_the_emperor_quest`.

**Minimum level + Premium + Quest lowering (3)**

`factions`, `friends_and_traders`, `outfit_and_addon_quests`.

**Claim item + Claim lowering + Interaction gaps + Unresolved items (2)**

`draconia_quest`, `triangle_tower_quest`.

**Claim item + Claim lowering + Claim source (1)**

`ornamented_shield_quest`.

**Claim item + Interaction gaps + Minimum level + Quest lowering + Unresolved items (1)**

`targuna_quest`.

**Claim item + Interaction gaps + Quest lowering + Unresolved items (1)**

`the_queen_of_the_banshees_quest`.

**Claim lowering + Claim source (1)**

`medusa_shield_quest`.

**Claim lowering + Interaction gaps + Minimum level + Kind/log conflict + Unresolved items (1)**

`dark_trails_quest`.

**Claim lowering + Interaction gaps + Kind/log conflict + Unresolved items (1)**

`the_pits_of_inferno_quest`.

**Interaction gaps + Premium + Quest lowering + Unresolved items (1)**

`bigfoot_s_burden_quest`.

**Interaction gaps + Kind/log conflict + Unresolved items (1)**

`ferumbras_ascension_quest`.

**Minimum level (1)**

`newhaven_legion_helmet_quest`.

## Server handoff · 68 waiting-native-bindings definitions

All 68 carry `quest_native_lowering_missing` and `authored_trigger_and_delivery_bindings_missing`. The typed stage and reward kinds identify binding work. A quest can appear under several kinds, and existing partial bindings can cover individual stages or rewards. This is the authored recipe inventory. Key suffixes here use `oteryn:quest.authored.`. [Authored definition producer](../../../tools/content-schema/quest-authoring/authored_quest_authoring.py#L81) · [NPC binding candidates](../../../tools/content-schema/quest-authoring/samples/binding_packets/npc/authored68-npc-links.json)

### Trigger and progress kinds

**NPC dialogue (39)**

`20_years_a_cook_quest`, `a_pirate_s_death_to_me`, `annual_autumn_vintage`, `bank_robbery_mini_world_change`, `cartography_101_quest`, `child_of_destiny_quest`, `citizen_of_issavi_outfits_quest`, `demon_s_lullaby`, `demon_wars_world_change`, `draccoon_herald_outfits_quest`, `dragon_slayer_outfits_quest`, `hive_born_world_change`, `illuminated_warrior_outfits_quest`, `insectoid_outfits_quest`, `kingsday_mini_world_change`, `kissing_a_pig_quest`, `last_creep_standing`, `lumberjack_mini_world_change`, `make_believe_quest`, `measuring_tibia_quest`, `mystery_of_the_valley_quest`, `nimmersatt_s_lair`, `nomads_land_quest`, `noodles_is_gone_mini_world_change`, `podzilla_quest`, `rathleton_quest`, `ravenous_madness_quest`, `rise_of_devovorga`, `rootwalker_outfits_quest`, `royal_bounacean_advisor_outfits_quest`, `shards_of_a_broken_moon_quest`, `the_colours_of_magic`, `the_great_expedition`, `the_lightbearer`, `the_repenters_quest`, `top_of_the_city_quest`, `twisted_waters_world_change`, `venore_daily_tasks_quest`, `war_against_the_hive_quest`.

**Explore or arrival (41)**

`20_years_a_cook_quest`, `a_pirate_s_death_to_me`, `asura_palace_quest`, `bewitched`, `braindeath_quest`, `chakoya_iceberg_mini_world_change`, `devovorga_s_essence_mini_world_change`, `down_the_drain_mini_world_change`, `elvenbane_quest`, `fire_from_the_earth_mini_world_change`, `hive_born_world_change`, `hive_outpost_mini_world_change`, `insectoid_invasion_world_change`, `jungle_camp_mini_world_change`, `kingdom_of_kormarak_quest`, `kingsday_mini_world_change`, `lumberjack_mini_world_change`, `magic_sword_quest`, `mastermind_potion_quest`, `measuring_tibia_quest`, `mystery_of_the_valley_quest`, `nomads_land_quest`, `nomads_mini_world_change`, `noodles_is_gone_mini_world_change`, `orcsoberfest`, `poacher_caves_mini_world_change`, `podzilla_quest`, `river_runs_deep_mini_world_change`, `shards_of_a_broken_moon_quest`, `small_ruby_quest`, `small_sapphire_quest`, `spider_nest_mini_world_change`, `spirit_grounds_mini_world_change`, `spring_into_life`, `the_fire_feathered_serpent_world_change`, `the_lightbearer`, `top_of_the_city_quest`, `torch_quest`, `voodoo_doll_quest`, `warpath_mini_world_change`, `waterskin_of_mead_quest`.

**Use (43)**

`20_years_a_cook_quest`, `a_pirate_s_death_to_me`, `annual_autumn_vintage`, `bewitched`, `cartography_101_quest`, `child_of_destiny_quest`, `citizen_of_issavi_outfits_quest`, `demon_s_lullaby`, `devovorga_s_essence_mini_world_change`, `draccoon_herald_outfits_quest`, `elvenbane_quest`, `hive_outpost_mini_world_change`, `illuminated_warrior_outfits_quest`, `insectoid_outfits_quest`, `kingdom_of_kormarak_quest`, `kissing_a_pig_quest`, `last_creep_standing`, `magic_sword_quest`, `make_believe_quest`, `mastermind_potion_quest`, `nimmersatt_s_lair`, `nomads_land_quest`, `nomads_mini_world_change`, `noodles_is_gone_mini_world_change`, `orcsoberfest`, `podzilla_quest`, `rathleton_quest`, `river_runs_deep_mini_world_change`, `rootwalker_outfits_quest`, `royal_bounacean_advisor_outfits_quest`, `shards_of_a_broken_moon_quest`, `spring_into_life`, `the_colours_of_magic`, `the_great_expedition`, `the_lightbearer`, `the_repenters_quest`, `tibia_anniversary`, `torch_quest`, `twisted_waters_world_change`, `venore_daily_tasks_quest`, `voodoo_doll_quest`, `war_against_the_hive_quest`, `waterskin_of_mead_quest`.

**Collect (23)**

`annual_autumn_vintage`, `bank_robbery_mini_world_change`, `bewitched`, `citizen_of_issavi_outfits_quest`, `demon_s_lullaby`, `devovorga_s_essence_mini_world_change`, `draccoon_herald_outfits_quest`, `dragon_slayer_outfits_quest`, `hive_born_world_change`, `illuminated_warrior_outfits_quest`, `kissing_a_pig_quest`, `make_believe_quest`, `mystery_of_the_valley_quest`, `nimmersatt_s_lair`, `nomads_land_quest`, `ravenous_madness_quest`, `rootwalker_outfits_quest`, `shards_of_a_broken_moon_quest`, `spring_into_life`, `the_colours_of_magic`, `the_repenters_quest`, `tibia_anniversary`, `top_of_the_city_quest`.

**Kill (35)**

`a_pirate_s_death_to_me`, `asura_palace_quest`, `bank_robbery_mini_world_change`, `bewitched`, `braindeath_quest`, `chakoya_iceberg_mini_world_change`, `child_of_destiny_quest`, `demon_wars_world_change`, `devovorga_s_essence_mini_world_change`, `down_the_drain_mini_world_change`, `dragon_slayer_outfits_quest`, `elvenbane_quest`, `fire_from_the_earth_mini_world_change`, `hive_born_world_change`, `hive_outpost_mini_world_change`, `insectoid_invasion_world_change`, `jungle_camp_mini_world_change`, `kingdom_of_kormarak_quest`, `magic_sword_quest`, `make_believe_quest`, `poacher_caves_mini_world_change`, `podzilla_quest`, `ravenous_madness_quest`, `rise_of_devovorga`, `royal_bounacean_advisor_outfits_quest`, `shards_of_a_broken_moon_quest`, `spider_nest_mini_world_change`, `spirit_grounds_mini_world_change`, `the_fire_feathered_serpent_world_change`, `tibia_anniversary`, `torch_quest`, `venore_daily_tasks_quest`, `voodoo_doll_quest`, `war_against_the_hive_quest`, `warpath_mini_world_change`.

**Terminal completion (68)**

`20_years_a_cook_quest`, `a_pirate_s_death_to_me`, `annual_autumn_vintage`, `asura_palace_quest`, `bank_robbery_mini_world_change`, `bewitched`, `braindeath_quest`, `cartography_101_quest`, `chakoya_iceberg_mini_world_change`, `child_of_destiny_quest`, `citizen_of_issavi_outfits_quest`, `demon_s_lullaby`, `demon_wars_world_change`, `devovorga_s_essence_mini_world_change`, `down_the_drain_mini_world_change`, `draccoon_herald_outfits_quest`, `dragon_slayer_outfits_quest`, `elvenbane_quest`, `fire_from_the_earth_mini_world_change`, `hive_born_world_change`, `hive_outpost_mini_world_change`, `illuminated_warrior_outfits_quest`, `insectoid_invasion_world_change`, `insectoid_outfits_quest`, `jungle_camp_mini_world_change`, `kingdom_of_kormarak_quest`, `kingsday_mini_world_change`, `kissing_a_pig_quest`, `last_creep_standing`, `lumberjack_mini_world_change`, `magic_sword_quest`, `make_believe_quest`, `mastermind_potion_quest`, `measuring_tibia_quest`, `mystery_of_the_valley_quest`, `nimmersatt_s_lair`, `nomads_land_quest`, `nomads_mini_world_change`, `noodles_is_gone_mini_world_change`, `orcsoberfest`, `poacher_caves_mini_world_change`, `podzilla_quest`, `rathleton_quest`, `ravenous_madness_quest`, `rise_of_devovorga`, `river_runs_deep_mini_world_change`, `rootwalker_outfits_quest`, `royal_bounacean_advisor_outfits_quest`, `shards_of_a_broken_moon_quest`, `small_ruby_quest`, `small_sapphire_quest`, `spider_nest_mini_world_change`, `spirit_grounds_mini_world_change`, `spring_into_life`, `the_colours_of_magic`, `the_fire_feathered_serpent_world_change`, `the_great_expedition`, `the_lightbearer`, `the_repenters_quest`, `tibia_anniversary`, `top_of_the_city_quest`, `torch_quest`, `twisted_waters_world_change`, `venore_daily_tasks_quest`, `voodoo_doll_quest`, `war_against_the_hive_quest`, `warpath_mini_world_change`, `waterskin_of_mead_quest`.

### Reward delivery kinds

**Item (36)**

`a_pirate_s_death_to_me`, `annual_autumn_vintage`, `asura_palace_quest`, `bank_robbery_mini_world_change`, `braindeath_quest`, `child_of_destiny_quest`, `elvenbane_quest`, `kingdom_of_kormarak_quest`, `kissing_a_pig_quest`, `last_creep_standing`, `magic_sword_quest`, `mastermind_potion_quest`, `mystery_of_the_valley_quest`, `nimmersatt_s_lair`, `nomads_land_quest`, `nomads_mini_world_change`, `noodles_is_gone_mini_world_change`, `podzilla_quest`, `ravenous_madness_quest`, `rise_of_devovorga`, `river_runs_deep_mini_world_change`, `shards_of_a_broken_moon_quest`, `small_ruby_quest`, `small_sapphire_quest`, `spring_into_life`, `the_colours_of_magic`, `the_great_expedition`, `the_lightbearer`, `the_repenters_quest`, `tibia_anniversary`, `top_of_the_city_quest`, `torch_quest`, `twisted_waters_world_change`, `venore_daily_tasks_quest`, `voodoo_doll_quest`, `waterskin_of_mead_quest`.

**Achievement (26)**

`bank_robbery_mini_world_change`, `cartography_101_quest`, `citizen_of_issavi_outfits_quest`, `demon_s_lullaby`, `demon_wars_world_change`, `devovorga_s_essence_mini_world_change`, `down_the_drain_mini_world_change`, `fire_from_the_earth_mini_world_change`, `insectoid_outfits_quest`, `kingsday_mini_world_change`, `kissing_a_pig_quest`, `last_creep_standing`, `lumberjack_mini_world_change`, `measuring_tibia_quest`, `nomads_mini_world_change`, `noodles_is_gone_mini_world_change`, `orcsoberfest`, `rathleton_quest`, `rise_of_devovorga`, `river_runs_deep_mini_world_change`, `royal_bounacean_advisor_outfits_quest`, `shards_of_a_broken_moon_quest`, `spider_nest_mini_world_change`, `the_colours_of_magic`, `the_lightbearer`, `warpath_mini_world_change`.

**Outfit (12)**

`20_years_a_cook_quest`, `citizen_of_issavi_outfits_quest`, `draccoon_herald_outfits_quest`, `dragon_slayer_outfits_quest`, `illuminated_warrior_outfits_quest`, `insectoid_outfits_quest`, `measuring_tibia_quest`, `orcsoberfest`, `podzilla_quest`, `rootwalker_outfits_quest`, `royal_bounacean_advisor_outfits_quest`, `war_against_the_hive_quest`.

**Access (10)**

`20_years_a_cook_quest`, `hive_born_world_change`, `hive_outpost_mini_world_change`, `insectoid_invasion_world_change`, `lumberjack_mini_world_change`, `make_believe_quest`, `poacher_caves_mini_world_change`, `rathleton_quest`, `spirit_grounds_mini_world_change`, `the_fire_feathered_serpent_world_change`.

**Experience (6)**

`bewitched`, `chakoya_iceberg_mini_world_change`, `noodles_is_gone_mini_world_change`, `the_repenters_quest`, `venore_daily_tasks_quest`, `war_against_the_hive_quest`.

**Explicit no reward (1)**

`jungle_camp_mini_world_change`.

## Server handoff · native lowering in donor definitions

Among the 241 `waiting_data` records, 225 have an explicit native lowering hold. These source-profile holds remain in place after data reconciliation. Quest keys here use the `oteryn:quest.` prefix. The authored group and its trigger and reward kinds are listed in the [68-definition handoff](#server-handoff--68-waiting-native-bindings-definitions).

### Quest progress and interaction lowering (179)

`25_years_of_tibia_quest`, `a_father_s_burden_quest`, `a_piece_of_cake`, `a_pirates_tail`, `adventurers_guild`, `adventures_of_galthen_quest`, `afflicted_outfits_quest`, `an_uneasy_alliance_quest`, `ancient_aucar_outfits_quest`, `assassin_outfit`, `awash_world_change`, `barbarian_arena_quest`, `barbarian_test`, `battle_mage_outfits_quest`, `between_the_lines_quest`, `bigfoot_s_burden_quest`, `blood_brothers_quest`, `bloody_tusks_quest`, `bored_mini_world_change`, `brotherhood_outfits_quest`, `cave_explorer_outfits_quest`, `chayenne_realm`, `children_of_the_revolution_quest`, `chyllfroest_mini_world_change`, `citizen_outfits_quest_on_rook`, `cradle_of_monsters`, `crystal_warlord_outfits_quest`, `cults_of_tibia_quest`, `dangerous_depths_quest`, `dawnport_quest`, `decaying_defender_outfits_quest`, `deeplings_worldchange`, `demon_oak`, `demon_outfits_quest`, `desert_dungeon_quest`, `dream_warden_outfits_quest`, `dream_warrior_outfits_quest`, `dreamer_s_challenge_quest`, `druid_outfits_quest_on_rook`, `elemental_spheres_quest`, `elementalist_outfits_quest`, `factions`, `falconer_outfits_quest`, `feaster_of_souls_quest`, `feral_trappers_quest`, `festive_outfits_quest`, `fiend_slayer_outfits_quest`, `fire_fighter_outfits_quest`, `forgotten_knowledge_quest`, `formal_dress_outfits_quest`, `formogar_mine_hoist`, `friends_and_traders`, `fury_gates_mini_world_change`, `giant_smithhammer_quest`, `glooth_engineer_outfits_quest`, `goblin_merchant_quest`, `golden_outfits_quest`, `grave_danger_quest`, `grimvale_mini_world_change`, `grimvale_quest`, `hand_of_the_inquisition_outfits_quest`, `heart_of_destruction_quest`, `hero_of_rathleton_quest`, `horse_station_world_change`, `hot_cuisine_quest`, `hunting_for_tokens`, `hydra_egg_quest`, `illuminator_outfit_quest`, `illuminator_outfits_quest`, `in_service_of_yalahar_quest`, `killing_in_the_name_of_quest`, `kilmaresh_quest`, `krailos_quest`, `life_ring_quest`, `lions_rock`, `liquid_black_quest`, `machinery_of_war_quest`, `makeshift_warrior_outfits_quest`, `marlin_trophy_quest`, `newhaven_quest`, `nightmare_isles_mini_world_change`, `nightmare_outfits_quest`, `no_rest_for_the_wicked_quest`, `nobleman_outfits_quest`, `obsidian_knife_quest`, `opticording_sphere_quest`, `oramond_quest`, `oriental_outfits_quest`, `oriental_trader_mini_world_change`, `outfit_and_addon_quests`, `overhunting_world_change`, `pick_quest`, `pilgrimage_of_ashes`, `poltergeist_outfits_quest`, `primal_ordeal_quest`, `rapier_quest`, `rascoohan_outfits_quest`, `revenant_outfits_quest`, `rift_warrior_outfits_quest`, `roshamuul_quest`, `rotten_blood_quest`, `rottin_wood_and_the_married_men_quest`, `royal_costume_outfits_quest`, `sam_s_old_backpack_quest`, `sanctuary_of_the_lizard_god`, `sea_of_light_quest`, `secret_service_quest`, `serpentine_tower_quest`, `shadows_of_yalahar_quest`, `sinatuki_quest`, `skull_of_ratha`, `small_health_potion`, `soil_guardian_outfits_quest`, `soul_war_quest`, `spike_task`, `spirithunters_quest`, `stampede_mini_world_change`, `steal_from_thieves_quest`, `steamship_world_change`, `swamp_fever_world_change`, `targuna_quest`, `thais_lighthouse_quest`, `thawing_mini_world_change`, `the_ancient_tombs_quest`, `the_ape_city_quest`, `the_beginning_quest`, `the_cursed_crystal`, `the_djinn_war_efreet_faction`, `the_djinn_war_marid_faction`, `the_dream_courts_quest`, `the_explorer_society_quest`, `the_first_dragon_quest`, `the_gravedigger_of_drefia_quest`, `the_hidden_city_of_beregar_quest`, `the_hunt_for_the_sea_serpent`, `the_ice_islands_quest`, `the_inquisition_quest`, `the_isle_of_evil_quest`, `the_mages_tower_world_change`, `the_mummys_curse_world_change`, `the_new_frontier_quest`, `the_order_of_the_lion_quest`, `the_order_of_the_stag_quest`, `the_outlaw_camp_quest`, `the_paradox_tower_quest`, `the_postman_missions_quest`, `the_queen_of_the_banshees_quest`, `the_rookie_guard_quest`, `the_roost_of_the_graveborn_quest`, `the_scatterbrained_sorcerer_quest`, `the_secret_library_quest`, `the_shattered_isles_quest`, `the_spirit_will_get_you_quest`, `the_tainted_soul`, `the_thieves_guild_quest`, `the_travelling_trader_quest`, `the_ultimate_challenges`, `the_way_of_the_monk_quest`, `the_white_raven_monastery_quest`, `their_masters_voice`, `thornfire_world_change`, `threatened_dreams_quest`, `tibia_tales`, `tinder_box_quest_chyllfroest`, `too_hot_to_handle_quest`, `tower_defence_quest`, `treasure_hunt_quest`, `treasure_island_quest`, `troll_sabotage_quest`, `tutorial`, `twenty_miles_beneath_the_sea_quest`, `unnatural_selection_quest`, `warmaster_outfits_quest`, `wayfarer_outfits_quest`, `what_a_foolish_quest`, `winterlight_solstice`, `within_the_tides_quest`, `wrath_of_the_emperor_quest`, `yalaharian_outfits_quest`.

### Reward claim lowering (59 quests)

Claim targets use the `canary:reward-claim/` prefix. Each target below is the exact source key in a lowering hold.

| Quest key suffix | Source claim key suffixes |
| --- | --- |
| `barbarian_arena_quest` | `quest/u8_0/barbarian_arena/reward_greenhorn_bp`, `quest/u8_0/barbarian_arena/reward_greenhorn_present`, `quest/u8_0/barbarian_arena/reward_scrapper_bp`, `quest/u8_0/barbarian_arena/reward_scrapper_present`, `quest/u8_0/barbarian_arena/reward_warlord_bp`, `quest/u8_0/barbarian_arena/reward_warlord_present` |
| `bear_room_quest` | `kv/bear_chest1`, `quest/key/id4601` |
| `behemoth_quest` | `kv/behemothquest1` |
| `berserk_potion_quest` | `quest/u8_0/shardsof_ancient_winters/helheim` |
| `berserker_treasure_quest` | `quest/u6_4/berserker_treasure/rewards/white_pearls` |
| `black_knight_quest` | `quest/key/id5010` |
| `dark_trails_quest` | `quest/u10_50/dark_trails/reward05_gloth_and_belongings`, `quest/u10_50/dark_trails/reward10_gloth_and_belongings` |
| `dawnport_quest` | `quest/key/id0010` |
| `dead_archer_quest` | `kv/deadarcher` |
| `deeper_fibula_quest` | `quest/key/id3980` |
| `desert_dungeon_quest` | `kv/desert2` |
| `devil_helmet_quest` | `quest/key/id3610`, `quest/key/id3667` |
| `draconia_quest` | `kv/draconia1`, `kv/draconia2`, `quest/key/id3002`, `quest/key/id3008` |
| `dragon_corpse_quest` | `kv/dragoncorpse` |
| `dragon_tower_quest` | `quest/u7_1/dragon_tower/rewards/backpack1`, `quest/u7_1/dragon_tower/rewards/backpack2` |
| `dreamer_s_challenge_quest` | `quest/u7_9/dreamers_challenge/bplong_sword`, `quest/u7_9/dreamers_challenge/chest_book`, `quest/u7_9/dreamers_challenge/chests_wine` |
| `emperor_s_cookies_quest` | `quest/key/id3800`, `quest/key/id3802`, `quest/u6_1/emperors_cookies/rewards/cookies` |
| `fanfare_quest` | `quest/key/id3520` |
| `fire_axe_quest` | `kv/fireaxe1` |
| `fishing_box_quest` | `quest/u8_0/fishing_box` |
| `frost_dragon_quest` | `quest/u8_0/shardsof_ancient_winters/okolnir` |
| `geomancer_quest` | `kv/geomancer` |
| `ghoul_room_quest` | `quest/key/id3600` |
| `goblin_temple_quest` | `kv/goblintemple`, `kv/goblintemple2` |
| `inukaya_quest` | `quest/u8_0/shardsof_ancient_winters/inukaya` |
| `iron_helmet_quest` | `kv/ironhelmet` |
| `katana_quest` | `quest/key/id4603` |
| `life_ring_quest` | `kv/lifering` |
| `lion_trophy_quest` | `quest/u8_0/shardsof_ancient_winters/formorgar_mines` |
| `longsword_quest` | `kv/longsword3` |
| `medusa_shield_quest` | `quest/u7_3/the_medusa_quest` |
| `minotaur_hell_quest` | `kv/minohell2` |
| `orc_shaman_quest` | `kv/orcshaman` |
| `ornamented_shield_quest` | `kv/ornamentedshield`, `quest/pre_u6_0/ornamented_shield/rewards/ornamented_shield` |
| `panpipe_quest` | `kv/panpipe`, `quest/key/id4055` |
| `parchment_room_quest` | `quest/u7_2/parchment_room/bag` |
| `poison_daggers_quest` | `kv/poisondaggers` |
| `power_bolts_quest` | `kv/powerbolt1`, `kv/powerbolt2` |
| `present_quest` | `kv/present_box` |
| `scale_armor_quest` | `kv/scalearmor` |
| `secret_service_quest` | `quest/u8_1/secret_service/lottery_ticket` |
| `shaman_treasure_quest` | `kv/shamantreasure` |
| `short_sword_quest` | `kv/shortswordbook` |
| `silver_brooch_quest` | `kv/silverbrooch` |
| `skeleton_decoration_quest` | `quest/u8_0/shardsof_ancient_winters/tyrsung` |
| `steel_helmet_quest` | `kv/steelhelmet4` |
| `strong_potions_quest` | `quest/u8_1/strong_potions/reward` |
| `the_annihilator_quest` | `quest/u7_24/the_annihilator/reward` |
| `the_hidden_city_of_beregar_quest` | `quest/u8_4/the_hidden_city_of_beregar/bpthe_undeath_stare` |
| `the_ice_islands_quest` | `quest/u8_0/the_ice_islands/formorgar_glacier_chest`, `quest/u8_0/the_ice_islands/formorgar_glacier_skeleton` |
| `the_inquisition_quest` | `crystalserver:reward-claim/quest/u8_2/the_inquisition_quest/reward_room_text` |
| `the_pits_of_inferno_quest` | `quest/key/id3700`, `quest/u7_9/the_pits_of_inferno/chest_tible`, `quest/u7_9/the_pits_of_inferno/corpse_book`, `quest/u7_9/the_pits_of_inferno/corpse_pirate_bp`, `quest/u7_9/the_pits_of_inferno/reward_chest_bp` |
| `the_secret_library_quest` | `quest/key/id0909`, `quest/u11_80/the_secret_library/falcon_bastion/chests_timer/coast`, `quest/u11_80/the_secret_library/falcon_bastion/chests_timer/island`, `quest/u11_80/the_secret_library/falcon_bastion/chests_timer/lower_bastion`, `quest/u11_80/the_secret_library/falcon_bastion/chests_timer/shortcut`, `quest/u11_80/the_secret_library/falcon_bastion/chests_timer/throne_hall`, `quest/u11_80/the_secret_library/falcon_bastion/chests_timer/underground_bastion` |
| `the_thieves_guild_quest` | `quest/u8_2/the_thieves_guild_quest/reward_book` |
| `triangle_tower_quest` | `kv/triangletower` |
| `vampire_shield_quest` | `kv/vampireshield1` |
| `waterfall_quest` | `quest/u8_1/waterfall_quest` |
| `what_a_foolish_quest` | `quest/u8_1/what_afoolish_quest/bag_book_knife` |
| `wrath_of_the_emperor_quest` | `quest/u8_6/wrath_of_the_emperor/chest_bag` |

## Reconciliation overlay

The quest generator can apply reviewed `OTERYN_QUEST_DATA_RECONCILE/v1` packets after validating the historical 242 SOURCE keys and core digests. The production packet directory is empty on this branch. The fixtures exercise readiness promotion and preservation of unresolved and native holds. [Packet contract](../../../tools/content-schema/quest-authoring/README.md#reviewed-data-reconciliation)

## Delivery scope

Zero definitions were imported or promoted. All 241 waiting-data definitions remain outstanding. The 68 authored definitions are deferred to the Server session. The exact-match gaps produced zero additional standalone quest definitions.
