# Quest cue audit, middle third

PRESENT | DIFFERENT | MISSING | NO_ACTION | NOT_PLAYER | UNSURE
---:|---:|---:|---:|---:|---:
271 | 131 | 401 | 368 | 26 | 0

Crystalserver `201189f871d23597b82caf88fd611454a2ddefb8`, hits 951–1900 of 2,850 in C path order. The 950 locations yield 1,197 rows after expanding tables, including five golem salvage outcomes. New counts cover previously uncertain locations. The charge generator recheck also moved two former gaps to PRESENT and one to DIFFERENT.

## Static recheck

- Quest items pass through `item_use/from_memory.rs:112` to their owners. Checked carried replies and magic at `quest_tool_use.rs:239,265`, system chat at `chat_intent.rs:343`, and the client readers in `text_messages.rs:107`, `speech_bubbles.rs:78`, `scene.rs:43` and interaction `protocol.rs:279`. Generic use results cannot supply the rod outcome, soul conversion message or chest contents.
- Rechecked both travel legs, refusal returns, native overrides and scripts. The Yalahar charge script emits speech and magic. The remaining gaps lack the relevant branch fields. Shared trial ejection and admission flash only the destination. Occupancy and machine replies use separate branches.
- Checked reward draws, claim refresh and completion notices. Timira uses fixed per-use data. Forgemaster and Soul War claims return dispositions. Soulpit completion has a separate publisher.
- Checked alternate kill and fight publishers. Spike has dedicated feedback. Arena victory speech stays in the unused death plan. King Zelos advances without staged cues. The live Sirs rules emit dialogue and healing magic. Count Vlarkorth shield rules appear only in the fixture.

## Gaps by cause

