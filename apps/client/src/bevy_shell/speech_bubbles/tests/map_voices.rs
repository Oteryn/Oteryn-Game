//! The words of spells and the talk of NPCs over the map.
use super::*;
use crate::bevy_shell::owner::HostOwner;
use bevy::prelude::*;
use oteryn_session::{
    AppliedDelta, EntityDetail, EntityDisplayName, EntityKind, EntityRef, PresentationEvent,
    PresentationEventKind, SessionEvent, StepDirection, WorldSpatialEntity,
    spell_catalog::{SpellCatalogEntry, encode_catalog},
};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CASTER: EntityRef = EntityRef {
    identity: [3; 16],
    generation: 1,
};
const HEALING: u32 = 19;

fn actor(kind: EntityKind, entity: EntityRef) -> Result<WorldSpatialEntity, String> {
    Ok(WorldSpatialEntity {
        motion: None,
        display_name: Some(EntityDisplayName::new("Ally").map_err(|error| format!("{error:?}"))?),
        kind,
        entity,
        position: ActorPosition {
            x: 10,
            y: 2,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    })
}

/// A map with one actor on it.
fn app_with(
    actor: WorldSpatialEntity,
) -> Result<(App, crate::play::Outbox), Box<dyn std::error::Error>> {
    let (mut app, outbox) = bubble_app()?;
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(10, 2), 7, &[])?
        .with_entities(vec![actor])?;
    let mut host = app.world_mut().non_send_mut::<HostOwner>();
    host.play.as_mut().ok_or("play")?.view = view;
    Ok((app, outbox))
}

/// The server says that `CASTER` cast `spell`.
fn cast(app: &mut App, outbox: &crate::play::Outbox, serial: u64, spell: u32) -> TestResult {
    outbox.push(vec![SessionEvent::Presentation(AppliedDelta {
        server_sequence: serial,
        base_revision: serial - 1,
        new_revision: serial,
        value: vec![PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::SpellWords {
                caster: CASTER,
                position: ActorPosition {
                    x: 10,
                    y: 2,
                    floor: 7,
                },
                spell,
            },
        }],
    })]);
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "tick")?;
    }
    app.update();
    Ok(())
}

fn over_the_map(app: &App) -> Vec<(String, [u8; 3])> {
    app.world()
        .resource::<super::super::SpeechBubbles>()
        .texts
        .iter()
        .map(|text| (text.compose(), colour(text.mode())))
        .collect()
}

fn wait(app: &mut App, ms: u64) {
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_millis(ms));
    app.update();
}

#[test]
fn the_words_of_a_spell_stand_over_its_caster_for_three_seconds() -> TestResult {
    let (mut app, outbox) = app_with(actor(EntityKind::Player, CASTER)?)?;
    let catalog = encode_catalog(&[SpellCatalogEntry {
        cast_index: HEALING,
        name: "Healing".into(),
        words: "exura".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![1],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }])
    .map_err(|error| format!("{error:?}"))?;
    crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
        &outbox, catalog,
    )?;
    cast(&mut app, &outbox, 1, HEALING)?;
    let words = ("exura".to_owned(), [254, 101, 0]);
    assert_eq!(over_the_map(&app), std::slice::from_ref(&words));
    // The catalog of the server does not have this one.
    cast(&mut app, &outbox, 2, HEALING + 1)?;
    assert_eq!(over_the_map(&app), std::slice::from_ref(&words));
    wait(&mut app, 2999);
    assert_eq!(over_the_map(&app), [words]);
    wait(&mut app, 1);
    assert!(over_the_map(&app).is_empty());

    // The option of the player silences the others.
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let view = &mut host.play.as_mut().ok_or("play")?.view;
        let mut preferences = view.preferences().clone();
        preferences.game_window.other_spells = false;
        view.set_preferences(preferences)?;
    }
    cast(&mut app, &outbox, 3, HEALING)?;
    assert!(over_the_map(&app).is_empty());
    Ok(())
}

#[test]
fn an_npc_talks_in_light_blue_and_a_player_in_yellow() -> TestResult {
    let speaker = EntityRef {
        identity: [0; 16],
        generation: 1,
    };
    for (kind, text, colour) in [
        (
            EntityKind::Npc,
            "Ally says:\nJust ask for a trade.",
            [95, 247, 247],
        ),
        (
            EntityKind::Player,
            "Ally says:\nJust ask for a {trade}.",
            [239, 239, 0],
        ),
    ] {
        let (mut app, outbox) = app_with(actor(kind, speaker)?)?;
        let line = local("Ally", "Just ask for a {trade}.", 10);
        receive(&mut app, &outbox, vec![line], 1);
        assert_eq!(over_the_map(&app), [(text.to_owned(), colour)]);
    }
    Ok(())
}
