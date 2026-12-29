//! A cast from a slot and the shades its cooldowns leave on the slots.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::live_client_tests::Live,
    },
    play::{BarAction, SpellAim},
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    actor_spell::{self, SpellCastIntent, SpellTarget},
    actor_spell_catalog as catalog, item_view, presentation,
};
use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

#[path = "batch14_strip.rs"]
mod batch14_strip;

/// The cooldowns after the cast: the spell's own and that of its group. Both last several
/// frames even on a loaded machine, where one frame can take most of a second.
const SPELL: Duration = Duration::from_secs(5);
const GROUP: Duration = Duration::from_secs(4);

/// How much of the slot is shaded, in percent.
fn shade(app: &mut App, number: usize) -> Option<f32> {
    let entity = named(app, &format!("Action slot {number} cooldown"))?;
    let node = app.world().get::<Node>(entity)?;
    match node.height {
        Val::Percent(height) if node.display != Display::None => Some(height),
        _ => None,
    }
}

fn vitals(mana: u32) -> TestResult<Vec<u8>> {
    Ok(
        actor_spell::encode_actor_vitals(&oteryn_session::ActorVitals {
            health: 100,
            max_health: 100,
            mana,
            max_mana: 100,
            soul: 5,
            ..default()
        })
        .map_err(|error| format!("{error:?}"))?,
    )
}

fn join(size: [u32; 2]) -> TestResult<Live> {
    let vitals = vitals(100)?;
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(|error| format!("{error:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let batches = presentation::encode_presentation_snapshot();
    let cooldowns = cooldowns(1_000, Vec::new())?;
    let light = catalog::SpellCatalogEntry {
        cast_index: 1,
        name: "Light Healing".into(),
        words: "exura".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![2],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    let intense = catalog::SpellCatalogEntry {
        cast_index: 2,
        name: "Intense Healing".into(),
        words: "exura gran".into(),
        ..light.clone()
    };
    let spells =
        catalog::encode_catalog(&[light, intense]).map_err(|error| format!("{error:?}"))?;
    let domains = [
        (3, &vitals),
        (9, &inventory),
        (11, &container),
        (19, &batches),
        (20, &cooldowns),
        (100, &spells),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    Live::new(size, &[4, 6, 15, 23, 287], &domains)
}

fn cooldowns(now: u64, entries: Vec<ActorCooldown>) -> TestResult<Vec<u8>> {
    Ok(presentation::encode_actor_cooldowns(&ActorCooldowns {
        server_now_ms: now,
        rtt_ms: None,
        entries,
    })
    .map_err(|error| format!("{error:?}"))?)
}

/// Clicks the first slot, which must cast Light Healing.
fn cast(live: &mut Live, command: u64) -> TestResult {
    live.client.click("the first slot", |app| {
        super::super::tests::slot(app, 0).ok()
    })?;
    let intent = actor_spell::encode_spell_cast_intent(&SpellCastIntent {
        spell: NonZeroU32::MIN,
        target: SpellTarget::None,
        aim_at_target: false,
    });
    live.server.command(
        command,
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        &intent,
    )
}

/// The shades of both slots shrink with the time left and go when it is over, not before.
/// `sent` is before the cooldowns were sent.
fn shades_run_out(client: &mut Client, sent: Instant) -> TestResult {
    let total = [SPELL, GROUP];
    let mut last = [None; 2];
    let mut shrank = [false; 2];
    let mut gone = [false; 2];
    // The cooldowns arrived before this, so the shades are at most as old as this says.
    let received = Instant::now();
    while gone != [true; 2] {
        let before = Instant::now();
        client.app.update();
        let after = Instant::now();
        for (index, total) in total.into_iter().enumerate() {
            let left = |passed: Duration| 100. * (1. - passed.as_secs_f32() / total.as_secs_f32());
            let Some(height) = shade(&mut client.app, index + 1) else {
                assert!(
                    after.duration_since(sent) + Duration::from_millis(5) >= total,
                    "slot {} is free after {:?}",
                    index + 1,
                    after.duration_since(sent)
                );
                gone[index] = true;
                continue;
            };
            assert!(!gone[index], "slot {} is shaded again", index + 1);
            let least = left(after.duration_since(sent)) - 0.5;
            let most = left(before.duration_since(received)) + 0.5;
            assert!(
                (least..=most).contains(&height),
                "slot {} is shaded to {height}, not {least} to {most}",
                index + 1
            );
            shrank[index] |= last[index].is_some_and(|last| height < last);
            last[index] = Some(height);
        }
        if before.duration_since(received) > SPELL + Duration::from_secs(5) {
            return Err("the shades stay".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(shrank, [true; 2]);
    Ok(())
}

#[test]
fn a_cast_shades_its_slot_and_its_group_until_each_cooldown_ends() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            let play = Live::play(&live.client.app).ok_or("play")?;
            for (slot, name, words) in [
                (0, "Light Healing", "exura"),
                (1, "Intense Healing", "exura gran"),
            ] {
                assert!(play.link.assign_bar_action(
                    slot,
                    BarAction::Spell {
                        name: name.into(),
                        words: words.into(),
                        aim: SpellAim::Facing,
                    }
                ));
            }
            assert_eq!(shade(&mut live.client.app, 1), None);
            cast(&mut live, 1)?;
            assert_eq!(shade(&mut live.client.app, 1), None);

            let millis = |time: Duration| u64::try_from(time.as_millis());
            let running = cooldowns(
                5_000,
                vec![
                    ActorCooldown {
                        kind: ActorCooldownKind::Spell,
                        id: 1,
                        expires_at_ms: 5_000 + millis(SPELL)?,
                    },
                    ActorCooldown {
                        kind: ActorCooldownKind::Group,
                        id: 2,
                        expires_at_ms: 5_000 + millis(GROUP)?,
                    },
                ],
            )?;
            let sent = Instant::now();
            live.server.push(
                presentation::STATE_DOMAIN_ACTOR_COOLDOWNS,
                1,
                presentation::DELTA_TYPE_ACTOR_COOLDOWNS_V1,
                &running,
            )?;
            live.server.accept(1, &[8, 1])?;
            // A cast is over for the session when its vitals arrive: here the mana it cost.
            live.server.push(
                actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                1,
                actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                &vitals(80)?,
            )?;
            live.client.wait("the shades", |app| {
                shade(app, 1).is_some() && shade(app, 2).is_some()
            })?;
            shades_run_out(&mut live.client, sent)?;
            // The slot works again.
            cast(&mut live, 2)?;
        }
        Ok(())
    })
}
