# BL-q-forgotten · Forgotten Knowledge

Crystal server `201189f871d23597b82caf88fd611454a2ddefb8`, under `data-global/scripts/quests/forgotten_knowledge/`. Donor behavior is OTS_HYPOTHESIS_ONLY. Coverage describes content, not end-to-end playability. A chest alone never establishes a step.

Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` corroborates the cage, desk, birch, fountain, wall, cave and lava scripts byte for byte in `data-otservbr-global/scripts/quests/forgotten_knowledge/`. Crystal controls on differences.

Paths start in `content/quests/`. W means `questpc7-world-callbacks.json`, D means `questpc7-death-objectives.json`. E means `content/encounters/definitions/encounters-00000-00107.json` with zero-based record numbers on its single line. Preserve the selected programme and the compatibility decisions in `docs/agents/tasks/QCX-forgotten-knowledge.md:9-23,33-40`.

F, N and K below are `world-callbacks/r4_forgotten_knowledge.json`, `npc-callbacks/r4_forgotten_knowledge.json` and `native-death-bindings/r4_forgotten_knowledge.json`. S is `authored-bindings/forgotten_knowledge_old_silver_key.json`. Missing means no equivalent behavior to cite.

| Crystal file and lines | Behavior | Ours | Row or remaining need |
| --- | --- | --- | --- |
| actions_bird_cage.lua:1-28 | Catch a cave parrot and release at the tree for credit. | partly | N:5,375,408. The Fury gives the first cage and capture exchanges it. Release needs a single self-targeted exchange at 32737,32117,10 returning the cage and incrementing BirdCounter. The exchange validator excludes self targets. Repeat cage grants need a safe replacement rule. |
| actions_dragonking_zyrtarch.lua:1-86 | Admit five, spawn dragon, soul and four Soulcatchers. | missing | One encounter must span floors 10–12 and enforce individual cooldowns. |
| actions_forbidden_fruit.lua:1-20 | Eat once and grant the Forbidden Fruit achievement. | have | npc-callbacks/forbidden-fruit.json:5 |
| actions_fount.lua:1-13 | Collect one phial of pond water. | have | F:1145–1320. Four placements share the one-time Phial flag. |
| actions_frozen_horror.lua:1-95 | Stage five, summon both forms, egg and icicles, lock and clear room. | missing | Need party cooldown writes and egg phase. |
| actions_girl_picture.lua:1-13 | Consume painting and reveal the key in the drawer. | have | S:39. Carried painting sets the drawer phase. |
| actions_lady_tenebris.lua:1-67 | Admit five, spawn Lady and six random tentacles. | missing | Need random rectangle spawns and per-player cooldown. |
| actions_lantern.lua:1-36 | Toggle lantern and give proximity and key hints. | partly | N:558,590. Both directions exchange one selected lantern. Need distance plus inventory predicates on the reply. Extinguishing uses the item name because carried replies cannot be empty. |
| actions_lloyd.lua:1-85 | Stage five, summon Lloyd and four prisms, expire attempt. | partly | W:16406. Missing per-member 20-hour timestamp. |
| actions_lost_time.lua:1-14 | Feed Lost Time to a Time Waster and remove both. | missing | Need a repeatable live capture that consumes 23729 without a payout or quest write. Reward validation requires a return value or progress mutation. |
| actions_old_desk.lua:1-24 | Take a note once before painting, then retrieve key once. | have | S:78,137,190,238,292–450. Both action 24875 tiles share note and key guards, including repeat replies. |
| actions_plant.lua:1-501 | Plant and water birches, heal tree and open timed portal. | partly | authored-world-callbacks.json:895,2743 and F:5. Timed seed and water forms at 33 sites, counter, bloom and ejection. Need relocation of loose items and non-player occupants, bird release and exact empty-cell clearing. |
| actions_secret_wall.lua:1-19 | Exit wall or enter with lit lantern, key and personal proof. | have | F:2279,2332. Both B3 walls, retained items and key phase. Legacy action exit at world-callbacks.json:8533. |
| actions_servants_mechanism.lua:1-67 | Activate paired ten-minute mechanisms and clean up replicas. | partly | W:16272, W:16315 and D:1454. Need selective cleanup including iron replica chance. |
| actions_the_last_lore_keeper.lua:1-93 | Stage fifteen, start five astral actors and reset shared counters. | missing | Multi-floor party admission, 14-day member timers and shared phase reset. |
| actions_the_thorn_knight.lua:1-77 | Stage five, spawn mounted knight and six random trees. | missing | Need random rectangle spawns and member cooldown. |
| actions_the_time_guardian.lua:1-79 | Stage five and place three Guardian forms. | missing | One encounter must cover floors 13 and 14 with member cooldown. |
| actions_time_machine.lua:1-25 | Travel between two machine floors from exact stance. | missing | USE needs actor tile predicate with teleport and Guardian availability on descent. |
| creaturescripts_astral_glyph_death.lua:1-7 | Spawn Last Lore Keeper on glyph death. | have | E:1 record 87, astral_glyph_death |
| creaturescripts_astral_source.lua:1-31 | Heal or distort source below threshold and expose glyph. | missing | Think hook with shared window, actor swap and health transfer. |
| creaturescripts_bosses_kill.lua:1-52 | Credit damaging players, set boss timers and hatch egg. | partly | K:8–163, D:1204–1392 and E:1 record 55. Damage credit and hatch exist. Need per-death timer writes for all contributors. The donor Thorn reset branch is unreachable after the storage check. |
| creaturescripts_bound_astral_power.lua:1-31 | Cycle bound powers near the top damager and open a minute window. | missing | Death hook must read killer position, rotate spawns and schedule shared state. |
| creaturescripts_corrupted_soul.lua:1-29 | Build a three-stage vortex at the death tile. | missing | Death-position item creation, upgrades and scheduled removal. |
| creaturescripts_distorted_source.lua:1-41 | Heal distorted source and switch glyph protection. | missing | Think hook combining HP thresholds, shared timer and health-preserving swaps. |
| creaturescripts_dragon_egg.lua:1-77 | Invert egg damage and swap Horror forms for twenty seconds. | missing | Damage-type conversion, lethal guard, full-health eruption and timed HP transfer. |
| creaturescripts_energy_prism.lua:1-13 | Recharge damaged prisms when refuge is empty. | have | E:1 record 49, prism_a_recharges_on_damage_taken and B–D |
| creaturescripts_energy_prism_death.lua:1-16 | Cancel rebirth and return Lloyd on prism death. | have | W:16565 and E:1 record 49, prism_a_death and B–D |
| creaturescripts_healthchange_forgotten.lua:1-25 | Double unguarded damage to Lady and Thorn forms. | have | E:1 records 47 and 84, unguarded_damage_taken rules |
| creaturescripts_lloyd_preparedeath.lua:1-67 | Divert lethal damage to successive ten-second prism cycles. | have | W:16565 and E:1 record 49, lloyd_refocuses_on_prism_a and B–D |
| creaturescripts_melting_death.lua:1-21 | Replace egg with baby dragon on Horror death. | have | E:1 record 55, melting_frozen_horror_hatches_the_egg |
| creaturescripts_possessed_tree.lua:1-17 | Release a random unbound creature and regrow tree. | have | E:1 record 84, possessed_tree_unleashes and possessed_tree_regrows |
| creaturescripts_replica_servants.lua:1-40 | Count both replica types globally and personally and create portal. | partly | D:1454–1482 and encounter_phases/shared_deaths.rs:50–65,192–197. Shared portal and top-damage personal credit exist. Personal counters are window-local and need persistence beyond expiry. |
| creaturescripts_soulcatcher_summon.lua:1-14 | Chance to summon Corrupted Soul on low-health hit. | missing | Conditional per-hit roll at Soulcatcher health threshold. |
| creaturescripts_thorn_knight_death.lua:1-27 | Dismount, spawn steed, then enrage and clear blood. | partly | E:1 record 84, mounted_thorn_knight_death and shielded form. Need delayed tile cleanup. |
| creaturescripts_time_guardian_health.lua:1-10 | Add one HP before death except blazing monster. | missing | Prepare-death adjustment separate from E:1 record 96 proxy swaps. |
| movements_cave_entrance.lua:1-20 | Cross cave by floor and face south. | have | F:1087,1116. Floor-specific destinations and south facing. |
| movements_challenger.lua:1-74 | Check boss availability at six staging portals, bounce if locked. | missing | Need boss-ready checks on STEP with separate failure landings for UIDs 1067–1072 (startup/tables/teleport.lua:336–360). UID 24882 is outside that table. |
| movements_dragonking_vortex.lua:1-60 | Move players, swap dragon and soul, synchronize HP and return. | missing | Dynamic vortex step, monster identity, timed inter-floor transfer and cleanup. |
| movements_entrance_teleport.lua:1-125 | Gate six elemental round trips and unlock final pair after six kills. | partly | F:1542–2221, K:8–163, N:225–374,443–557. All 14 tiles. Existing offerings in `content/dialogues/quest-rules-supplemental/questpc2-albinius.json:476,691,906,1121` grant Holy, Energy, Earth and Death. Final entry rechecks six credits. Need saved AccessLast alone to admit reentry without the six checks. W:16215 remains the separate selected route. |
| movements_fount.lua:1-21 | Route fountain step by phial flag. | have | F:1321–1496. The failure landing implements the no-phial branch. |
| movements_ice_teleport.lua:1-38 | Gate ice teleport on machine access. | missing | N:37–224 sets BabyDragon and AccessMachine on report. Need a verified source cell for action 26667 and its east refusal tile. Neither startup teleport table locates it. |
| movements_lava_teleport.lua:1-38 | Gate lava teleport on Silus access. | partly | F:1497. The guarded step and north return exist. Need the Silus programme to write AccessLavaTeleport on learned (npc/a_strange_chalice.lua:106–113). Generated npc-callbacks/questpc7-programmes.json:1868 owns that word but writes only local stages. |
| movements_servant_teleport.lua:1-31 | Require replica counts and Lloyd availability to enter. | partly | W:16358 and D:1454. Need personal boss availability and exact refusal routing. |
| movements_teleport_tree.lua:1-24 | Check five birches and three birds before tree passage. | partly | F:2223 and F:5. Checks active bloom, five plants and three releases. Missing bird release producer and south-facing refusal. |

## Implementation limits

- The `effects.encounter` validator in `crates/gameplay/quests/src/quest/world_callbacks/effects.rs:3180-3286` restricts a room to one floor. Group leases cannot write participant state. The six non-Lloyd levers have B3 appearance 8912. An ungated spawn would bypass cooldowns. The Horror roster also depends on the egg swap to expose the killable form. The alternative Canary Lady roster has three fixed tentacles instead of Crystal's six random ones.
- Boss readiness is restricted to native USE with a state write and teleport (`effects.rs:2170-2178`). Crystal checks its own boss clock in `data/libs/functions/player.lua:682-685`. K records only the first positive proof consumed by `movements_entrance_teleport.lua:86-100` and `data-global/npc/albinius.lua:145-148`. No entry time or deadline is inferred from that proof. Existing positive values survive.
- `reward_callbacks.rs:823-869,2470-2491,2527-2540,2770` prevents combining the occupied cage exchange with a self target and prevents a consumption-only Lost Time capture. The Ice offering uses the donor's Formorgar door and tome checks on both turns. Compatibility with earlier saves remains for the coordinator. NPC rows cover the linked progression exchanges, not every incidental reply.
- The donor calls its ten-minute reset with 26484/26483 → 26482 despite using 23814 → 23816 → 23815 at the interaction (`actions_plant.lua:415-435`). Reset restores the actual B3 soil. The one-minute bloom restores the map on expiry. Paired native tool rows share a selector, so they use the shared authored file where distinct selected tools are supported (`world_callbacks.rs:1670-1681,1876-1882`).
- Rust paths above are relative to `crates/gameplay/quests/src/quest/` except `encounter_phases/shared_deaths.rs`, under `crates/gameplay/dispatch/src/gameplay_transport/`. Coordinates in the donor use positive depth. Callback floors use its negative.
