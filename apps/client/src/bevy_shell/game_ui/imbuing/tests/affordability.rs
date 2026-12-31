use super::*;
use oteryn_session::test_support::wire::{self, DomainSnapshot, imbuement_details as details};
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const ITEM: NonZeroU64 = NonZeroU64::MIN;
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn gap_0582_imbuement_affordability_and_protection_refusal() -> Result<(), Error> {
    run(true)
}

#[test]
fn imbuement_affordability_legacy_command_bytes() -> Result<(), Error> {
    run(false)
}

fn run(affordability: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, shrine(affordability)).await? })
        })?
        .join()
        .map_err(|_| "shrine test thread panicked")?
}

async fn shrine(affordability: bool) -> Result<(), Error> {
    let (owner, commands, outbox) = host().map_err(|error| error.to_string())?;
    let (client, peer) = tokio::io::duplex(64 * 1024);
    let (finished, hold) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(server(peer, affordability, hold));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"shrine test grant",
            client_build_id: "shrine-test",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: DEADLINE,
        },
    )
    .await;
    let session = match session {
        Ok(session) => session,
        Err(error) => {
            return Err(format!("shrine admission: {error}; peer: {:?}", peer.await?).into());
        }
    };
    assert_eq!(
        session.is_selected(details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1),
        affordability
    );
    let task = tokio::spawn(crate::play::run_session(session, commands, outbox));

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    while link(&app)?.imbue_carried_items().is_empty() {
        tokio::task::yield_now().await;
    }
    link(&app)?.open_imbue();
    app.update();
    let pick = control(app.world_mut(), |kind| {
        matches!(kind, Kind::Pick(Picker::Item))
    })?;
    app.world_mut().trigger(Activate { entity: pick });
    app.update();
    let item = control(app.world_mut(), |kind| matches!(kind, Kind::Item(ITEM)))?;
    app.world_mut().trigger(Activate { entity: item });
    while link(&app)?.imbue_panel().details.is_none() {
        app.update();
        tokio::task::yield_now().await;
    }
    app.update();
    // The first slot is occupied, and the offers of the second open on the first level.
    let slot = control(app.world_mut(), |kind| matches!(kind, Kind::Slot(1)))?;
    app.world_mut().trigger(Activate { entity: slot });
    app.update();
    if affordability {
        assert!(text_contains(app.world_mut(), "Gold cost covered"));
    }
    level(&mut app, 2)?;
    let offer = control(app.world_mut(), |kind| matches!(kind, Kind::Offer(0)))?;
    app.world_mut().trigger(Activate { entity: offer });
    app.update();
    if affordability {
        assert!(text_contains(app.world_mut(), "Insufficient gold"));
        let apply = control(app.world_mut(), |kind| matches!(kind, Kind::Apply))?;
        assert!(
            app.world()
                .get::<bevy::ui::InteractionDisabled>(apply)
                .is_none()
        );
        let protection = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find(|(text, _)| text.0 == "Request protection")
            .map(|(_, parent)| parent.parent())
            .ok_or("protection control")?;
        app.world_mut().trigger(Activate { entity: protection });
        while link(&app)?.imbue_panel().feedback != Some(details::IMBUEMENT_PROTECTION_REFUSAL) {
            tokio::task::yield_now().await;
        }
        app.update();
        assert!(text_contains(
            app.world_mut(),
            details::IMBUEMENT_PROTECTION_REFUSAL
        ));
        assert_eq!(link(&app)?.imbue_panel().window, panel_with_offers().window);
        level(&mut app, 1)?;
        let funded_offer = control(app.world_mut(), |kind| matches!(kind, Kind::Offer(1)))?;
        app.world_mut().trigger(Activate {
            entity: funded_offer,
        });
        app.update();
    } else {
        assert!(text_contains(app.world_mut(), "Balance: not supplied"));
        assert!(!text_contains(app.world_mut(), "Request protection"));
    }
    let apply = control(app.world_mut(), |kind| matches!(kind, Kind::Apply))?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(apply)
            .is_none()
    );
    app.world_mut().trigger(Activate { entity: apply });
    app.update();
    let confirm = control(app.world_mut(), |kind| matches!(kind, Kind::Confirm))?;
    app.world_mut().trigger(Activate { entity: confirm });
    finished
        .send(())
        .map_err(|_| "shrine peer stopped before completion")?;
    peer.await??;
    task.await?;
    Ok(())
}

/// Chooses the level whose offers are shown.
fn level(app: &mut App, tier: u8) -> Result<(), Error> {
    let level = control(
        app.world_mut(),
        |kind| matches!(kind, Kind::BaseType(found) if found == tier),
    )?;
    app.world_mut().trigger(Activate { entity: level });
    app.update();
    Ok(())
}

