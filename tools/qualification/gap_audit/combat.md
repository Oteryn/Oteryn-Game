# Combat and character

OK 101 · PARTIAL 27 · DIFFERENT 41 · MISSING 47 · UNSURE 0 · Total 216

CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` and its shipped configuration were compared with Oteryn `bc1bfab206f725519a9c12c9963eca79ee3bc41d`. This follow-up covers all 80 previously unresolved rows. Counts describe the listed rules, including conditional requirements, without estimating how frequently a player encounters them. NONE means no exact client phase assertion identified. Tests were read only. The wand and rod assertions in full_row_c02.rs lines 822 and 867 enforce the opposite mana direction.

## Gaps by cause

### Death penalties

- SERVER `crates/gameplay/domain/src/domain/death.rs:389` Remove amulet only when blessing protection was not consumed — Below five regular blessings the amulet can be consumed even when a blessing is spent. (TSV 48)
- SERVER `crates/gameplay/domain/src/domain/death.rs:292` Round experience loss upward — The loss uses a level span and truncating division instead of rounding the percentage of current experience upward. (TSV 49)
- SERVER `crates/gameplay/domain/src/domain/death.rs:78` Deduct accumulated mana training on death — The death calculation validates and returns the original magic level and mana progress. (TSV 50)
- SERVER `crates/gameplay/domain/src/domain/death.rs:78` Deduct skill tries across level boundaries — All seven skill levels and their accumulated tries survive unchanged. (TSV 51)

### Wand and rod mana

- SERVER `crates/gameplay/spell/src/spell/mana_training.rs:706` Wand grants its mana cost on firing — Mana drops by the cost instead. Qualification expects a debit (TSV 62)
- SERVER `crates/gameplay/spell/src/spell/mana_training.rs:706` Rod grants its mana cost on firing — Mana drops by the cost instead. Qualification expects a debit (TSV 63)

### Skull duration

- SERVER `crates/gameplay/combat-rules/src/pvp/skull.rs:7` Red skull lasts one day — 30 days before expiry can clear it (TSV 2)
- SERVER `crates/gameplay/combat-rules/src/pvp/skull.rs:8` Black skull lasts three days — 45 days before expiry can clear it (TSV 3)

### Skull windows

- SERVER `crates/gameplay/combat-rules/src/pvp/skull.rs:4` Red at 3 kills in four hours, 5 in seven days or 10 in thirty days — The first three-kill threshold counts 24 hours. The donor counts four hours, then seven and thirty days for the other thresholds. (TSV 4)
- SERVER `crates/gameplay/combat-rules/src/pvp/skull.rs:4` Black at 6 kills in four hours, 10 in seven days or 20 in thirty days — The six-kill threshold counts 24 hours instead of four. The other thresholds are ten weekly and twenty monthly. (TSV 6)
- SERVER `crates/gameplay/durability/src/durability/pvp_expiry.rs:56` Wait for combat to end before clearing expired skull — Expired skulls clear by timestamp without waiting for combat to end. Icon reads also ignore expired rows. (TSV 7)

### Damage formulas

- SERVER `crates/gameplay/combat-rules/src/resolution.rs:217` Wand damage follows normal random distribution — A single draw modulo the inclusive span spreads shots across the range without the donor’s normal distribution. (TSV 36)
- SERVER `crates/gameplay/combat-rules/src/attack/formulas.rs:47` Melee maximum uses 0.085 and level divided by five — Stepped attack, offset skill and a level curve feed a floored maximum instead of rounding the 0.085 expression. (TSV 74)
- SERVER `crates/gameplay/combat-rules/src/attack/ranged.rs:101` Ranged maximum uses 0.09 and level divided by five — The formula floors 6/5 of attack, adds four to skill and uses a level curve instead of rounding the 0.09 expression. (TSV 75)

### Resting benefits

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Unlock resting HP at streak two — Fixed tier seven supplied even at streak zero (TSV 186)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Unlock resting mana at streak three — Fixed tier seven supplied even at streak zero (TSV 187)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Double resting HP at streak five — Premium gets double without the streak, free tier capped (TSV 188)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Double resting mana at streak six — Premium gets double without the streak, free tier capped (TSV 189)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:237` Streak four unlocks resting stamina — Requires premium regardless of streak (TSV 190)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:250` Streak seven unlocks resting soul — Requires premium regardless of streak (TSV 191)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:240` At exactly 2340 stamina start with three-minute interval — Six minutes at the boundary (TSV 192)
- SERVER `crates/gameplay/domain/src/domain/premium.rs:47` Resting soul caps at 100 or 200 for premium or eligible VIP — The 200 cap requires promotion with active premium. An unpromoted premium character remains at 100. (TSV 195)

