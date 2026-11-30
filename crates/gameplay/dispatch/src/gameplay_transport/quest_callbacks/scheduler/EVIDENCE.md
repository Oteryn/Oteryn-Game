# Quest scheduler evidence (15.30)

- Crystal `201189f871d23597b82caf88fd611454a2ddefb8` and Canary
  `47dfd51f45280a59a1d3e50ba7edd573d7234446` are OTS hypotheses for Global
  behavior. Both clamp `addEvent` to 100 ms and register it in process memory.
  Both remove the pending registration before invocation, allow cancellation
  before invocation, and clear all registrations on environment reset.
  [Crystal registration and cancellation](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/functions/core/game/global_functions.cpp#L705-L755)
  [Crystal reset](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/scripts/lua_environment.cpp#L62-L90)
  [Crystal firing](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/scripts/lua_environment.cpp#L131-L155)
  [Canary registration and cancellation](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/src/lua/functions/core/game/global_functions.cpp#L697-L756)
  [Canary reset](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/src/lua/scripts/lua_environment.cpp#L58-L85)
  [Canary firing](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/src/lua/scripts/lua_environment.cpp#L126-L150)
- The Channel's existing runtime fences and source revision define whether an
  occurrence is still current. The scheduler drops stale registrations before
  dispatch. A new Channel starts with an empty queue. The donor reset behavior
  calls for in-memory scheduling. The existing durable Ancient Tombs timer is
  a separate quest-state effect.
- Paradox Tower already authors the ghoul spawn after 2 seconds and a reset
  after 100 seconds. Both donors agree. TibiaWiki BR's pinned MediaWiki API
  revision confirms the ghoul encounter lasts 100 seconds. The English archived
  spoiler confirms the ghoul appears after using the lever and that the lever
  can be used again after the ghoul disappears. The exact spawn delay comes
  from the pinned donors, as recorded in the existing binding.
  [Crystal](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_paradox_tower/action_third_floor_lever.lua#L11-L28)
  [Canary](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/the_paradox_tower/action_third_floor_lever.lua#L11-L28)
  [BR page 4538, revision 419889](https://www.tibiawiki.com.br/index.php?curid=4538&oldid=419889)
  [English page 3602, revision 1034694](https://tibia.fandom.com/index.php?curid=3602&oldid=1034694)
- For Rottin Wood and the Married Men, Crystal creates the merchants in the
  trigger and schedules cleanup in five minutes. Canary likewise creates them
  during the trigger and schedules cleanup. The BR API revision and English
  archived spoiler confirm the merchant trap and captive-looting sequence.
  They leave these exact cleanup delays unspecified. Spike's shovel source
  likewise creates the creature in the trigger. Oteryn's existing encounter
  spawn deadlines retain their authored values, including next-turn work.
  [Crystal merchant trap](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/rottin_wood_and_married_men/actions_trap.lua#L94-L117)
  [Canary merchant trap](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/rottin_wood_and_married_men/actions_trap.lua#L83-L107)
  [BR page 4500, revision 393934](https://www.tibiawiki.com.br/index.php?curid=4500&oldid=393934)
  [English page 50782, revision 928967](https://tibia.fandom.com/index.php?curid=50782&oldid=928967)
  [Crystal shovel](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/spike_tasks/actions_spirit_shovel.lua#L17-L30)
  [Canary shovel](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/spike_tasks/actions_spirit_shovel.lua#L17-L30)

- Killing in the Name of uses the scheduler for the existing ten-minute boss
  room return. Crystal and Canary both schedule this return from the entering
  step and pass its origin. The BR API and English archived spoiler confirm
  the hunt and boss access sequence. The ten-minute return comes from the
  pinned scripts and the existing hunting-task bindings.
  [Crystal](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/killing_in_the_name_of/movements_boss.lua#L390-L420)
  [Canary](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/killing_in_the_name_of/movements_boss.lua#L390-L420)
  [BR page 31695, revision 416322](https://www.tibiawiki.com.br/index.php?curid=31695&oldid=416322)
  [English page 36696, revision 1206121](https://tibia.fandom.com/index.php?curid=36696&oldid=1206121)

The English live API returned HTTP 402. English cross-checks used the retained
Fandom wikitext archive and the revision IDs in
`tools/content-schema/quest-authoring/samples/wiki-source-all373/source-specs-373.json`.
The wikis describe player-visible behavior. The minimum delay and registration
lifecycle are donor engine semantics.

## Quests unblocked for scheduler authoring

These are the 53 scheduler dependencies in
`tools/content-schema/quest-authoring/samples/gap-triage/triage.json`
(`quests[].owners_needed`). The triage uses older donor pins and supplies
dependency names only. Existing timed encounter and boss-room return bindings use the scheduler.
The remaining per-quest callbacks still need authored effect
bindings with 15.30 source evidence. The callback registry belongs to the content
lanes, so this change adds neither new entities nor new per-quest values.

- `canary:quest/an_uneasy_alliance_quest`
- `canary:quest/barbarian_test`
- `canary:quest/bigfoot_s_burden_quest`
- `canary:quest/blood_brothers_quest`
- `canary:quest/brotherhood_outfits_quest`
- `canary:quest/chayenne_realm`
- `canary:quest/children_of_the_revolution_quest`
- `canary:quest/cults_of_tibia_quest`
- `canary:quest/dangerous_depths_quest`
- `canary:quest/dark_trails_quest`
- `canary:quest/dreamer_s_challenge_quest`
- `canary:quest/elemental_spheres_quest`
- `canary:quest/ferumbras_ascension_quest`
- `canary:quest/forgotten_knowledge_quest`
- `canary:quest/grave_danger_quest`
- `canary:quest/heart_of_destruction_quest`
- `canary:quest/hero_of_rathleton_quest`
- `canary:quest/hidden_threats_quest`
- `canary:quest/in_service_of_yalahar_quest`
- `canary:quest/killing_in_the_name_of_quest`
- `canary:quest/koshei_the_deathless_quest`
- `canary:quest/lions_rock`
- `canary:quest/no_rest_for_the_wicked_quest`
- `canary:quest/oramond_quest`
- `canary:quest/roshamuul_quest`
- `canary:quest/rotten_blood_quest`
- `canary:quest/rottin_wood_and_the_married_men_quest`
- `canary:quest/secret_service_quest`
- `canary:quest/soul_war_quest`
- `canary:quest/the_ancient_tombs_quest`
- `canary:quest/the_ape_city_quest`
- `canary:quest/the_cursed_crystal`
- `canary:quest/the_dream_courts_quest`
- `canary:quest/the_first_dragon_quest`
- `canary:quest/the_ice_islands_quest`
- `canary:quest/the_inquisition_quest`
- `canary:quest/the_mages_tower_world_change`
- `canary:quest/the_new_frontier_quest`
- `canary:quest/the_order_of_the_lion_quest`
- `canary:quest/the_paradox_tower_quest`
- `canary:quest/the_pits_of_inferno_quest`
- `canary:quest/the_queen_of_the_banshees_quest`
- `canary:quest/the_rookie_guard_quest`
- `canary:quest/the_secret_library_quest`
- `canary:quest/the_shattered_isles_quest`
- `canary:quest/the_thieves_guild_quest`
- `canary:quest/threatened_dreams_quest`
- `canary:quest/tibia_tales`
- `canary:quest/tinder_box_quest_chyllfroest`
- `canary:quest/to_blind_the_enemy_quest`
- `canary:quest/what_a_foolish_quest`
- `canary:quest/wrath_of_the_emperor_quest`
- `crystalserver:quest/within_the_tides_quest`
