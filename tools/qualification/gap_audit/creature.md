# Creature behaviour audit

OK 73 · PARTIAL 7 · DIFFERENT 14 · MISSING 13 · UNSURE 22

Static comparison against CrystalServer 201189f871d23597b82caf88fd611454a2ddefb8. Donor paths are relative to that checkout. Configuration examples use config.lua.dist. Conditional features are labelled. NONE means no exact assertion located under client_phases by inspection. No tests ran. A wire assertion covers only the value received.

## Gaps by cause, highest impact first

### Loot probability

- **SERVER · DIFFERENT** Scheduled double loot scales one random threshold per entry. At 200% two independent rolls can yield two copies or neither. A 60% entry should always drop once before other bonuses. Change crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward.rs:2005.
- **SERVER · DIFFERENT** A nominal 100% entry still faces the 95–105% factor at normal rate. An exact million ppm always succeeds even on a 95% factor. Change crates/gameplay/items/src/loot_plan.rs:696.

### Monster movement

- **SERVER · MISSING** Lure a spawn beyond the configured 50-tile square to teleport it home idle. Chase has no home check. Only wandering uses the 50-tile bound and returning waits for spectators to leave. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:258.
- **SERVER · MISSING** Escape diagonally when both outward cardinals are blocked. Flee considers only cardinal neighbours. A monster can stay trapped with a free diagonal exit. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:169.
- **SERVER · DIFFERENT** Flee from a diagonal opponent by randomly choosing either open outward direction. Equal distances resolve in fixed cardinal order, making repeated escapes predictable. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:210.
- **SERVER · DIFFERENT** Use path search beyond preferred range even with sight. A locally improving cardinal step wins before the route. A ranged monster can walk along one axis instead of taking the diagonal approach. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:193.
- **SERVER · DIFFERENT** Back away at range with a random choice between two equally good outward steps. First minimum wins on ties, so the shooter favours the same side. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:197.
- **SERVER · PARTIAL** Shuffle four directions and try until one is open on a random step. Only one direction is tried. A wall can waste the step even beside three clear tiles. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:216.
- **SERVER · DIFFERENT** Choose uniformly among legal adjacent dance steps. A random start then cyclic scan biases the choice toward a step after blocked directions. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:182.
- **SERVER · DIFFERENT** A ranged monster sharing its target tile takes a random open step. At zero separation the first cardinal minimum wins instead of shuffling the available exits. Change crates/gameplay/monster-ai/src/ai/movement_goal.rs:197.

### Target selection

- **SERVER · DIFFERENT** Ranged searches admit only opponents in a usable attack range and clear sight. Nearest search can pursue someone behind a wall even with an exposed opponent available. Eligibility checks visibility status and floor but no shot. Change crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:200.
- **SERVER · DIFFERENT** Ranged timed switch picks nearest attackable opponent. The same unrestricted list lets cover pull a timed switch away from an open target. Change crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:228.
- **SERVER · DIFFERENT** Equal lowest HP retains first target-list entry within one faction. Distance then actor order wins an HP tie, so a later closer player can take aggro. Change crates/gameplay/monster-ai/src/ai_think/targeting.rs:198.
- **SERVER · DIFFERENT** Equal nearest distance retains first target-list entry within one faction. Sorted placement identity replaces encounter order on ties. Change crates/gameplay/monster-ai/src/ai_think/targeting.rs:196.
- **SERVER · PARTIAL** Search the full eligible list in a crowd. The perception list stops at 64 before eligibility. More distant candidates may never enter the draw. Change crates/gameplay/monster-ai/src/ai_think/targeting.rs:121.

### NPC conversations

- **SERVER · DIFFERENT** A ninth player can join an otherwise open NPC interaction list. Opening a ninth concurrent conversation is undone at the eight-customer limit. Change crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent.rs:580.
- **SERVER · MISSING** Greet a stationary NPC to make it turn to the new customer. The newest session is recorded but nothing reads it to turn the actor. Its placement or last walk heading stays visible. Change crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent.rs:596.
- **SERVER · MISSING** Circle the NPC within four tiles as its newest customer. The movement handler checks distance but never changes the NPC heading. Change crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent.rs:682.
- **SERVER · MISSING** Newest customer leaves and NPC faces the previous customer. Ending engagement drops the customer without turning to the remaining queue tail. Change crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent.rs:553.