### Weapon proficiency

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_proficiency.rs:369` Positive ranged hit proficiency adds rounded-up percentage before roll — Accuracy uses skill, projectile, launcher and level with no perk input (TSV 26)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_proficiency.rs:369` Increase shot range by proficiency — Selected range perk falls through, leaving base range (TSV 67)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_proficiency.rs:369` Roll elemental homing missile for each resolved weapon hit including cleave — Catalogued perk ignored by attack effect selection (TSV 204)

### Projectile delivery

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:209` Player spell missile travels from caster to target — The scene renders delivered missiles, but player spell projectiles are discarded before publication. (TSV 113)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:209` Spell missile reaches observers who see either endpoint — The live journal drops player spell projectiles. Creature missiles use a separate channel that checks both endpoints. (TSV 114)

### Spell combat lock

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/from_memory.rs:449` Aggressive rune can lock protection access — Aggression starts battle time and actual PvP hits can lock entry. The caster lock flag does not independently trigger a protection lock. (TSV 96)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/attack.rs:1319` Hostile spells extend open-world combat lock — Aggressive casts extend battle time. The authored caster lock is not separately applied on cast in open or hardcore worlds. (TSV 217)

### Weapon requirements

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/attack/ranged.rs:410` Check health cost before using weapon — Swing admission passes mana, distance and sight but no health cost. No health-cost gate for a weapon configured with one. Conditional rule only. No affected stock weapon verified. (TSV 68)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/attack/ranged.rs:410` Check soul cost before using weapon — The shot gate has no soul cost or available soul input. Conditional rule only. No affected stock weapon verified. (TSV 69)
- SERVER `crates/gameplay/domain/src/domain/equipment_policy_abi.rs:30` Premium weapon requires entitlement — Equipment claims encode level and vocation only. The swing gate also has no premium requirement. Conditional rule only. No affected stock weapon verified. (TSV 70)
- SERVER `crates/gameplay/durability/src/durability/character_equipment/queued.rs:130` Underlevel weapon may halve damage — Below the equipment minimum the move is refused. The half-damage exception is unavailable. (TSV 72)
- SERVER `crates/gameplay/domain/src/domain/equipment_policy_abi.rs:30` Magic requirement may halve damage again — No magic-level claim or second half-damage modifier is carried to the swing. Conditional rule only. No affected stock weapon verified. (TSV 73)

### Ranged accuracy

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/attack/ranged.rs:336` Nonzero projectile chance replaces table — Positive item chance overrides the table. Negative signed chance converts to None and falls back to the table. (TSV 30)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/attack/ranged.rs:244` Exclude quiver bonus for thrown weapon — Perfect Shot checks the aggregate axis bonus without subtracting the quiver contribution for thrown weapons. (TSV 213)

### Leech rounding

- SERVER `crates/gameplay/combat-rules/src/resolution/equipped_offence.rs:251` Round life leech to nearest point after target scaling — Rounds up so a calculated 0.2 restores one HP (TSV 205)
- SERVER `crates/gameplay/combat-rules/src/resolution/equipped_offence.rs:251` Round mana leech to nearest point after target scaling — Rounds up so a calculated 0.2 restores one mana (TSV 206)

### Healing presentation

- SERVER `crates/gameplay/spell/src/spell/spell_presentations.rs:509` Show actual healing in pastel red — The batch gathers damage targets only. Healing changes vitals without a pastel-red actual-gain number. (TSV 119)
- SERVER `crates/gameplay/spell/src/spell/spell_presentations.rs:509` Critical heal flashes critical effect — Grove critical healing is calculated but the batch has no critical-heal event to drive the extra flash. (TSV 120)

### Combat messages

- SERVER `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/native_cues.rs:412` Show total health loss in singular or plural — The ordinary swing emits a numeric value without the singular or plural health-loss sentence. (TSV 121)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:381` Attacker sees target and critical attack text — DamageDealt carries a value and attribution but no critical attack sentence. Charm-specific chat is separate. (TSV 122)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:383` Victim sees attributed health loss — DamageReceived provides a number without an attacker-attributed loss sentence. (TSV 123)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:385` Spectators see attributed damage text — Same-floor observers get DamageOthers values without the spectator sentence. (TSV 124)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/actor_spell.rs:2163` Mana shield absorption reports mana loss — Shield absorption updates mana, but the creature-hit path publishes health damage accounting without a mana-loss sentence. (TSV 125)
- SERVER `crates/gameplay/spell/src/spell/spell_presentations.rs:509` Heal text uses actual amount and singular for one — A healing result has no actual-gain sentence or singular form. (TSV 126)

### Hit effects

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Blood hit draws blood — A normal bloody hit lacks Draw Blood. The local melee sweep is conditional on selection and adjacency. (TSV 168)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Undead hit shows impact — An undead target receives no automatic Hit Area cue from the swing. (TSV 169)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Energy hit sparks — No automatic energy sparks on ordinary weapon damage. An authored spell can independently request this artwork. (TSV 170)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Earth hit shows green rings — No automatic green rings on ordinary weapon damage. An authored spell can independently request this artwork. (TSV 171)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Fire hit shows flames — No automatic fire impact on ordinary weapon damage. An authored spell can independently request this artwork. (TSV 172)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Ice hit shows ice attack — No automatic ice attack on ordinary weapon damage. An authored spell can independently request this artwork. (TSV 173)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Holy hit shows holy effect — No automatic holy impact on ordinary weapon damage. An authored spell can independently request this artwork. (TSV 174)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/equipped_offence.rs:158` Death hit shows small clouds — No automatic death clouds on ordinary weapon damage. An authored spell can independently request this artwork. (TSV 175)

