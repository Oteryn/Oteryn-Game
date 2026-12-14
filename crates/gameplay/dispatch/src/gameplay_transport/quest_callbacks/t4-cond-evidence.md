# Quest condition and creature removal evidence

Target game version 15.30. The pinned server sources below are OTS hypotheses. The
wiki cross-checks establish player-visible behavior. Lua arguments supply the exact
fixture parameters where the wikis give no numeric values.

- Condition delegation follows Crystal's `Creature:addCondition` cloning and
  `Creature:removeCondition` type selection. Oteryn uses the existing Player
  condition store and its conflict, expiry and suppression rules. The new
  removal form selects an Oteryn condition kind. Crystal's condition ID, sub-ID
  and force parameters are outside this slice.
  [Crystal 201189f8, creature_functions.cpp:777–815](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/functions/creatures/creature_functions.cpp#L777-L815)
  [Canary 47dfd51f, creature_functions.cpp:768–806](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/src/lua/functions/creatures/creature_functions.cpp#L768-L806)
- Bigfoot's Burden g-rays apply a skeleton outfit, look type **33**, for
  **2,000 ms**. Both donors agree. The BR API revision describes the Skeleton
  transformation during the g-ray recruitment test. The English archived revision
  from 2025-10-06 describes it as brief. The Oteryn spell appearance registry
  already qualifies the Skeleton look; production callback effects require
  current appearance membership.
  [Crystal movement lines 23–37](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/bigfoot_burden/movements_task_x_ray.lua#L23-L37)
  [Canary movement lines 23–37](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/bigfoot_burden/movements_task_x_ray.lua#L23-L37)
  [BR API revision 416182](https://www.tibiawiki.com.br/api.php?action=query&prop=revisions&revids=416182&rvprop=ids%7Ccontent&format=json)
  [English spoiler, Recruitment](https://tibia.fandom.com/wiki/Bigfoot%27s_Burden_Quest/Spoiler#Recruitment)
- Administrative removal delegates to the Channel's exact-generation creature
  owner. The Crystal and Canary Drume cleanup scripts select monsters on one floor.
  Center **(32439, 32523, 7)** with extents **22 × 16** yields inclusive bounds
  **(32417, 32507, −7)** through **(32461, 32539, −7)** in Oteryn coordinates.
  Both wikis corroborate the Drume battlefield and the Lion and Usurper squads.
  The English archived revision from 2025-04-05 also describes squad members
  disappearing; the wiki guides contain no exact room bounds or entry cleanup
  algorithm. The BR API revision is 372145.
  [Crystal Drume config and removal](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_order_of_lion_quest/action_drume.lua#L13-L17)
  [Crystal Drume entry loop](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/the_order_of_lion_quest/action_drume.lua#L84-L89)
  [Canary Drume config](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/the_order_of_lion/action-drume.lua#L13-L17)
  [Canary Drume entry loop](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/the_order_of_lion/action-drume.lua#L76-L81)
  [BR API revision 372145](https://www.tibiawiki.com.br/api.php?action=query&prop=revisions&revids=372145&rvprop=ids%7Ccontent&format=json)
  [English spoiler, Drume](https://tibia.fandom.com/wiki/The_Order_of_the_Lion_Quest/Spoiler#Drume)
- Area and species-list bounds follow the existing Quest clear-area limit and
  `MAX_EFFECTS`; these are engine admission limits. Condition source keys and
  catalog revisions follow existing Oteryn condition and appearance owners.

## Quest admission status

The new fields are available on committed Player USE and STEP world callbacks.
The triage snapshot contains 32 distinct quest rows across the two owner tags.
All 32 still list bespoke work. Callback generation and registry publication
are outside the lane's owned paths. No quest row was promoted in this change.
Target-bound creature actions, monster/death hooks, multi-effect conditions,
and sourced poison schedules still need lowering for the rows that use them.
The affected rows from the triage snapshot are listed below.

- `canary:quest/barbarian_arena_quest`
- `canary:quest/barbarian_test`
- `canary:quest/bigfoot_s_burden_quest`
- `canary:quest/blood_brothers_quest`
- `canary:quest/cults_of_tibia_quest`
- `canary:quest/dangerous_depths_quest`
- `canary:quest/ferumbras_ascension_quest`
- `canary:quest/forgotten_knowledge_quest`
- `canary:quest/grave_danger_quest`
- `canary:quest/grimvale_mini_world_change`
- `canary:quest/grimvale_quest`
- `canary:quest/heart_of_destruction_quest`
- `canary:quest/in_service_of_yalahar_quest`
- `canary:quest/no_rest_for_the_wicked_quest`
- `canary:quest/rotten_blood_quest`
- `canary:quest/rottin_wood_and_the_married_men_quest`
- `canary:quest/secret_service_quest`
- `canary:quest/shadows_of_yalahar_quest`
- `canary:quest/soul_war_quest`
- `canary:quest/spike_task`
- `canary:quest/the_ancient_tombs_quest`
- `canary:quest/the_dream_courts_quest`
- `canary:quest/the_first_dragon_quest`
- `canary:quest/the_hidden_city_of_beregar_quest`
- `canary:quest/the_ice_islands_quest`
- `canary:quest/the_order_of_the_lion_quest`
- `canary:quest/the_rookie_guard_quest`
- `canary:quest/the_secret_library_quest`
- `canary:quest/the_thieves_guild_quest`
- `canary:quest/the_ultimate_challenges`
- `canary:quest/tibia_tales`
- `canary:quest/what_a_foolish_quest`
- `canary:quest/wrath_of_the_emperor_quest`