### Spawn feedback

- **SERVER · MISSING** See three teleport flashes 1.4 seconds apart before nonblockable respawn. The timer waits but the driver reduces the report containing warning positions to success or failure. The monster appears without the warning. Change crates/gameplay/monster-ai/src/monster_owner_cycle/respawn_job.rs:124.
- **SERVER · MISSING** See the XML facing on initial monster placement and respawn, north by default. Spawn point facts omit direction. Without a move or turn the spatial reader falls back to south. Change crates/gameplay/entities/src/carrier/spawn_realization.rs:465.

### Summon feedback

- **SERVER · MISSING** Successful intrinsic summon flashes blue at caster and teleport at child. The owner registers the child and discards the execution result without publishing either effect. Change crates/gameplay/monster-ai/src/monster_summon/owner.rs:89.
- **SERVER · MISSING** Hear the summon spell at the child tile. No sound is sent from ordinary summon execution. Change crates/gameplay/monster-ai/src/monster_summon/owner.rs:89.

### Summon placement

- **CONTENT · PARTIAL** An authored forced summon requests forced placement. The summon schema retains species, count, chance and interval only. No force option reaches placement. Change crates/gameplay/content/src/content/project/v2/creature.rs:314.

### Ambient sounds

- **SERVER · MISSING** Hear periodic monster sounds after the configured interval and chance roll. The native profile clears periodic audio. Spoken lines still run. Change crates/gameplay/monster-ai/src/ai_think/behaviour_profile.rs:151.
- **SERVER · MISSING** Hear a nearby NPC randomly emit a configured sound independently of speech. The active NPC cycle schedules text voices and walks with no sound-vector roll. Change crates/gameplay/dispatch-npc/src/gameplay_transport/npc_voice.rs:326.

### Death feedback

- **SERVER · MISSING** Death leaves a separate race splash of slime, blood, ink, chocolate or candy. The death projection queues a corpse without a race splash object. Change crates/gameplay/dispatch-monsters/src/gameplay_transport/source_death.rs:893.

### Health display

- **SERVER · DIFFERENT** Living health percentage rounds up, capped at 100. The ratio is truncated with a living minimum of one. Two of three HP displays 66 instead of 67. Change crates/gameplay/dispatch/src/gameplay_transport/composed_admission/world_map.rs:268.

### NPC movement

- **SERVER · PARTIAL** Keep NPC wandering on the same side of a swimming-pool boundary. The terrain filter compares protection flags to the anchor instead of testing pool membership on current and next tiles. Change crates/gameplay/npc/src/npc_actor.rs:372.
- **SERVER · PARTIAL** NPCs with ignoreHeight may step onto raised tiles. The walk filter requires zero height unconditionally. Change crates/gameplay/npc/src/npc_actor.rs:360.
- **SERVER · PARTIAL** NPCs allowed floor changes may enter a floor change or teleport. Both are always vetoed in wander terrain qualification. Change crates/gameplay/npc/src/npc_actor.rs:371.
- **SERVER · DIFFERENT** An otherwise admissible NPC step can enter a scripted tile. A registered position trigger alone excludes the destination even if its action would refuse. Change crates/gameplay/dispatch-npc/src/gameplay_transport/npc_actor/current_map.rs:42.

### Optional loot

- **SERVER · MISSING** With optional autoLoot enabled, modes 1 and 2 collect reachable eligible bodies after death. Only requested quick loot is exposed. No automatic reach-and-collect on death. Donor distribution disables this option by default. Change crates/gameplay/dispatch-items/src/gameplay_transport/quick_loot.rs:105.

### Speech delivery

