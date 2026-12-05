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

#[test]
fn battle_rows_show_and_clear_server_party_shields() -> TestResult {
    use oteryn_client_runtime::party_skull::PartyIcon;
    use oteryn_session::{AppliedDelta, SessionEvent};

    let (mut app, _, outbox) = super::super::tests::app()?;
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    outbox.bevy_pvp_initialize();
    let world = app.world_mut();
    let target = world.query::<&RowCaption>().single(world)?.0;
    let mut images = Vec::new();
    for (revision, value) in (1..=11).chain(std::iter::once(0)).enumerate() {
        let revision = revision as u64;
        outbox.push(vec![SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: revision + 1,
            base_revision: revision,
            new_revision: revision + 1,
            value: vec![PartyIcon {
                entity: target,
                shield: value,
                skull: 0,
            }],
        })]);
        app.update();
        let world = app.world_mut();
        let image = world
            .query::<(&Name, &Node, &ImageNode)>()
            .iter(world)
            .find_map(|(name, node, image)| {
                (name.as_str() == "Battle party shield" && node.display != Display::None)
                    .then_some(&image.image)
            });
        if value == 0 {
            assert!(image.is_none(), "party shield should clear for zero");
        } else {
            let handle = image.ok_or(format!("visible party shield for value {value}"))?;
            let pixels = world
                .resource::<Assets<Image>>()
                .get(handle)
                .and_then(|image| image.data.as_ref())
                .ok_or("glyph pixels")?;
            assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] != 0));
            images.push(pixels.clone());
        }
    }
    assert_ne!(images[0], images[1], "inviting and invited");
    assert_ne!(images[2], images[4], "member and shared experience");
    Ok(())
}
