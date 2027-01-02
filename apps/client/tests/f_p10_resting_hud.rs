use oteryn_client::play::{PlayView, play_channel};
use oteryn_protocol_oteryn::{
    actor_spell::{ActorVitals, decode_actor_vitals, encode_actor_vitals},
    world_spatial::{ActorPosition, WorldSpatialObservation},
};
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, SessionEvent};

#[test]
fn resting_boundary_leaves_hud_resources_to_authoritative_vitals()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(6, 1), 8, &[])?;
    view.enable_resource_hud(true);
    let mut preferences = view.preferences().clone();
    preferences.resource_hud.soul = true;
    view.set_preferences(preferences)?;
    let before = ActorVitals {
        health: 100,
        max_health: 185,
        mana: 10,
        max_mana: 90,
        soul: 5,
        ..Default::default()
    };
    let after = ActorVitals {
        health: 122,
        mana: 70,
        soul: 6,
        ..before
    };
    let vitals = |revision, value| -> Result<_, Box<dyn std::error::Error>> {
        let payload = encode_actor_vitals(&value).map_err(|error| format!("{error:?}"))?;
        let value = decode_actor_vitals(&payload).map_err(|error| format!("{error:?}"))?;
        Ok(SessionEvent::ActorVitals(AppliedDelta {
            server_sequence: revision + u64::from(revision > 1),
            base_revision: revision - 1,
            new_revision: revision,
            value,
        }))
    };

    outbox.push(vec![vitals(1, before)?]);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(
        view.resource_status()
            .contains("HP 100/185   MP 10/90   ◇ Soul: 5")
    );

    outbox.push(vec![SessionEvent::WorldSpatial(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: WorldSpatialObservation {
            content_generation: [7; 32],
            actor_position: ActorPosition {
                x: 5,
                y: 1,
                floor: 8,
            },
        },
    })]);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(view.own(), TileCoord::new(5, 1));
    assert!(
        view.resource_status()
            .contains("HP 100/185   MP 10/90   ◇ Soul: 5")
    );

    outbox.push(vec![vitals(2, after)?]);
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert!(
        view.resource_status()
            .contains("HP 122/185   MP 70/90   ◇ Soul: 6")
    );
    assert_eq!(
        commands.try_recv().err(),
        Some(tokio::sync::mpsc::error::TryRecvError::Empty)
    );
    Ok(())
}
