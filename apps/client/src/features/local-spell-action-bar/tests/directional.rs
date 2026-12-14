//! Native action-bar controls through admission, ordinary cast wire and HUD feedback.
//! Crystal 201189f src/creatures/combat/spells.cpp:1238-1261: selected target
//! or direction fallback. Direction stays server-owned; no target means SpellTarget::None.
use crate::play::feature_local_spell_action_bar::view::spell_wire_test::open_spell_peer;
use oteryn_client_runtime::combat::{CombatCommand, CombatReport, run_combat};
use oteryn_client_runtime::spell::SpellFeedback;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_session::{SpellCastDisposition, SpellTarget};
use std::num::NonZeroU32;

type Error = Box<dyn std::error::Error + Send + Sync>;

// SPELL-D1 source order: Energy Wave, exevo vis hur. The pinned catalogue
// records Crystal ff7ede59 data/scripts/spells/attack/energy_wave.lua:87 and
// Canary 99902524 same path:48 as the needDirection(true) donor evidence.
const ENERGY_WAVE_INDEX: u32 = 71;

fn directional_spell() -> Result<NonZeroU32, Error> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/test-packs/spells/r25/catalog.json");
    let catalog: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut spells = catalog["bundles"]
        .as_array()
        .ok_or("spell bundles")?
        .iter()
        .map(|entry| &entry["bundle"]["spell"])
        .collect::<Vec<_>>();
    spells.sort_by(|left, right| {
        left["identity"]["key"]
            .as_str()
            .cmp(&right["identity"]["key"].as_str())
    });
    let spell = spells
        .get(ENERGY_WAVE_INDEX as usize - 1)
        .ok_or("Energy Wave index")?;
    assert_eq!(spell["identity"]["key"], "candidate:spell/energy_wave");
    assert_eq!(spell["words"], "exevo vis hur");
    assert_eq!(spell["targeting"]["needs_direction"], true);
    assert_eq!(spell["targeting"]["needs_target"], false);
    NonZeroU32::new(ENERGY_WAVE_INDEX).ok_or_else(|| "spell index".into())
}

fn check(targeted: bool, expected: SpellCastIntent, facing: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (mut session, peer) = open_spell_peer(targeted, expected, None).await?;
                    let energy_wave = directional_spell()?;
                    assert_eq!(expected.spell, energy_wave);
                    // These are the same Apply/Cast callbacks used by the native form.
                    let (link, mut commands, outbox) = crate::play::play_channel();
                    {
                        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
                        crate::play::feature_local_spell_action_bar::input::submit(
                            &mut mailbox,
                            &link.commands,
                            0,
                            &[energy_wave.to_string(), "".into(), "".into(), "".into()],
                        );
                        crate::play::feature_local_spell_action_bar::input::submit(
                            &mut mailbox,
                            &link.commands,
                            1,
                            &[],
                        );
                    }
                    let crate::combat_input::PlayCommand::Combat(command) = commands.try_recv()?
                    else {
                        return Err("native action bar did not queue ordinary combat".into());
                    };
                    assert_eq!(command, CombatCommand::Cast(energy_wave));
                    let command = if facing {
                        CombatCommand::CastFacing {
                            spell: energy_wave,
                            direction: None,
                        }
                    } else {
                        command
                    };
                    let mut feedback = SpellFeedback::default();
                    let report = run_combat(&mut session, &mut feedback, command).await?;
                    assert_eq!(
                        report,
                        CombatReport::Cast(SpellCastDisposition::TargetIllegal)
                    );
                    assert_eq!(feedback.text(), Some("Illegal target"));
                    outbox.battle_result(report, session.combat_state().copied(), None);
                    let mut view = crate::play::tests::view().map_err(|_| "view")?;
                    view.tick(&link).map_err(|_| "tick")?;
                    assert!(view.combat_status().contains("Illegal target"));
                    assert!(commands.try_recv().is_err());
                    peer.await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "spell targeting thread panicked")?
}

#[test]
fn clhud_native_bar_aims_at_the_admitted_attack_target() -> Result<(), Error> {
    check(
        true,
        SpellCastIntent {
            spell: NonZeroU32::new(ENERGY_WAVE_INDEX).ok_or("spell")?,
            target: SpellTarget::AttackTarget,
            aim_at_target: true,
        },
        false,
    )
}

