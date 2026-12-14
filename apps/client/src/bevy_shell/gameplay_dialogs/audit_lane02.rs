use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{PlayView, Pushed, play_channel},
};
use oteryn_client_runtime::raw_feature::house_rotation;
use oteryn_session::{
    ActorPosition,
    world_map::{MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot},
};

#[test]
fn clicked_base_furniture_sends_its_placement_and_revision()
-> Result<(), Box<dyn std::error::Error>> {
    let _ = clicked_base_furniture()?;
    Ok(())
}

#[test]
fn clicked_base_furniture_refusal_opens_feedback() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{CommandStatus, GatedCommandResult};
    let (owner, outbox, command) = clicked_base_furniture()?;
    let payload = house_rotation::Reply::Applied(house_rotation::UseDisposition::Rejected)
        .encode()
        .ok_or("rotation refusal")?;
    outbox.bevy_properties_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload,
        },
    );
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .house_rotation_panel();
    assert!(panel.open, "the refusal must be visible");
    assert_eq!(panel.feedback, "The server refused the action");
    Ok(())
}

type ClickedFurniture = (
    HostOwner,
    crate::play::Outbox,
    oteryn_client_runtime::raw_feature::FeatureCommand,
);

fn clicked_base_furniture() -> Result<ClickedFurniture, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_property_items_selected();
    outbox.bevy_world_look_selected();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    let origin = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let position = ActorPosition { x: 101, ..origin };
    let digest = [4; 32];
    view.apply_pushed(&Pushed {
        map: Some(Box::new(WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [2; 32],
                bundle_digest: digest,
                reset_epoch: 1,
                origin,
                first_visible_floor: 7,
            },
            tiles: vec![MapTile {
                position,
                items: vec![MapItem {
                    definition: MapDefinition::Item(std::num::NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::BaseOrdinal {
                        ordinal: 3,
                        object_revision: 9,
                    },
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 0,
            }],
        })),
        ..Default::default()
    })?;
    owner.play = Some(super::super::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    owner.request_world_context(TileCoord::new(position.x, position.y));
    let id = owner.dialogs.pending.as_ref().ok_or("world menu")?.id;
    assert!(owner.choose_dialog(id, Choice::Rotate));
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("rotation command missing".into());
    };
    let mut placement = digest.to_vec();
    let key = (101_u64 << 32) | (100_u64 << 16) | (7_u64 << 8) | 3;
    placement.extend(key.to_be_bytes());
    assert_eq!(
        house_rotation::Request::decode(&command.payload),
        Some(house_rotation::Request::Rotate(
            house_rotation::Target::Base(
                oteryn_session::world_context::world_object::WorldObjectTarget {
                    placement,
                    expected_revision: 9,
                },
            )
        )),
    );
    Ok((owner, outbox, command))
}

#[test]
fn accepted_house_bid_refreshes_auction_fields() -> Result<(), Box<dyn std::error::Error>> {
    use bevy::asset::AssetPlugin;
    use oteryn_session::{CommandStatus, GatedCommandResult, property_services::house as wire};
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    link.bevy_house_list_fixture();
    link.house_edit(3, "1250".into());
    link.house_edit(6, "CONFIRM".into());
    link.house_request(2);
    let bid = outbox
        .fixture_feature_command(commands.try_recv()?)
        .ok_or("bid command missing")?;
    let result = |id, payload| GatedCommandResult {
        command_id: id,
        server_sequence: id,
        status: CommandStatus::Accepted,
        payload,
    };
    outbox.bevy_properties_result(
        &bid,
        &result(1, wire::encode_house_result(wire::HouseDisposition::Ok, 8)),
    );
    owner.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner);
    install(&mut app);
    app.update();
    let query = commands
        .try_recv()
        .ok()
        .and_then(|marker| outbox.fixture_feature_command(marker))
        .ok_or("a committed bid should request fresh auction fields")?;
    assert_eq!(query.kind, wire::COMMAND_TYPE_HOUSE_QUERY);
    let payload = wire::encode_house_page(
        &[wire::HouseSummary {
            details: None,
            house: "oteryn:house.test".into(),
            kind: wire::HouseKind::PrivateHouse,
            state: 2,
            rent: 100,
            revision: 8,
            acl_revision: 7,
            owned: false,
            move_out_ms: None,
            price: 300,
            ends_ms: Some(9_000),
            own_maximum: Some(1250),
        }],
        None,
        true,
    )
    .map_err(|e| format!("{e:?}"))?;
    outbox.bevy_properties_result(&query, &result(2, payload));
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner.play.as_ref().ok_or("play")?.link.house_panel();
    let row = panel.model.page.rows.first().ok_or("bid row")?;
    assert_eq!(
        (row.price, row.ends, row.maximum),
        (300, Some(9_000), Some(1250))
    );
    Ok(())
}