fn link(app: &App) -> Result<&crate::play::PlayLink, Error> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
        .ok_or_else(|| "missing active play".into())
}

fn control(world: &mut World, matches: impl Fn(Kind) -> bool) -> Result<Entity, Error> {
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find(|(_, control)| matches(control.kind))
        .map(|(entity, _)| entity)
        .ok_or_else(|| "missing shrine control".into())
}

fn text_contains(world: &mut World, text: &str) -> bool {
    world
        .query::<&Text>()
        .iter(world)
        .any(|label| label.0.contains(text))
}

fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn panel_with_offers() -> ImbuePanel {
    let mut fixture = panel();
    if let Some(window) = &mut fixture.window {
        window.offers.push(imbuement::ImbuementOffer {
            family: 2,
            tier: 1,
            gold: 250,
            requires_premium: false,
        });
    }
    fixture
}

async fn server(
    mut peer: DuplexStream,
    affordability: bool,
    hold: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), Error> {
    let bootstrap = read_frame(&mut peer).await?;
    let bootstrap_envelope = wire::decode_wire_envelope(&bootstrap)?;
    let offered = bootstrap_envelope
        .client_bootstrap()?
        .supported_capabilities;
    let mut selected = vec![4, 6, 68, 447];
    if affordability {
        assert!(offered.contains(&details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1));
        selected.push(details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1);
    }
    write_frame(
        &mut peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &selected,
        })?,
    )
    .await?;
    use wire::world_spatial_entities as entities;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: id(4),
            entities: vec![entities::WorldSpatialEntity {
                entity: entities::EntityRef {
                    identity: id(4),
                    generation: 1,
                },
                kind: entities::EntityKind::Player,
                position,
                motion: None,
                display_name: None,
                detail: entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let inventory =
        wire::item_view::encode_character_inventory(&wire::item_view::CharacterInventory {
            main_backpack: Some(wire::item_view::ItemEntry {
                handle: ITEM.saturating_add(1),
                appearance_id: 0,
                item_definition_ref: std::num::NonZeroU32::MIN.saturating_add(1),
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            }),
            entries: vec![wire::item_view::ItemEntry {
                handle: ITEM,
                appearance_id: 0,
                item_definition_ref: std::num::NonZeroU32::MIN,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            }],
            ..Default::default()
        })
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }

    let window = panel_with_offers().window.ok_or("window")?;
    let reply = details::Reply {
        item: ITEM,
        quotes: window
            .offers
            .iter()
            .map(|offer| details::Quote {
                family: offer.family,
                tier: offer.tier,
                gold: offer.gold,
                requires_premium: offer.requires_premium,
                recipe_available: true,
                success_percent: 100,
                materials: vec![details::Material {
                    definition_key: "oteryn:item.tibia.i11466".into(),
                    quantity: 25,
                }],
            })
            .collect(),
    };
    let payload = imbuement::encode_imbuement_reply(&imbuement::ImbuementReply {
        result: imbuement::ImbuementResult::Ok,
        window: Some(window),
    })
    .map_err(|error| format!("{error:?}"))?;
    exchange(
        &mut peer,
        1,
        85,
        &[8, 1, 16, 1],
        wire::CommandStatus::Accepted,
        &payload,
    )
    .await?;
    let (kind, payload) = if affordability {
        (
            6328,
            details::AffordabilityReply::from_funds(reply, 250).encode(),
        )
    } else {
        (731, details::encode_reply(&reply))
    };
    exchange(
        &mut peer,
        2,
        kind,
        &[8, 1],
        wire::CommandStatus::Accepted,
        &payload.map_err(|error| format!("{error:?}"))?,
    )
    .await?;
    exchange(
        &mut peer,
        3,
        if affordability { 6327 } else { 85 },
        &[8, 2, 16, 1, 24, 1, 32, 0],
        wire::CommandStatus::Rejected,
        if affordability {
            b"Sorry, not possible."
        } else {
            b""
        },
    )
    .await?;
    if affordability {
        exchange(
            &mut peer,
            4,
            85,
            &[8, 2, 16, 1, 24, 1, 32, 1],
            wire::CommandStatus::Rejected,
            &[],
        )
        .await?;
    }
    hold.await?;
    Ok(())
}

async fn exchange(
    peer: &mut DuplexStream,
    sequence: u64,
    kind: u32,
    payload: &[u8],
    status: wire::CommandStatus,
    reply: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (sequence, kind, payload)
    );
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, sequence, status, reply)?,
    )
    .await?;
    Ok(())
}