Total | New | Missing | Different | Cause | Change site
---:|---:|---:|---:|---|---
57 | 21 | 57 | 0 | Travel callbacks omit magic effects | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4147`
26 | 0 | 26 | 0 | Shared trial omits portal effects | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:209`
25 | 0 | 25 | 0 | Soul core conversion returns only a disposition | `crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit.rs:306`, `crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit.rs:303`
22 | 22 | 22 | 0 | Quest callback omits branch feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`, `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446`
20 | 0 | 20 | 0 | Soul War chest returns only a disposition | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/soul_war_reward.rs:315`
19 | 0 | 0 | 19 | Timira chests use fixed text | `content/quests/authored-bindings/within_the_tides_journey.json:4772`
18 | 18 | 18 | 0 | Arena projection omits fight and victory cues | `crates/gameplay/dispatch-quests/src/gameplay_transport/arena_match.rs:900`, `crates/gameplay/dispatch-quests/src/gameplay_transport/arena_match.rs:1142`
16 | 16 | 16 | 0 | Object callbacks omit magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4115`
15 | 15 | 15 | 0 | Death objectives omit quest feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_kills.rs:206`
12 | 12 | 12 | 0 | Forgemaster claims ignore reward replies | `crates/gameplay/dispatch-items/src/gameplay_transport/native_claim_reward.rs:317`
12 | 12 | 12 | 0 | King Zelos phase changes have no cue dispatch | `crates/gameplay/dispatch-quests/src/gameplay_transport/encounter_phases.rs:889`
12 | 0 | 4 | 8 | Shared machine feedback ignores the activation state | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:197`
10 | 0 | 10 | 0 | Arbaziloth rod loses shield outcome | `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/arbaziloth_rod.rs:168`
9 | 9 | 9 | 0 | Fire bug quest callbacks omit local cues | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4115`, `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:265`
9 | 9 | 5 | 4 | Music sheets use numbered feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:1093`
8 | 8 | 0 | 8 | Ancient Feud combines admission failures | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1266`
8 | 8 | 0 | 8 | Lion inscriptions compress the translation | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
8 | 0 | 0 | 8 | Shared trial combines occupied and unpowered refusals | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:226`
7 | 7 | 7 | 0 | Azerus fight rules omit gate and cleanup cues | `crates/gameplay/dispatch-core/src/gameplay_transport/encounter_phases/boss_room.rs:2169`
7 | 0 | 0 | 7 | Occupied boss portals use text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:619`
6 | 6 | 6 | 0 | Boss room carry omits arrival magic | `crates/gameplay/dispatch-core/src/gameplay_transport/encounter_phases.rs:1194`
6 | 6 | 6 | 0 | Kilmaresh portals omit refusal text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1265`
6 | 6 | 6 | 0 | Mini-boss refusals omit return magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1254`
6 | 0 | 0 | 6 | Success speech sent as quest feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
6 | 6 | 6 | 0 | Tower phase changes omit mage cues | `crates/gameplay/world-change/src/counter.rs:1067`
5 | 5 | 5 | 0 | Arbaziloth phase returns no scene cues | `crates/gameplay/dispatch-quests/src/gameplay_transport/encounter_phases.rs:916`
5 | 5 | 0 | 5 | Golem salvage uses alternate outcome lines | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use/corpse_transform.rs:48`
5 | 0 | 0 | 5 | Mound outcomes use replacement text | `content/quests/world-callbacks/spike-objectives.json:382`
5 | 5 | 3 | 2 | Resonance chamber drops conditional feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
5 | 5 | 4 | 1 | Sacrificial plate collapses access stages | `crates/gameplay/quests/src/quest/rotten_blood.rs:117`
5 | 5 | 5 | 0 | Spider room only flashes on arrival | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1254`, `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:2737`
4 | 0 | 4 | 0 | Arbaziloth fire has no presentation | `crates/gameplay/dispatch-core/src/gameplay_transport/encounter_phases.rs:1081`
4 | 4 | 4 | 0 | Doomforge portal moves silently | `crates/gameplay/world/src/map/floor.rs:1012`
4 | 4 | 4 | 0 | Encounter transfers omit departure flashes | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:2507`
4 | 0 | 4 | 0 | Forgemaster departure discards the phase result | `crates/gameplay/dispatch-quests/src/gameplay_transport/encounter_phases.rs:916`
4 | 0 | 0 | 4 | Gathering callbacks use alternate success text | `content/quests/world-callbacks/r4_kilmaresh.json:162`, `content/quests/world-callbacks/r4_kilmaresh.json:206`, `content/quests/world-callbacks/roshamuul.json:453`, `content/quests/world-callbacks/roshamuul.json:508`
4 | 4 | 4 | 0 | Lion steps omit magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4115`
4 | 4 | 4 | 0 | Offering handler only reports cooldown | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter.rs:78`
4 | 4 | 4 | 0 | Replica portal guards omit both effects | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/script_actors.rs:810`
4 | 0 | 2 | 2 | Root harvesting uses fixed reward data | `content/quests/world-callbacks/oramond-native-roots.json:5`
4 | 4 | 3 | 1 | Silvered trap deployment changes feedback | `content/quests/questpc7-world-callbacks.json:13048`, `content/quests/questpc7-world-callbacks.json:13095`
4 | 4 | 4 | 0 | Spike tool rejects without donor cancel | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:2655`
4 | 4 | 0 | 4 | World Devourer announcements use text | `crates/gameplay/dispatch-core/src/gameplay_transport/encounter_phases/boss_room.rs:2158`
3 | 3 | 3 | 0 | Annihilator admission omits party refusals | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:1574`
3 | 3 | 0 | 3 | Ape City lever rewrites speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446`
3 | 0 | 1 | 2 | Blue pollen uses a fixed reward message | `content/quests/world-callbacks/r4_dark_trails_pollen.json:5`
3 | 3 | 3 | 0 | Lion trial bindings clear magic | `crates/gameplay/quests/src/quest/lions_rock.rs:66`
3 | 3 | 3 | 0 | Ram use has no specific refusals | `crates/gameplay/dispatch-quests/src/gameplay_transport/mount_taming/quest_objects.rs:534`
3 | 3 | 3 | 0 | Rathleton access checks omit speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1265`
3 | 3 | 0 | 3 | Secret Service speech becomes feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:239`, `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
3 | 3 | 3 | 0 | Spirit samples omit green magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:1094`
3 | 3 | 0 | 3 | Spirit samples use shorter text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:239`
3 | 3 | 3 | 0 | Survey refusals omit cancel text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/survey.rs:201`
3 | 3 | 3 | 0 | Timira water omits use effects | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:316`
3 | 0 | 3 | 0 | Trial timeout relocates silently | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:71`
2 | 2 | 0 | 2 | Crystal bell uses alternate portal data | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/temporary_portal.rs:143`, `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/temporary_portal.rs:144`
2 | 0 | 2 | 0 | Egg callbacks omit progress feedback | `content/quests/world-callbacks/r4_targuna.json:130`
2 | 2 | 2 | 0 | Feroxa changes form without poff | `crates/gameplay/dispatch-quests/src/gameplay_transport/raid_live.rs:458`
2 | 2 | 0 | 2 | Ghost detector shortens presence messages | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:1093`
2 | 2 | 0 | 2 | Glowing marks rewrite status | `crates/gameplay/dispatch-movement/src/gameplay_transport/paced_movement/step_in_effect.rs:217`
2 | 2 | 2 | 0 | Grave Danger immunity has no block flash | `crates/gameplay/dispatch-core/src/gameplay_transport/encounter_phases/grave_danger.rs:96`
2 | 2 | 0 | 2 | Heart levers use the default occupied reply | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:619`
2 | 2 | 2 | 0 | Herald fight omits immunity and escape magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/herald_fire_fields.rs:196`
2 | 2 | 0 | 2 | Investigation callbacks rewrite success text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
2 | 2 | 0 | 2 | Lion rewards rewrite text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
2 | 0 | 0 | 2 | Liquid Black ladder uses giant ice | `content/quests/world-callbacks.json:13511`
2 | 0 | 2 | 0 | Maxxen shortcut carries no messages | `content/quests/questpc7-world-callbacks.json:7544`
2 | 2 | 2 | 0 | Net placement lacks speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4193`
2 | 2 | 2 | 0 | Prepared bucket has no conversion cues | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1092`
2 | 2 | 2 | 0 | Quest survey has no task cancellation | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:917`
2 | 2 | 2 | 0 | Rotten area damage omits magic | `crates/gameplay/dispatch-monsters/src/gameplay_transport/rotten_blood_callbacks/advanced/effects.rs:76`
2 | 2 | 2 | 0 | Serpentine torch lacks magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4115`
2 | 0 | 2 | 0 | Sewer repairs have no speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4193`
2 | 2 | 2 | 0 | Soul War tool cooldown drops wait time | `crates/gameplay/dispatch-quests/src/gameplay_transport/item_use/soul_war_source.rs:1102`
2 | 2 | 2 | 0 | Soulpit entry lacks specific notices | `crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit/entry.rs:272`
2 | 2 | 1 | 1 | Spirit gravestone simplifies speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4196`
2 | 2 | 0 | 2 | Thief chest uses alternate text | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
2 | 2 | 0 | 2 | Timira water uses text instead of speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
2 | 2 | 2 | 0 | Tomb carried-step branch omits effects | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:1791`
2 | 2 | 2 | 0 | Trial cleanup omits boss-death effects | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:69`
2 | 2 | 2 | 0 | Zelos portal excludes arrival magic | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/effects.rs:424`
1 | 1 | 1 | 0 | Bakragore loss has no taint notice | `crates/gameplay/quests/src/quest/rotten_blood.rs:545`
1 | 1 | 0 | 1 | Catacomb gate rewrites refusal | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1266`
1 | 0 | 0 | 1 | Charge refusal uses system feedback | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/script_actors.rs:786`
1 | 1 | 0 | 1 | Golem core rewrites delivery speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
1 | 1 | 0 | 1 | Grizzly entry rewrites instructions | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`
1 | 1 | 1 | 0 | Grizzly gate omits rejection flash | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1254`
1 | 0 | 0 | 1 | Koshei callback uses alternate dialogue | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/definition_target.rs:406`
1 | 1 | 1 | 0 | Magma Bubble death omits exit timer | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_batch3_c.rs:25`
1 | 1 | 1 | 0 | Merchant net placement omits stones | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4147`
1 | 1 | 0 | 1 | Piano gate rewrites refusal | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446`
1 | 1 | 0 | 1 | Putrefactory uses text for cancellation | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446`
1 | 1 | 1 | 0 | Rotten portal creation lacks a flash | `crates/gameplay/dispatch-quests/src/gameplay_transport/rotten_blood_callbacks/advanced/portals.rs:41`
1 | 1 | 0 | 1 | Soul War reward gate rewrites refusal | `crates/gameplay/dispatch-quests/src/gameplay_transport/soul_war_world.rs:213`
1 | 0 | 0 | 1 | Step refusals use text for speech | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1266`
1 | 1 | 1 | 0 | Timira chest omits failure poff | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4115`
1 | 1 | 1 | 0 | Timira death timer lacks announcement | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timira.rs:56`