### Ground splashes

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3354` Venom leaves slime — No slime object is placed on a venomous target’s tile after physical damage. (TSV 162)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3354` Blood leaves a splash outside protection zones only — No blood is placed even outside protection zones. The donor distinguishes the two tile types. (TSV 163)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3354` Chocolate leaves chocolate — The damage commit creates no chocolate splash. (TSV 164)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3354` Candy leaves candy — The damage commit creates no candy splash. (TSV 165)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3354` Ink leaves ink — The damage commit creates no ink splash. (TSV 166)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3354` Ground splash decays — No combat splash is registered for decay. Item-fluid expiry handles a separate source. (TSV 167)

### Miss presentation

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/ranged/from_memory.rs:160` Miss may scatter within one square except adjacent shots — Area arrows select a valid nearby landing beyond one tile. Ordinary shots return before landing selection. (TSV 31)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:2738` Miss shows puff at landing tile — An ordinary miss against a creature trains distance and continues without queuing a landing puff. (TSV 214)

### Physical damage colors

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on venom creatures shows light green — Native value text maps physical to red without checking target race (TSV 155)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on chocolate creatures shows light grey — Native value text maps physical to red without checking target race (TSV 156)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on candy creatures shows dark red — Native value text maps physical to red without checking target race (TSV 157)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on ink creatures shows light grey — Native value text maps physical to red without checking target race (TSV 158)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on undead creatures shows light grey — Native value text maps physical to red without checking target race (TSV 159)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on fire creatures shows orange — Native value text maps physical to red without checking target race (TSV 160)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on energy creatures shows purple — Native value text maps physical to red without checking target race (TSV 161)

### Skull priority

- SERVER `crates/gameplay/dispatch-social/src/gameplay_transport/party_skull.rs:179` Yellow aggression indicator takes priority over party green — Yellow is available for aggression, but party green wins when both apply. The donor checks aggression before party membership. (TSV 9)

### Fight controls

- CLIENT `apps/client/src/bevy_shell/game_ui/hud/layout.rs:428` Ignore balanced stance selection — HUD offers a balanced command (TSV 13)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/layout.rs:433` Ignore defensive stance selection — HUD offers a defensive command (TSV 14)

### Advance notices

- SERVER `crates/gameplay/dispatch-progression/src/gameplay_transport/level_up_live.rs:154` Announce old and new level after advancing — Live refresh sends island advice only when applicable (TSV 38)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/skill_training.rs:87` Announce skill name and new level after training — Checkpoint queued without a skill advance notice (TSV 39)
- SERVER `crates/gameplay/spell/src/spell/mana_training.rs:637` Announce new magic level after spending mana — The installed magic level changes without a corresponding advance notice. (TSV 40)
- SERVER `crates/gameplay/durability/src/durability/loop_training.rs:280` On login report stamina minutes recovered after eligible offline time — Settlement updates the balance without the recovery message (TSV 59)
- SERVER `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:422` Announce each minute of stamina restored in protection zone — Balance refreshed without refill text (TSV 193)
- SERVER `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:426` Announce each soul point restored in protection zone — Credit applied without restoration text (TSV 194)

