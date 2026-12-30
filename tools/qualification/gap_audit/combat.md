# Combat and character

DIFFERENT 30 · OK 79 · UNSURE 80 · MISSING 14 · PARTIAL 13 · Total 216

Static comparison of CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` including config.lua.dist against Oteryn `bc1bfab206f725519a9c12c9963eca79ee3bc41d`. Each row covers only the named outcome. NONE means no exact assertion identified in client_phases. A cited assertion can enforce a difference. In particular full_row_c02.rs lines 822 and 867 expect mana debits. No tests were run.

## Gaps by cause

### Wand and rod mana

- SERVER `crates/gameplay/spell/src/spell/mana_training.rs:706` Wand grants its mana cost on firing — Mana drops by the cost instead. Qualification expects a debit (TSV 62)
- SERVER `crates/gameplay/spell/src/spell/mana_training.rs:706` Rod grants its mana cost on firing — Mana drops by the cost instead. Qualification expects a debit (TSV 63)

### Skull duration

- SERVER `crates/gameplay/combat-rules/src/pvp/skull.rs:7` Red skull lasts one day — 30 days before expiry can clear it (TSV 2)
- SERVER `crates/gameplay/combat-rules/src/pvp/skull.rs:8` Black skull lasts three days — 45 days before expiry can clear it (TSV 3)

### Resting benefits

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Unlock resting HP at streak two — Fixed tier seven supplied even at streak zero (TSV 186)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Unlock resting mana at streak three — Fixed tier seven supplied even at streak zero (TSV 187)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Double resting HP at streak five — Premium gets double without the streak, free tier capped (TSV 188)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:165` Double resting mana at streak six — Premium gets double without the streak, free tier capped (TSV 189)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:237` Streak four unlocks resting stamina — Requires premium regardless of streak (TSV 190)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:250` Streak seven unlocks resting soul — Requires premium regardless of streak (TSV 191)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/resting_area.rs:240` At exactly 2340 stamina start with three-minute interval — Six minutes at the boundary (TSV 192)

### Weapon proficiency

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_proficiency.rs:369` Positive ranged hit proficiency adds rounded-up percentage before roll — Accuracy uses skill, projectile, launcher and level with no perk input (TSV 26)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_proficiency.rs:369` Increase shot range by proficiency — Selected range perk falls through, leaving base range (TSV 67)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_proficiency.rs:369` Roll elemental homing missile for each resolved weapon hit including cleave — Catalogued perk ignored by attack effect selection (TSV 204)

### Leech rounding

- SERVER `crates/gameplay/combat-rules/src/resolution/equipped_offence.rs:251` Round life leech to nearest point after target scaling — Rounds up so a calculated 0.2 restores one HP (TSV 205)
- SERVER `crates/gameplay/combat-rules/src/resolution/equipped_offence.rs:251` Round mana leech to nearest point after target scaling — Rounds up so a calculated 0.2 restores one mana (TSV 206)

### Condition strip

- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:407` Stop at nine player icons — HUD iterates all visible entries without a nine-icon cutoff (TSV 106)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:261` Show red swords on protection lock — Strip adds ordinary fight icon only for combat state (TSV 107)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/status_icons.rs:283` Show pigeon in protection zone — Resting Area entry uses a separate art key (TSV 108)

### Condition catalogue

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:54` Lesser hex has a distinct icon — Only intense hex has a catalogue entry (TSV 103)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:54` Greater hex has a distinct icon — Only intense hex has a catalogue entry (TSV 104)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:19` Party buff adds its own icon — No party buff identity in active condition mapping (TSV 105)

### Death feedback

- CLIENT `apps/client/src/features/local-death-respawn/view.rs:139` Announce previous and new level after downgrade — Loss summary lists skill losses, no equivalent level transition found (TSV 41)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:49` Report exact experience lost in advance text — Report uses Experience lost with amount instead of the advance sentence (TSV 42)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:23` Explain retained adventurer protection — Empty consumption gets generic protection wording without the level cutoff (TSV 43)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:23` Explicitly say when no blessings protected death — Empty consumption reads No blessings or Twist of Fate (TSV 44)
- CLIENT `crates/client-ui/src/features/0382-death-protection/view.rs:4` List blessings held at death — Names come from consumed copies only (TSV 45)

### Advance notices

- SERVER `crates/gameplay/dispatch-progression/src/gameplay_transport/level_up_live.rs:154` Announce old and new level after advancing — Live refresh sends island advice only when applicable (TSV 38)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/attack/skill_training.rs:87` Announce skill name and new level after training — Checkpoint queued without a skill advance notice (TSV 39)
- SERVER `crates/gameplay/durability/src/durability/loop_training.rs:280` On login report stamina minutes recovered after eligible offline time — Settlement updates the balance without the recovery message (TSV 59)
- SERVER `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:422` Announce each minute of stamina restored in protection zone — Balance refreshed without refill text (TSV 193)
- SERVER `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:426` Announce each soul point restored in protection zone — Credit applied without restoration text (TSV 194)

### Physical damage colors

- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on venom creatures shows light green — Native value text maps physical to red without checking target race (TSV 155)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on chocolate creatures shows light grey — Native value text maps physical to red without checking target race (TSV 156)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on candy creatures shows dark red — Native value text maps physical to red without checking target race (TSV 157)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on ink creatures shows light grey — Native value text maps physical to red without checking target race (TSV 158)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on undead creatures shows light grey — Native value text maps physical to red without checking target race (TSV 159)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on fire creatures shows orange — Native value text maps physical to red without checking target race (TSV 160)
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:426` Physical damage on energy creatures shows purple — Native value text maps physical to red without checking target race (TSV 161)

### Damage palette

- SERVER `crates/protocol-oteryn/src/presentation.rs:123` Agony damage shows dark brown number — Presentation palette has no dark brown (TSV 117)

### Indexed spell refusals

- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:38` Tell caster to learn spell — Spell not available (TSV 76)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:39` Identify incompatible vocation — Spell not available (TSV 77)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:40` Explain premium requirement — Spell not available (TSV 78)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:43` Explain required weapon on weapon rejection — Fallback reads Spells unavailable (TSV 79)
- SERVER `crates/gameplay/spell/src/spell/cast/gate.rs:86` Pacified aggressive cast reports exhaustion — Condition gate returns generic rejection (TSV 80)

### Rune requirements

- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed level requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 131)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed magic level requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 132)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed mana requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 133)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed soul requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 134)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed vocation requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 135)
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:429` Explain failed premium requirement when using a rune with this restriction — Rune bridge reports requirements not met without the specific cause (TSV 136)

### Fight controls

- CLIENT `apps/client/src/bevy_shell/game_ui/hud/layout.rs:428` Ignore balanced stance selection — HUD offers a balanced command (TSV 13)
- CLIENT `apps/client/src/bevy_shell/game_ui/hud/layout.rs:433` Ignore defensive stance selection — HUD offers a defensive command (TSV 14)

### Indexed spell wording

- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:19` Full cancellation sentence for level — Indexed action gives shortened level feedback (TSV 127)
- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:21` Full cancellation sentence for mana — Indexed action gives shortened mana feedback (TSV 128)
- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:22` Full cancellation sentence for soul — Indexed action gives shortened soul feedback (TSV 129)
- CLIENT `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:18` Full cancellation sentence for cooldown — Indexed action gives shortened cooldown feedback (TSV 130)

## Evidence limits

UNSURE rows identify the last inspected location, without asserting a defect. Coverage is incomplete for individual spell scripts, equipment combinations, field interactions, death calculations and spectator effects. HUD mappings establish icon selection only. The server condition catalogue is in `crates/gameplay/dispatch-core/src/gameplay_transport/condition_status.rs:19`. Swing text passes through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/native_cues.rs:424` to `apps/client/src/features/0023-presentation/view.rs:58`. Indexed spell feedback uses `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:17`. Parameter spells have separate feedback. Resting tier assignment reaches the live actor at `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:369`.

## OK without exact client phase coverage

- Red at 3 daily, 5 weekly or 10 monthly unjustified kills (TSV 4)
- Seven-day revenge window (TSV 5)
- Unjustified kill extends battle lock for 15 minutes (TSV 12)
- Flat 1.2 attack factor for ordinary weapon damage (TSV 17)
- Unarmed swings use fist skill (TSV 19)
- Strike with equipped melee weapon (TSV 20)
- Eligible melee hit gives one training try (TSV 22)
- Eligible fist hit gives one try (TSV 23)
- Distance hit gives two tries (TSV 24)
- Blocked distance hit gives one try (TSV 25)
- Below level 20 add 50 points to distance hit chance (TSV 27)
- Add launcher hit bonus to ammunition chance (TSV 28)
- Launcher attack contributes to ammunition damage (TSV 33)
- Wands bypass distance accuracy roll (TSV 34)
- Wand damage uses weapon min and max (TSV 35)
- Black skull respawn with 40 health and zero mana (TSV 53)
- Cap offline recovery interval at 21 days and deduct ten minutes (TSV 55)
- Recover one stamina minute per 180 seconds up to 2340 (TSV 56)
- Recover one minute per 360 seconds above 2340 (TSV 57)
- Debit up to two minutes when hunting deadline passed by over 60 seconds (TSV 60)
- Debit one minute for smaller positive hunting overrun (TSV 61)
- Successful magic shot trains mana spent (TSV 64)
- Refuse magic shot below required mana (TSV 65)
- Reject shot beyond range (TSV 66)
- Successful spell spends configured soul (TSV 88)
- Percent mana cost uses maximum mana and integer division (TSV 89)
- Reject out-of-range target (TSV 97)
- Show Soul War taint stages one to five (TSV 112)
- Show missile travelling between source and target (TSV 113)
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
- Check premium after weapon requirement (TSV 203)
- Scale leech by 0.1 plus 0.9 divided by target count (TSV 207)
- Cardinal cleave flanks primary target (TSV 208)
- Diagonal cleave hits two inner neighbours (TSV 209)
- Fatal hit adds rounded 60 percent (TSV 210)
- Perfect shot ignores accuracy roll when range bonus applies (TSV 212)
