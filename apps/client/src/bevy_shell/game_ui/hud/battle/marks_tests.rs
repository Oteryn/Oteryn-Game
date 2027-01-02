use super::*;
use oteryn_session::test_support::wire::world_spatial_entities::{
    NativeCreatureIcon, NativeCreatureIcons,
};
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, StepDirection};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// How many of the creature's own icons its row shows.
pub(super) fn shown_icons(world: &mut World, target: EntityRef) -> usize {
    world
        .query::<(&glyphs::IconSlot, &ImageNode, &Node)>()
        .iter(world)
        .filter(|(slot, image, node)| {
            slot.0 == target && node.display == Display::Flex && image.image != Handle::default()
        })
        .count()
}

#[test]
fn battle_caption_is_the_name_alone_with_and_without_native_icons() -> TestResult {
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
        (Some((22, 3)), "Creature"),
        (Some((2, 0)), "Creature"),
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
        assert_eq!(
            shown_icons(world, actor.entity),
            usize::from(icon.is_some())
        );
    }
    Ok(())
}

#[test]
fn battle_rows_show_and_clear_server_party_shields() -> TestResult {
    let images = party_mark_images("Battle party shield", 11, |value| (value, 0))?;
    assert_ne!(images[0], images[1], "inviting and invited");
    assert_ne!(images[2], images[4], "member and shared experience");
    Ok(())
}

#[test]
fn battle_rows_show_and_clear_all_six_server_skull_glyphs() -> TestResult {
    let mut images = party_mark_images("Battle skull", 6, |value| (2, value))?;
    images.sort_unstable();
    images.dedup();
    assert_eq!(images.len(), 6);
    Ok(())
}

fn party_mark_images(
    mark: &str,
    variants: u8,
    values: impl Fn(u8) -> (u8, u8),
) -> TestResult<Vec<Vec<u8>>> {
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
    for (revision, value) in (1..=variants).chain(std::iter::once(0)).enumerate() {
        let revision = revision as u64;
        let (shield, skull) = values(value);
        outbox.push(vec![SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: revision + 1,
            base_revision: revision,
            new_revision: revision + 1,
            value: vec![PartyIcon {
                entity: target,
                shield,
                skull,
            }],
        })]);
        app.update();
        let world = app.world_mut();
        let image = world
            .query::<(&Name, &Node, &ImageNode)>()
            .iter(world)
            .find_map(|(name, node, image)| {
                (name.as_str() == mark && node.display != Display::None).then_some(&image.image)
            });
        if value == 0 {
            assert!(image.is_none(), "{mark} should clear for zero");
        } else {
            let handle = image.ok_or(format!("visible {mark} for value {value}"))?;
            let pixels = world
                .resource::<Assets<Image>>()
                .get(handle)
                .and_then(|image| image.data.as_ref())
                .ok_or("glyph pixels")?;
            assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
            images.push(pixels.clone());
        }
    }
    Ok(images)
}

#[test]
fn background_party_icon_refusals_appear_in_battle_feedback() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{
        boss_encounter::COMMAND_BUSY_REFUSAL,
        raw_feature::{CommandStatus, GatedCommandResult},
    };
    for (payload, expected) in [
        (vec![], "The server refused the party icon request."),
        (vec![0xff], "Invalid party icons reply"),
        (
            COMMAND_BUSY_REFUSAL.to_vec(),
            "The server is busy. Party icons will retry shortly.",
        ),
    ] {
        let (mut app, mut commands, outbox) = super::super::tests::app()?;
        outbox.bevy_pvp_initialize();
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let play = owner.play.as_mut().ok_or("play")?;
            assert!(!play.link.party_skull_panel().open);
            play.view
                .tick(&play.link)
                .map_err(|error| format!("{error:?}"))?;
        }
        let command = std::iter::from_fn(|| commands.try_recv().ok())
            .find_map(|command| match command {
                PlayCommand::Feature(command) if command.kind == 155 => Some(command),
                _ => None,
            })
            .ok_or("background icon query")?;
        assert!(command.payload.is_empty());
        outbox.bevy_pvp_result(
            &command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: if payload == [0xff] {
                    CommandStatus::Accepted
                } else {
                    CommandStatus::Rejected
                },
                payload,
            },
        );
        app.update();
        let world = app.world_mut();
        assert!(
            world
                .query_filtered::<&Text, With<super::Feedback>>()
                .iter(world)
                .any(|text| text.0.contains(expected)),
            "{expected}"
        );
    }
    Ok(())
}