### Death feedback

- CLIENT `apps/client/src/features/local-death-respawn/view.rs:139` Announce previous and new level after downgrade — Loss summary lists skill losses, no equivalent level transition found (TSV 41)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:49` Report exact experience lost in advance text — Report uses Experience lost with amount instead of the advance sentence (TSV 42)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:23` Explain retained adventurer protection — Empty consumption gets generic protection wording without the level cutoff (TSV 43)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:23` Explicitly say when no blessings protected death — Empty consumption reads No blessings or Twist of Fate (TSV 44)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:4` List blessings held at death — Names come from consumed copies only (TSV 45)

### Indexed spell refusals

- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:38` Tell caster to learn spell — Spell not available (TSV 76)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:39` Identify incompatible vocation — Spell not available (TSV 77)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:40` Explain premium requirement — Spell not available (TSV 78)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:43` Explain required weapon on weapon rejection — Fallback reads Spells unavailable (TSV 79)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:86` Pacified aggressive cast reports exhaustion — Condition gate returns generic rejection (TSV 80)
- SERVER `crates/gameplay/spell/src/spell/cast/prepare.rs:500` Explain insufficient harmony — Spender failure returns generic rejection, losing the harmony-specific explanation. (TSV 81)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/from_memory.rs:402` Show puff for exhausted instant cast — An ordinary indexed retry produces CoolingDown feedback without a puff cue. Named casts have a separate effect path. (TSV 91)

### Cooldown scope

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/item_spell_augments.rs:128` Reduce cooldown by equipment augments — Item reduction reaches individual cooldown with the half-base floor. The secondary group branch applies Focus Mastery only, omitting the item reduction from spells.cpp line 811. (TSV 86)

### Rune targeting

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:269` Report blocked destination as insufficient room — Spatial blockage maps to illegal target or blocked line of sight instead of the room-specific refusal. (TSV 100)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:407` Explain creature-only targeting — An empty positional target for a targeted rune returns NoTarget, displayed as no target. (TSV 101)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/pvp_live.rs:245` Warn to disable secure mode for unmarked target — The PvP owner merges legality errors into Illegal. The rune reports an illegal target without explaining secure mode. (TSV 102)

