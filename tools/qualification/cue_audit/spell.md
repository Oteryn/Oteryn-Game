# Spell and rune cues

| Status | Rows |
|---|---:|
| PRESENT | 357 |
| DIFFERENT | 128 |
| MISSING | 248 |
| NO_ACTION | 114 |
| NOT_PLAYER | 8 |
| UNSURE | 0 |
| Total | 855 |

CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` against Oteryn `bc1bfab206f725519a9c12c9963eca79ee3bc41d`. The 417 direct hits include both monster trees. Another 283 combat parameter lines come from outside those trees. Rows expand directions, target lists and combat variants. Overwritten initializers remain marked NOT_PLAYER. Counts describe source cues, not distinct spells or observed casts.

## Missing and different cues

Each change site groups the rows with that path and line in `spell.tsv`. The ledger gives the trigger and replacement text or effect.

| Rows | Cause | Change site |
|---:|---|---|
| 89 | Production capture drops missiles. Observation also skips them at line 403. | `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:209` |
| 44 | Party feedback sends generic chat and omits failure puffs. | `crates/gameplay/dispatch-social/src/gameplay_transport/party_spell_feedback.rs:19` |
| 39 | Rejected casts return no puff event. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:3347` |
| 37 | The selected impact stays fixed across elemental stances or has a different ID. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:1007` |
| 28 | The indexed cast reader substitutes generic status text for the scripted refusal. | `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs:38` |
| 16 | Find Person switches to very far at 251 instead of 275. Find Fiend switches at 276. | `crates/gameplay/spell-rules/src/locate.rs:80` |
| 15 | Selected ability and party effects lack visual bindings. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:999` |
| 13 | Monster attack results lose their scripted visual, speech or player message. | `crates/gameplay/dispatch-monsters/src/gameplay_transport/monster_profile_cycle/physical_spell.rs:383` |
| 11 | The item reader formats generic rune refusals. | `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:387` |
| 11 | Rune use returns a disposition without a puff. | `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:174` |
| 11 | The area effect omits extra target flashes. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:1026` |
| 8 | Wheel combat uses the base effect for alternate elements. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:993` |
| 8 | The combat profile lacks the second elemental flash. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:1006` |
| 8 | House authorization errors bypass refusal feedback. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:803` |
| 6 | Wall removal refreshes ground state without emitting a puff. | `crates/gameplay/dispatch-monsters/src/gameplay_transport/monster_profile_cycle/source_items.rs:128` |
| 6 | Stance changes omit the caster effect. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs:2156` |
| 4 | Death Echo retains effect 321 across elements. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/delayed_strikes.rs:415` |
| 4 | Guest and subowner edit denials count as successful casts and suppress feedback. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:744` |
| 3 | The summon owner admits creatures without the scripted speech or spawn flash. | `crates/gameplay/monster-ai/src/monster_summon/owner.rs:89` |
| 2 | The Feroxa defence places werewolves without the summon line. | `crates/gameplay/monster-ai/src/monster_summon.rs:1170` |
| 2 | The spawn speech selector lacks the heat warning. | `crates/gameplay/encounters/src/bosses/source_callbacks/callback_speech.rs:157` |
| 2 | Ultimate Healing accepts other players and skips the self-only refusal. | `crates/gameplay/spell/src/spell/cast/prepare.rs:414` |
| 2 | Healing omits a separate caster flash. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/ordinary_combat.rs:1000` |
| 2 | Self eviction omits both movement effects. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:806` |
| 2 | The no-target text differs. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:401` |
| 1 | The unknown creature message differs. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:607` |
| 1 | The outfit change omits red magic. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:632` |
| 1 | A successful rope cast omits the initial puff. | `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs:771` |

## Second pass

Of 168 open rows, 110 have no matching action, 15 reach a publisher, 25 lack a cue and 18 show different text. The client also supplies generic feedback for 21 previously missing refusal texts. These reclassifications add no new gaps.

For monster actions I checked the attack, defence and summon schedules in `content/creatures/definitions/spell-native-profiles.json` against `crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs:400–411` and dedicated encounter handlers. NO_ACTION concerns the specific scripted action. A creature, unrelated attack, random voice or encounter reference alone does not execute it.

### Checks on the seven largest original groups

- Player projectiles are skipped at capture and observation. The missile path in `connection/serve/native_cues.rs:478` reads creature visuals. The client draws received events in `apps/client/src/features/0023-presentation/view/floors.rs:32–33`. No alternate player spell producer was found.
- Stored and memory cast refusals return dispositions. The client substitutes generic text. Only parameter feedback carries a private puff through `apps/client/src/features/local-spell-action-bar/protocol.rs:22`. Both party paths call the same chat handler, including `composed_admission/spells.rs:356`.
- Rune target refusals can include detail. The carried cast result at `rune_use_bridge/from_memory.rs:268` reduces cast errors to use dispositions. The client checks detail first at `0011-world-interaction/protocol.rs:279`. Ultimate Healing widens player targeting, so its missing refusal belongs with the target rule.
- The ability override at `ordinary_combat.rs:184` handles monk bonds. It does not change the disputed elemental impacts. Mass Spirit Mend queues a central area flash without the additional target effects.
- Both donor locators use less than 275. The inclusive limits at `spell-rules/src/locate.rs:67–80` are 250 and 275, affecting eight directions each.

Static review only. Generic refusal wording depends on the disposition and client route. No runtime checks were performed.
