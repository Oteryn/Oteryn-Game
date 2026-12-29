//! The health and mana bars after a vitals frame from the server.
use super::*;
use crate::{bevy_shell::game_ui::hud::wire_tests, play::run_session};
use oteryn_session::test_support::wire::{self, DomainSnapshot, actor_spell, item_view};

/// The shown number and the bar's filled part, of health or of mana.
fn bar(world: &mut World, mana: bool) -> Option<(String, Val)> {
    let label = world
        .query::<(&VitalLabel, &Text)>()
        .iter(world)
        .find_map(|(label, text)| (label.0 == mana).then(|| text.0.clone()))?;
    let fill = world
        .query::<(&VitalFill, &Node)>()
        .iter(world)
        .find_map(|(fill, node)| (fill.0 == mana).then_some(node.width))?;
    Some((label, fill))
}

fn vitals(health: u32, mana: u32) -> Result<Vec<u8>, String> {
    actor_spell::encode_actor_vitals(&ActorVitals {
        health,
        max_health: 200,
        mana,
        max_mana: 40,
        ..default()
    })
    .map_err(|error| format!("{error:?}"))
}

#[test]
fn a_vitals_frame_sets_the_health_and_mana_numbers_and_bars() -> TestResult {
    wire_tests::run(|| {
        let full = vitals(200, 40)?;
        let inventory =
            item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                .map_err(|error| format!("{error:?}"))?;
        let container = item_view::encode_open_container(&item_view::OpenContainer::default())
            .map_err(|error| format!("{error:?}"))?;
        let domains =
            [(3, &full), (9, &inventory), (11, &container)].map(|(domain_id, payload)| {
                DomainSnapshot {
                    domain_id,
                    revision: 1,
                    snapshot_type: 1,
                    payload,
                }
            });
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (session, mut peer) = wire_tests::admit(&[4, 6, 15], &domains).await?;
                let (mut app, commands, outbox) = app()?;
                let task = tokio::spawn(run_session(session, commands, outbox));
                wire_tests::until(&mut app, "the full bars", |world| {
                    bar(world, false) == Some(("200".into(), percent(100.)))
                        && bar(world, true) == Some(("40".into(), percent(100.)))
                })
                .await?;

                let frame = wire::encode_state_delta(
                    1,
                    1,
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                    1,
                    2,
                    actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                    &vitals(50, 30)?,
                )?;
                oteryn_session::write_frame(&mut peer, &frame).await?;
                wire_tests::until(&mut app, "the lower health", |world| {
                    bar(world, false).is_some_and(|(health, _)| health != "200")
                })
                .await?;
                let world = app.world_mut();
                assert_eq!(bar(world, false), Some(("50".into(), percent(25.))));
                assert_eq!(bar(world, true), Some(("30".into(), percent(75.))));
                task.abort();
                Ok(())
            })
    })
}