### Condition catalogue

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:54` Lesser hex has a distinct icon — Only intense hex has a catalogue entry (TSV 103)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:54` Greater hex has a distinct icon — Only intense hex has a catalogue entry (TSV 104)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:19` Party buff adds its own icon — No party buff identity in active condition mapping (TSV 105)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:19` Show monk virtue aura bonus — The status catalogue has no distinct monk virtue aura entry for the strip. (TSV 110)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:48` Distinguish legacy and new shield icons — Both shield presentations have only one status ID, 17. The HUD uses the new shield cell. (TSV 111)

### Condition strip

- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:407` Stop at nine player icons — HUD iterates all visible entries without a nine-icon cutoff (TSV 106)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:261` Show red swords on protection lock — Strip adds ordinary fight icon only for combat state (TSV 107)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:283` Show pigeon in protection zone — Resting Area entry uses a separate art key (TSV 108)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:259` Suppress combat swords inside protection zone — The strip adds swords whenever in_fight is set, even with a resting-area snapshot. The battle projection checks the timer only. (TSV 109)

### Damage palette

- SERVER `crates/protocol-oteryn/src/presentation.rs:123` Agony damage shows dark brown number — Presentation palette has no dark brown (TSV 117)
- SERVER `crates/protocol-oteryn/src/presentation.rs:123` Neutral damage uses dedicated color — The wire palette lacks the donor’s neutral damage color 109. (TSV 118)

### Indexed spell wording

- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:19` Full cancellation sentence for level — Indexed action gives shortened level feedback (TSV 127)
- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:21` Full cancellation sentence for mana — Indexed action gives shortened mana feedback (TSV 128)
- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:22` Full cancellation sentence for soul — Indexed action gives shortened soul feedback (TSV 129)
- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:18` Full cancellation sentence for cooldown — Indexed action gives shortened cooldown feedback (TSV 130)

### Rune requirements

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed level requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 131)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed magic level requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 132)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed mana requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 133)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed soul requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 134)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed vocation requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 135)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed premium requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 136)

## Cross-checks

- **Death.** `crates/gameplay/durability/src/durability/character_death.rs:860` calls the family calculator, then compares the rebuilt state at line 873. No family changes. The no-formula branch also preserves training. The receipt columns alone do not prove loss. Stacked charges protect the base key at `crates/gameplay/durability/src/durability/character_death/commit.rs:383`.
- **Skulls.** The donor’s four-hour comparison is in `src/creatures/players/player.cpp:7171`. The Oteryn icon query in `crates/gameplay/durability/src/durability/world_party/icon_facts.rs:129` and expiry writer both use wall time. The observer projection checks membership before aggression. Current white and green client journeys exercise those states separately.
- **Physical hits.** The weapon path in `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3357` emits applied damage and an optional critical or fatal effect. The PvP branch at line 1491 uses the same effect selection. No ground object is created. Fluid-item splashes have their own transaction in `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1869`. Trap and quest effects do not run on ordinary hits.
- **Rendering.** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/native_cues.rs:424` passes the element alone to the color lookup. `apps/client/src/features/0023-presentation/view/methods.rs:245` draws values and line 257 handles separately supplied effects. The client’s adjacent red-hit sweep at `apps/client/src/features/0023-presentation/view/strike.rs:88` does not inspect race. Authored impacts at `crates/gameplay/spell/src/spell/spell_presentations.rs:411` can resemble a hit but are spell-specific.
- **Messages and healing.** The ordinary combat publisher supplies numeric events. Separate charm text at `crates/gameplay/dispatch-core/src/gameplay_transport/analyser.rs:465` does not supply ordinary combat sentences. Grove healing can roll a critical at `crates/gameplay/spell/src/spell/magnitude_owner.rs:2233`, but the presentation batch gathers damage only. The palette supports pastel red even though this path sends no heal value.
- **Missiles.** The candidate observer selector at `crates/gameplay/dispatch-combat/src/gameplay_transport/spell_presentation_publisher.rs:161` accepts either endpoint. Its candidate queue has no live transport caller in the inspected path. The live journal skips projectiles at capture and again at line 403. Creature missiles reach `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/native_cues.rs:464` and `apps/client/src/features/0023-presentation/scene.rs:55`.
- **Spells and runes.** The targeting input at `apps/client/src/play/tick.rs:218` reaches cursor aim. The negotiated item reader at `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:279` honors floor detail before generic text. The bag rune failure branch at `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge/from_memory.rs:268` forwards the disposition. Indexed spell feedback at `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:35` preserves protection-zone detail. Parameter spells have their own feedback. Combat time and protection entry are separate, as shown by `crates/gameplay/dispatch-core/src/gameplay_transport/pvp_live/locks.rs:93`.
- **Regeneration.** `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:369` installs the fixed resting tier. Free accounts are then capped at tier three by `crates/gameplay/spell/src/spell/food_regeneration.rs:159`. Individual stamina and soul credits at lines 422–426 of the vitals owner do not publish the donor’s refill notices.
- **Fight controls.** The HUD exposes stance choices, but both block paths at `crates/gameplay/dispatch-core/src/gameplay_transport/attack/player_block.rs:29` and line 70 use offensive mode. The balanced and defensive configuration entries do not change those incoming blows.
- **Conditional weapon gates.** Rows 68–70 and 73 compare the donor’s general weapon API with the equipment and swing owners. They do not establish a shipped item affected by those four gates. Diamond arrows explicitly enable improper wielding at `data/scripts/weapons/scripts/diamond_arrow.lua:40`. Oteryn filters quiver ammunition by level at `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/ranged.rs:283`.

## OK without exact client phase coverage

