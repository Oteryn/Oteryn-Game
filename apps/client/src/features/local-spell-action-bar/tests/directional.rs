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