- **SERVER · PARTIAL** Preserve monster yell as a distinct speech type. Hearing reach changes but listeners receive MonsterSay for both. The bubble cannot distinguish a shout. Change crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent/monster_speech.rs:71.

## Unresolved paths

- Return home after exceeding the configured vertical spawn range. No check in goal selection. Whether a normal monster can cross floors here is unresolved. See crates/gameplay/monster-ai/src/ai/movement_goal.rs:266.
- An existing monster vanishes when its day or night period ends. Admission checks the period. Live removal on the clock boundary was not established. See crates/gameplay/entities/src/carrier.rs:1716.
- Removed map NPC waits its map interval and restarts the delay near players. Static placement is once per channel. Dynamic relocation exists but ordinary removal and timed replacement are unresolved. See crates/gameplay/entities/src/carrier/npc_actor.rs:468.
- NPC replacement shows three staged teleport effects. Dynamic placement exists. No verified route from an ordinary NPC spawn clock to these effects. See crates/gameplay/entities/src/carrier/npc_actor.rs:327.
- Push up to 20 movable blockers then destroy excess non-corpses with a puff. Push policy reaches movement. The limit, corpse exception and puff together remain unverified. See crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_timer.rs:129.
- A pushable monster with no escape dies with loot and a block-hit effect. Pushability is checked. The full lethal fallback and effect remain unverified. See crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_timer.rs:346.
- Most damaging player owns the corpse even when someone else lands the last hit. Contribution data is retained. Exact ownership through settlement was not established. See crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward.rs:207.
- Credit the most damaging summoned creature’s player master for corpse ownership. The contribution snapshot alone does not prove this attribution. See crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward.rs:207.
- Species death sound plays at the death tile. No confirmed link between this corpse path and a separate audio publisher. See crates/gameplay/dispatch-monsters/src/gameplay_transport/source_death.rs:893.
- A Soul Pit summon inherits the parent stack. Child registration was found but stack inheritance is unresolved. See crates/gameplay/monster-ai/src/monster_summon/owner.rs:89.
- A no-loot summon dies in a puff without leaving a body. Corpse suppression is present. The puff was not verified. See crates/gameplay/dispatch-monsters/src/gameplay_transport/source_death.rs:208.
- Killing the summoner kills all remaining children. Retirement is called. Lethal child presentation versus simple disappearance remains unresolved. See crates/gameplay/monster-ai/src/monster_summon/owner.rs:87.
- Familiar teleports after a floor change or over 15 tiles except onto a teleport. Follow updates alone do not prove separation handling. See crates/gameplay/monster-ai/src/ai_think/creature_steps/companion_follow.rs:19.
- Ordinary nonteleporting summons disappear beyond two floors or 30 tiles. The follow path does not establish both removal thresholds. See crates/gameplay/monster-ai/src/ai_think/creature_steps/companion_follow.rs:19.
- Fiendish monsters drop the configured sliver count. Special drops are retained but exact min and max enforcement was not verified. See crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward.rs:192.
- Enabled surprise bags use a separate species roll. Ordinary tables exclude these bags. Global event eligibility remains unresolved. See crates/gameplay/items/src/loot_plan.rs:458.
- A live scripted monster rename refreshes the label. A spatial update is available but runtime rename propagation was not verified. See crates/gameplay/dispatch/src/gameplay_transport/composed_admission/world_map.rs:325.
- Protection zone and disconnected players are ineligible. The shared eligibility input exists. Disconnection timing across session loss was not established. See crates/gameplay/monster-ai/src/ai_think/targeting.rs:143.
- Improved map area halves ordinary respawn time. Improved flags and event scaling exist. Standalone timing across all source types remains unresolved. See crates/gameplay/entities/src/carrier/spawn_realization.rs:1314.
- Optional randomized startup redistributes non-boss choices. Weighted selection exists. Cross-point startup shuffling was not established. See crates/gameplay/entities/src/carrier/spawn_realization.rs:300.
- An NPC leaves when its spawn conditions cease to hold. Special schedules exist. Generic removal at a period boundary remains unresolved. See crates/gameplay/entities/src/carrier/npc_actor.rs:468.
- Out-of-range NPC returns home and resets conversations and shops. Explicit relocation exists but automatic range enforcement was not established. See crates/gameplay/entities/src/carrier/npc_actor.rs:264.