- Seven-day revenge window (TSV 5)
- Unjustified kill extends battle lock for 15 minutes (TSV 12)
- Flat 1.2 attack factor for ordinary weapon damage (TSV 17)
- Half defence during attack interval then full defence (TSV 18)
- Unarmed swings use fist skill (TSV 19)
- Strike with equipped melee weapon (TSV 20)
- Eligible melee hit gives one training try (TSV 22)
- Eligible fist hit gives one try (TSV 23)
- Distance hit gives two tries (TSV 24)
- Blocked distance hit gives one try (TSV 25)
- Below level 20 add 50 points to distance hit chance (TSV 27)
- Add launcher hit bonus to ammunition chance (TSV 28)
- Distance and skill table when item chance is zero (TSV 29)
- Projectile breaks on percentage roll (TSV 32)
- Launcher attack contributes to ammunition damage (TSV 33)
- Wands bypass distance accuracy roll (TSV 34)
- Wand damage uses weapon min and max (TSV 35)
- Wand damage bypasses ordinary armour (TSV 37)
- Spend store blessing before normal copy (TSV 46)
- Black skull respawn with 40 health and zero mana (TSV 53)
- Preserve summon cooldowns across death (TSV 54)
- Cap offline recovery interval at 21 days and deduct ten minutes (TSV 55)
- Recover one stamina minute per 180 seconds up to 2340 (TSV 56)
- Recover one minute per 360 seconds above 2340 (TSV 57)
- Debit up to two minutes when hunting deadline passed by over 60 seconds (TSV 60)
- Debit one minute for smaller positive hunting overrun (TSV 61)
- Successful magic shot trains mana spent (TSV 64)
- Refuse magic shot below required mana (TSV 65)
- Reject shot beyond range (TSV 66)
- Reject incompatible weapon vocation (TSV 71)
- Focus Mastery shortens focus group by two seconds (TSV 85)
- Successful spell spends configured soul (TSV 88)
- Percent mana cost uses maximum mana and integer division (TSV 89)
- Resolve player name by wildcard for named cast (TSV 90)
- Black skull restricts aggressive casts without target (TSV 92)
- Update supply tracker on charge use (TSV 95)
- Reject out-of-range target (TSV 97)
- Tell player to go upstairs on wrong floor (TSV 98)
- Tell player to go downstairs on wrong floor (TSV 99)
- Show Soul War taint stages one to five (TSV 112)
- Burning active state has a HUD icon (TSV 137)
- Energy active state has a HUD icon (TSV 138)
- Drowning active state has a HUD icon (TSV 139)
- Poison active state has a HUD icon (TSV 140)
- Agony active state has a HUD icon (TSV 141)
- Freezing active state has a HUD icon (TSV 142)
- Dazzled active state has a HUD icon (TSV 143)
- Cursed active state has a HUD icon (TSV 144)
- Bleeding active state has a HUD icon (TSV 145)
- Drunk active state has a HUD icon (TSV 146)
- Rooted active state has a HUD icon (TSV 147)
- Intense Hex active state has a HUD icon (TSV 148)
- Powerless active state has a HUD icon (TSV 149)
- Feared active state has a HUD icon (TSV 150)
- Haste active state has a HUD icon (TSV 151)
- Paralysed active state has a HUD icon (TSV 152)
- Mana Shield active state has a HUD icon (TSV 153)
- In Fight active state has a HUD icon (TSV 154)
- Physical against blood red damage text (TSV 176)
- Drowning light blue damage text (TSV 177)
- Fire orange damage text (TSV 178)
- Ice sky blue damage text (TSV 179)
- Holy yellow damage text (TSV 180)
- Death dark red damage text (TSV 181)
- Life drain red damage text (TSV 182)
- No hunting XP at zero stamina (TSV 183)
- Premium above 2340 gets 150 percent hunting XP (TSV 184)
- At 1 through 840 stamina get half hunting XP (TSV 185)
- Check additional group locks before spending (TSV 196)
- Reject underlevel caster before paying (TSV 197)
- Reject rune below required magic level (TSV 198)
- Reject insufficient mana before soul (TSV 199)
- Reject insufficient soul before access checks (TSV 200)
- Check vocation for non-learned spells (TSV 201)
- Fist satisfies melee weapon requirement (TSV 202)
- Check premium after weapon requirement (TSV 203)
- Scale leech by 0.1 plus 0.9 divided by target count (TSV 207)
- Cardinal cleave flanks primary target (TSV 208)
- Diagonal cleave hits two inner neighbours (TSV 209)
- Fatal hit adds rounded 60 percent (TSV 210)
- Critical roll includes spell and skill bonuses (TSV 211)
- Perfect shot ignores accuracy roll when range bonus applies (TSV 212)
- Aim crosshair spell at clicked tile (TSV 215)
- Refuse self-target when disallowed (TSV 216)
