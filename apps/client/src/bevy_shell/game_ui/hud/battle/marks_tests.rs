use super::*;
use oteryn_session::test_support::wire::world_spatial_entities::{
    NativeCreatureIcon, NativeCreatureIcons,
};
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, StepDirection};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn battle_caption_updates_and_clears_native_icon_counts() -> TestResult {
    let (mut app, _, outbox) = super::super::tests::app()?;
    let mut actor = WorldSpatialEntity {
        entity: EntityRef {
            identity: [2; 16],
            generation: 7,
        },
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        kind: EntityKind::Creature,
        motion: None,
        display_name: None,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 42,
        },
    };
    let plain = actor.detail;
    for (icon, expected) in [
        (Some((22, 3)), "Creature [Hazard 3]"),
        (Some((2, 0)), "Creature [Cross 0]"),
        (None, "Creature"),
    ] {
        actor.detail = if let Some((id, count)) = icon {
            EntityDetail::ActorWithIcons {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 42,
                icons: NativeCreatureIcons::new(&[NativeCreatureIcon {
                    category: 0,
                    id,
                    count,
                }])
                .map_err(|error| format!("{error:?}"))?,
            }
        } else {
            plain
        };
        outbox.bevy_hud_fixture(std::slice::from_ref(&actor), None);
        app.update();
        let world = app.world_mut();
        let caption = world
            .query::<(&RowCaption, &Text)>()
            .iter(world)
            .find_map(|(row, caption)| (row.0 == actor.entity).then_some(&caption.0))
            .ok_or("Battle caption")?;
        assert_eq!(caption, expected);
    }
    Ok(())
}