## Matching behaviours without an exact client-phase assertion

- Walking actors face the cardinal step direction (apps/client/src/features/0006-world-spatial-entities/scene.rs:325)
- Diagonal monster steps finish facing east or west (crates/gameplay/entities/src/carrier/positions.rs:205)
- Stationary attacker turns along the dominant target axis (crates/gameplay/dispatch-monsters/src/gameplay_transport/monster_profile_cycle.rs:39)
- Diagonal attack tie keeps a compatible heading and turns away from an opposite one (crates/gameplay/monster-ai/src/ai_think/attack_facing.rs:58)
- NPC appears facing its placement direction (crates/gameplay/entities/src/carrier/npc_actor.rs:596)
- Engaged NPC stops walking and clears accumulated walking time (crates/gameplay/npc/src/npc_actor.rs:117)
- Active NPC waits for its configured walk interval (crates/gameplay/npc/src/npc_actor.rs:123)
- A zero walk interval disables wandering (crates/gameplay/npc/src/npc_actor.rs:58)
- A zero walking radius prevents steps (crates/gameplay/npc/src/npc_actor.rs:290)
- NPC radius is an inclusive square around its initial placement (crates/gameplay/npc/src/npc_actor.rs:290)
- Random NPC walk considers four cardinal directions (crates/gameplay/npc/src/npc_actor.rs:285)
- An occupied destination is skipped in favour of the next legal step (crates/gameplay/dispatch-npc/src/gameplay_transport/npc_actor/current_map.rs:346)
- Leaving same-floor four-tile conversation range ends engagement (crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent.rs:682)
- No nearby spectator pauses NPC walking time (crates/gameplay/npc/src/npc_actor.rs:119)
- NPC voice interval accrues while observed (crates/gameplay/dispatch-npc/src/gameplay_transport/npc_voice.rs:326)
- Zero voice interval or empty list produces silence (crates/gameplay/monster-ai/src/ai_think/source_voice.rs:11)
- Reset the voice clock even when the chance roll fails (crates/gameplay/monster-ai/src/ai_think/source_voice.rs:23)
- Pick one random authored monster line (crates/gameplay/monster-ai/src/ai_think/source_voice.rs:30)
- Ordinary speech reaches eight tiles horizontally and six vertically on the same floor (crates/gameplay/foundation/src/foundation/speech.rs:55)
- Yell reaches 18 by 14 tiles either side with floor adjustment (crates/gameplay/foundation/src/foundation/speech.rs:69)
- Idle creature already home stays still (crates/gameplay/monster-ai/src/ai/movement_goal.rs:269)
- Default untargeted wander waits at least 1000 ms between moves (crates/gameplay/monster-ai/src/ai/movement_goal.rs:285)
- A returning player interrupts the walk home (crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_timer.rs:186)
- With no player perceived a displaced monster heads back to spawn (crates/gameplay/monster-ai/src/ai/movement_goal.rs:266)
- Chase uses a route when the target is beyond melee reach (crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_choice.rs:73)
- Diagonal walking costs three base durations (crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_timer.rs:416)
- Nearby-target cardinal slowdown doubles the step cost (crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_timer.rs:418)
- Static attack chance can hold a melee monster still (crates/gameplay/monster-ai/src/ai/movement_goal.rs:176)
- Ranged dance maintains distance and preserves existing attack sight (crates/gameplay/monster-ai/src/ai/movement_goal.rs:151)
- Stop closing at preferred distance with sight and allow a dance step (crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_choice.rs:50)
- Flee at or below the species HP threshold (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:241)
- Summons do not flee (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:238)
- Fatal Hold suppresses flight until expiry (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:240)
- Forced focus or forced melee distance suppresses flight (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:239)
- No melee strike while fleeing (crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:429)
- Do not target across floors (crates/gameplay/monster-ai/src/ai_think/targeting.rs:145)
- Invisibility excludes players unless the monster senses them (crates/gameplay/monster-ai/src/ai_think/targeting.rs:144)
- Ordinary melee acquisition chooses nearest eligible player (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:198)
- Summons skip timed target changes (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:213)
- Timed target change rolls the authored chance (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:218)
- Melee timed change draws a random candidate (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:221)
- Weighted search uses fixed percent bands and random remainder (crates/gameplay/monster-ai/src/ai_think/targeting.rs:218)
- Damage strategy compares later contributions with the first player as fallback (crates/gameplay/monster-ai/src/ai_think/targeting.rs:251)
- A summoned monster cannot summon another through the defence cycle (crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:597)
- No ordinary summons without a path to the target (crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:600)
- Reaching total summon cap suppresses new proposals (crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:597)
- Per-species count blocks further summons of that species (crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:608)
- Summon interval and chance gate each entry (crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:619)
- An eligible master attack order directs its summon (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:184)
- Following companion stops within two tiles of master (crates/gameplay/monster-ai/src/ai_think/creature_steps/companion_follow.rs:11)
- Shared spawn point chooses a species by weight (crates/gameplay/entities/src/carrier/spawn_realization.rs:348)
- Ineligible day or night period delays respawn (crates/gameplay/entities/src/carrier.rs:1716)
- Nearby player at a blockable point postpones a due respawn by a full period (crates/gameplay/entities/src/carrier/spawn.rs:204)
- Unblocked blockable point skips teleport staging (crates/gameplay/entities/src/carrier/spawn.rs:212)
- Hidden-health creature has no overhead name on a capable client (crates/client-ui/src/features/0803-creature-health-hidden/protocol.rs:22)
- Hidden-health creature has no health bar on a capable client (crates/client-ui/src/features/0803-creature-health-hidden/protocol.rs:14)
- A living creature with less than one percent HP still shows one percent (crates/gameplay/dispatch/src/gameplay_transport/composed_admission/world_map.rs:268)
- Corpses decay on the world clock (crates/gameplay/dispatch-monsters/src/gameplay_transport/corpse_decay.rs:14)
- Loot report names the monster and lists the contents (crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward/loot_notice.rs:202)
- Bonus words appear in parentheses before final punctuation (crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward/loot_notice.rs:78)
- Per-entry factor varies between 95 and 105 percent inclusive (crates/gameplay/items/src/loot_plan.rs:448)
- Gut increases the factored product chance (crates/gameplay/items/src/loot_plan.rs:695)
- Charged loot uses its charge count (crates/gameplay/items/src/loot_plan.rs:370)
- Stack size uses the chance draw modulo the inclusive count span at base rate (crates/gameplay/items/src/loot_plan.rs:727)
- A successful unique entry cannot repeat in the same roll (crates/gameplay/items/src/loot_plan.rs:459)
- Private reward boss loot stays out of the physical body (crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward.rs:844)
- Passive creatures follow without selecting an attack target (crates/gameplay/monster-ai/src/ai_think/summon_plan.rs:254)

## Shared presentation paths

Movement and turns pass through crates/gameplay/dispatch-core/src/gameplay_transport/world_spatial.rs:65 and apps/client/src/features/0006-world-spatial-entities/scene.rs:325. The walking heading can override the standing pose at line 342. The NPC queue accessor at crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent.rs:596 has no production caller.

Health and names pass through crates/gameplay/dispatch/src/gameplay_transport/composed_admission/world_map.rs:265 and crates/client-ui/src/features/0803-creature-health-hidden/protocol.rs:14. Bars draw at apps/client/src/bevy_shell/creature_bars.rs:145. Speech reaches apps/client/src/bevy_shell/speech_bubbles/logic.rs:68. Corpse objects use crates/gameplay/dispatch-movement/src/gameplay_transport/world_spatial.rs:176.
