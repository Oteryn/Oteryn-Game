# Spell and rune cues

| Status | Rows |
|---|---:|
| PRESENT | 342 |
| DIFFERENT | 89 |
| MISSING | 244 |
| NO_ACTION | 4 |
| NOT_PLAYER | 8 |
| UNSURE | 168 |
| Total | 855 |

CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` against Oteryn `bc1bfab206f725519a9c12c9963eca79ee3bc41d`. The 417 direct hits include both monster trees. Another 283 combat parameter lines come from outside those trees. Rows expand directions, target lists and combat variants. Overwritten initializers remain marked NOT_PLAYER. Counts describe source cues, not distinct spells or observed casts.

## Missing and different cues

Each group identifies the change site. Match the path and line in `spell.tsv` for the affected spells, rune IDs, branches and actual replacements.

| Rows | Cause | Change site |
|---:|---|---|
| 89 | Production capture drops missiles. Observation also skips them at line 403. | `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:209` |
| 58 | Rejected casts return a disposition without the scripted puff or custom message. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:3347` |
| 44 | Party feedback sends generic chat and omits failure puffs. | `crates/gameplay/dispatch-social/src/gameplay_transport/party_spell_feedback.rs:19` |
| 37 | The selected impact stays fixed across elemental stances or has a different ID. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:1007` |
| 16 | Find Person switches to very far at 251 instead of 275. Find Fiend switches at 276. | `crates/gameplay/spell-rules/src/locate.rs:80` |
| 14 | Rune refusal outcomes omit puffs and summon limit text. | `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:174` |
| 11 | The area effect omits extra target flashes. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:1026` |
| 9 | The selected effect lacks an impact binding. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:999` |
| 8 | House authorization errors bypass refusal feedback. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:803` |
| 8 | The combat profile lacks the second elemental flash. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:1006` |
| 8 | Wheel combat uses the base effect for alternate elements. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:993` |
| 6 | Stance changes omit the caster effect. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:2156` |
| 6 | Party effects lack blue area and member flashes. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:999` |
| 4 | Guest and subowner edit denials count as successful casts and suppress feedback. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:744` |
| 4 | Death Echo retains effect 321 across elements. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/delayed_strikes.rs:415` |
| 2 | The no-target text differs. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:401` |
| 2 | Self eviction omits both movement effects. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:806` |
| 2 | Healing omits a separate caster flash. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:1000` |
| 2 | The spawn speech selector lacks the heat warning. | `crates/gameplay/encounters/src/bosses/source_callbacks/callback_speech.rs:157` |
| 1 | A successful rope cast omits the initial puff. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:771` |
| 1 | The unknown creature message differs. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:607` |
| 1 | The outfit change omits red magic. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:632` |

## Scope and uncertainty

Static review only. The ordinary item memory path in `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:1` covers food, potions and fluids. Carried runes use `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge/from_memory.rs:220–249`. Spell feedback also runs after memory casts in `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/spells.rs:340–356`. Committed visuals pass through `crates/gameplay/dispatch-core/src/gameplay_transport/actor_spell/native_combat_cast.rs:588` and the production presentation publisher. Parameter feedback assumes the parameter result channel. Its chat fallback carries only text.

UNSURE includes 140 monster rows without a verified cast-to-player path. A random voice or an authored cue alone does not establish delivery. Some refusal codes also leave the exact client wording unresolved.