#[test]
fn clhud_native_bar_without_opponent_keeps_directional_fallback() -> Result<(), Error> {
    check(
        false,
        SpellCastIntent {
            spell: NonZeroU32::new(ENERGY_WAVE_INDEX).ok_or("spell")?,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        false,
    )
}

#[test]
fn explicit_facing_cast_ignores_attack_target_on_real_wire() -> Result<(), Error> {
    check(
        true,
        SpellCastIntent {
            spell: NonZeroU32::new(ENERGY_WAVE_INDEX).ok_or("spell")?,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        true,
    )
}

#[test]
fn saved_cursor_binding_uses_facing_for_light_healing() -> Result<(), Error> {
    use crate::play::{BarAction, SpellAim, mailbox::lock, play_channel};
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    use oteryn_session::spell_catalog::{
        STATE_DOMAIN_ACTOR_SPELL_CATALOG, SpellCatalogEntry, encode_catalog_for_session,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let spell = NonZeroU32::MIN;
                    for needs_direction in [Some(false), None] {
                        let entry = SpellCatalogEntry {
                            cast_index: spell.get(),
                            name: "Light Healing".into(),
                            words: "exura".into(),
                            level: 1,
                            mana: 20,
                            mana_percent: false,
                            soul: 0,
                            learned: true,
                            available: true,
                            cooldown_groups: vec![],
                            rune_item: None,
                            needs_direction,
                            target_or_direction: None,
                        };
                        let encoded = encode_catalog_for_session(&[entry], true, false)
                            .map_err(|error| format!("{error:?}"))?;
                        let expected = SpellCastIntent {
                            spell,
                            target: SpellTarget::None,
                            aim_at_target: false,
                        };
                        let (mut session, peer) =
                            open_spell_peer(true, expected, Some((encoded, true))).await?;
                        let (link, mut commands, outbox) = play_channel();
                        outbox.spell_catalog_initialize(
                            true,
                            session
                                .gated_snapshot(STATE_DOMAIN_ACTOR_SPELL_CATALOG)
                                .map(|row| row.payload.clone()),
                        )?;
                        let entities = session.world_entities().ok_or("visible entities")?;
                        let actor = entities
                            .iter()
                            .find(|entity| &entity.entity.identity == entities.own_identity())
                            .ok_or("own actor")?;
                        let position = actor.position;
                        outbox.hotkey_own_actor(Some(*actor));
                        lock(&link.mailbox).bar_actions.cursor = Some((
                            Target::Position(position),
                            Selection {
                                position,
                                binding: None,
                            },
                        ));
                        assert!(link.assign_bar_action(
                            0,
                            BarAction::Spell {
                                name: "Light Healing".into(),
                                words: "exura".into(),
                                aim: SpellAim::Cursor,
                            },
                        ));
                        link.cast_spell_slot(NonZeroU32::MIN);
                        let crate::combat_input::PlayCommand::Combat(command) =
                            commands.try_recv()?
                        else {
                            return Err("saved binding did not queue combat".into());
                        };
                        let mut feedback = SpellFeedback::default();
                        let report = run_combat(&mut session, &mut feedback, command).await;
                        peer.await??;
                        assert_eq!(
                            report?,
                            CombatReport::Cast(SpellCastDisposition::TargetIllegal)
                        );
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "cursor binding test thread panicked")?
}

#[test]
fn saved_cursor_binding_casts_flame_strike_at_the_creature_two_tiles_away()
-> Result<(), Error> {
    use crate::play::{BarAction, SpellAim, mailbox::lock, play_channel};
    use oteryn_client_runtime::world_interaction::{Selection, Target};
    use oteryn_protocol_oteryn::actor_spell::CAPABILITY_SPELL_AIM_MODE_V1;
    use oteryn_session::SpellTargetPosition;
    use oteryn_session::spell_catalog::{
        STATE_DOMAIN_ACTOR_SPELL_CATALOG, SpellCatalogEntry, encode_catalog_for_session,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let spell = NonZeroU32::MIN;
                    let entry = SpellCatalogEntry {
                        cast_index: spell.get(),
                        name: "Flame Strike".into(),
                        words: "exori flam".into(),
                        level: 14,
                        mana: 20,
                        mana_percent: false,
                        soul: 0,
                        learned: true,
                        available: true,
                        cooldown_groups: vec![],
                        rune_item: None,
                        needs_direction: Some(false),
                        target_or_direction: None,
                    };
                    let encoded = encode_catalog_for_session(&[entry], true, false)
                        .map_err(|error| format!("{error:?}"))?;
                    let position = SpellTargetPosition { x: 102, y: 200, floor: 7 };
                    let expected = SpellCastIntent {
                        spell,
                        target: SpellTarget::Position(position),
                        aim_at_target: false,
                    };
                    let (mut session, peer) =
                        open_spell_peer(true, expected, Some((encoded, true))).await?;
                    assert!(session.is_selected(CAPABILITY_SPELL_AIM_MODE_V1));
                    let (link, mut commands, outbox) = play_channel();
                    outbox.spell_catalog_initialize(
                        true,
                        session
                            .gated_snapshot(STATE_DOMAIN_ACTOR_SPELL_CATALOG)
                            .map(|row| row.payload.clone()),
                    )?;
                    let entities = session.world_entities().ok_or("visible entities")?;
                    let actor = entities
                        .iter()
                        .find(|entity| &entity.entity.identity == entities.own_identity())
                        .ok_or("own actor")?;
                    let creature = entities
                        .iter()
                        .find(|entity| &entity.entity.identity != entities.own_identity())
                        .ok_or("creature")?;
                    assert_eq!(entities.iter().count(), 2);
                    assert_eq!(creature.position.x, actor.position.x + 2);
                    outbox.hotkey_own_actor(Some(*actor));
                    lock(&link.mailbox).bar_actions.cursor = Some((
                        Target::Creature(creature.entity),
                        Selection {
                            position: creature.position,
                            binding: None,
                        },
                    ));
                    assert!(link.assign_bar_action(
                        0,
                        BarAction::Spell {
                            name: "Flame Strike".into(),
                            words: "exori flam".into(),
                            aim: SpellAim::Cursor,
                        },
                    ));
                    link.cast_spell_slot(NonZeroU32::MIN);
                    let crate::combat_input::PlayCommand::Combat(command) = commands.try_recv()?
                    else {
                        return Err("saved binding did not queue combat".into());
                    };
                    assert!(matches!(
                        command,
                        CombatCommand::CastCursor { spell: index, position: target, .. }
                            if index == spell && target == position
                    ), "{command:?}");
                    let report = run_combat(&mut session, &mut SpellFeedback::default(), command).await?;
                    peer.await??;
                    assert_eq!(report, CombatReport::Cast(SpellCastDisposition::TargetIllegal));
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "Flame Strike cursor binding test thread panicked")?
}
