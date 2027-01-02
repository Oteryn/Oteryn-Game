//! CTEST-13: one USE mechanic per test, from the player's click over the wire to the state the
//! player sees. The scripted peer answers with the result and the domain delta that the server
//! commits for the mechanic.
use super::use_receipts::{Error, admit, admit_item_peer, exchange, identity};
use crate::play::feature_0004_item_view_move::state::GroundItem;
use crate::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_client_ui::world_interaction::menu::Menu;
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, CharacterInventory, CommandStatus, ItemEntry};
use std::time::Duration;
use wire::world_map::{
    DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1, MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader,
    STATE_DOMAIN_WORLD_MAP_VIEW, WorldMapViewDelta, WorldMapViewSnapshot,
};
use wire::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    encode_item_use_intent, encode_use_result,
};
use wire::world_spatial_entities as spatial;

#[cfg(bevy_shell)]
#[path = "crowded_tile.rs"]
mod crowded_tile;

const CAPS: &[u32] = &[4, 6, 11, 15, 18, 499];
const LIMIT: Duration = Duration::from_secs(10);
/// The admitted actor of `admit_item_peer`, and the tile east of it that is used.
const OWN: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const SPOT: ActorPosition = ActorPosition { x: 101, ..OWN };
const HEADER: MapViewHeader = MapViewHeader {
    content_generation: [1; 32],
    bundle_digest: [2; 32],
    reset_epoch: 1,
    origin: OWN,
    first_visible_floor: 7,
};
const BACKPACK: u32 = 2854;

/// What the click is made with.
#[derive(Clone, Copy)]
enum Click {
    /// Use on the map object itself.
    Object,
    /// Use with: the carried tool on the map object.
    ToolOnObject,
    /// Use on the carried item.
    Carried,
    /// Use with: the first carried item on the second.
    CarriedOnCarried,
}

/// What the server commits.
#[derive(Clone, Copy)]
enum Commit {
    /// The object's appearance changes.
    Object(u16),
    /// The carried items are replaced, as `(handle, appearance, count)`.
    Carried(&'static [(u64, u16, u32)]),
    /// The own actor stands somewhere else.
    Moved(ActorPosition),
    Refused(UseDisposition),
}

struct Case {
    click: Click,
    object: Option<u16>,
    carried: &'static [(u64, u16, u32)],
    commit: Commit,
    feedback: &'static str,
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn item((handle, appearance, count): (u64, u16, u32)) -> Result<ItemEntry, Error> {
    Ok(ItemEntry {
        handle: handle.try_into()?,
        item_definition_ref: u32::from(appearance).try_into()?,
        count: count.try_into()?,
        sub_type: 0,
        appearance_id: appearance,
    })
}

fn items(carried: &[(u64, u16, u32)]) -> Result<CharacterInventory, Error> {
    Ok(CharacterInventory {
        main_backpack: Some(item((1, u16::try_from(BACKPACK)?, 1))?),
        entries: carried
            .iter()
            .copied()
            .map(item)
            .collect::<Result<_, _>>()?,
        equipment: Vec::new(),
    })
}

/// The used tile: one nonmovable base object, named by its placement and revision.
fn tile(appearance: u16, object_revision: u64) -> Result<MapTile, Error> {
    Ok(MapTile {
        position: SPOT,
        items: vec![MapItem {
            definition: MapDefinition::Item(u32::from(appearance).try_into()?),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::BaseOrdinal {
                ordinal: 0,
                object_revision,
            },
            appearance_id: appearance,
        }],
        more: false,
        ground_speed: 0,
    })
}

fn object_target() -> WorldObjectTarget {
    let mut placement = HEADER.bundle_digest.to_vec();
    placement.extend(0x0065_0064_0700_u64.to_be_bytes());
    WorldObjectTarget {
        placement,
        expected_revision: 3,
    }
}

fn intent(case: &Case) -> Result<Vec<u8>, Error> {
    let carried = |index: usize| -> Result<_, Error> {
        Ok(item(*case.carried.get(index).ok_or("carried item")?)?.handle)
    };
    let mut intent = UseIntent {
        target: UseTarget::WorldObject(object_target()),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    };
    match case.click {
        Click::Object => {}
        Click::ToolOnObject => {
            intent.target = UseTarget::Item(carried(0)?);
            intent.use_with_map_item = Some(MapUseTarget::Object(object_target()));
        }
        Click::Carried => intent.target = UseTarget::Item(carried(0)?),
        Click::CarriedOnCarried => {
            intent.target = UseTarget::Item(carried(0)?);
            intent.use_with_map_item = Some(MapUseTarget::Item(carried(1)?));
        }
    }
    Ok(encode_item_use_intent(&intent).map_err(debug)?)
}

/// The domain, its base revision, the delta type and the payload.
type Delta = (u32, u64, u32, Vec<u8>);

/// The committed change as the server sends it.
fn committed(commit: Commit) -> Result<Option<Delta>, Error> {
    Ok(match commit {
        Commit::Object(appearance) => {
            let delta = WorldMapViewDelta {
                header: HEADER,
                tiles: vec![tile(appearance, 4)?],
                cleared: Vec::new(),
            };
            let payload =
                wire::world_map::encode_world_map_delta(&HEADER, &delta).map_err(debug)?;
            Some((
                STATE_DOMAIN_WORLD_MAP_VIEW,
                1,
                DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
                payload,
            ))
        }
        Commit::Carried(after) => {
            let payload = wire::item_view::encode_character_inventory_with_appearances(
                &items(after)?,
                false,
                true,
            )
            .map_err(debug)?;
            Some((
                wire::item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                0,
                wire::item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                payload,
            ))
        }
        Commit::Moved(position) => {
            let own = spatial::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: spatial::EntityKind::Player,
                entity: spatial::EntityRef {
                    identity: identity(4),
                    generation: 1,
                },
                position,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            };
            let payload = spatial::encode_world_spatial_entities_delta_with_item_handles(
                &spatial::WorldSpatialEntitiesDelta {
                    content_generation: HEADER.content_generation,
                    actor_position: position,
                    enter: Vec::new(),
                    update: vec![own],
                    leave: Vec::new(),
                },
            )
            .map_err(debug)?;
            Some((1, 1, spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, payload))
        }
        Commit::Refused(_) => None,
    })
}

fn act(case: &Case, view: &mut PlayView, link: &PlayLink) -> Result<(), Error> {
    let spot = TileCoord::new(SPOT.x, SPOT.y);
    let arm = |index: usize| -> Result<(), Error> {
        let source = item(*case.carried.get(index).ok_or("carried item")?)?;
        assert!(link.inventory_select(source.handle));
        assert!(link.inventory_use_with());
        Ok(())
    };
    match case.click {
        Click::Object => {
            let menu = view.world_context(spot, link).ok_or("object menu")?;
            assert!(view.world_context_choose(link, &menu, Action::Use));
        }
        Click::ToolOnObject => {
            arm(0)?;
            assert!(link.use_with_armed());
            view.primary_click(spot, link).map_err(debug)?;
        }
        Click::Carried => {
            let source = item(*case.carried.first().ok_or("carried item")?)?;
            let menu = Menu::new(Target::Item(source.handle), false, false);
            assert!(view.world_context_choose(link, &menu, Action::Use));
        }
        Click::CarriedOnCarried => {
            arm(0)?;
            arm(1)?;
        }
    }
    assert!(!link.use_with_armed());
    Ok(())
}

/// Whether the player sees the committed change.
fn shown(case: &Case, view: &PlayView, link: &PlayLink) -> Result<bool, Error> {
    // The view's own map objects: what its scene draws and its clicks hit on the used tile.
    let on_tile = |appearance: u16| {
        view.ground_items.iter().any(|target| {
            matches!(target.item, Some(GroundItem::Map { position, item, .. })
                if position == SPOT && item.appearance_id == appearance)
        })
    };
    let rows = |carried| -> Result<bool, Error> {
        let expected = items(carried)?;
        let panel = link.inventory_panel();
        Ok(panel.rows().into_iter().eq(expected
            .main_backpack
            .into_iter()
            .chain(expected.entries)))
    };
    Ok(match case.commit {
        Commit::Object(after) => on_tile(after) && !case.object.is_some_and(on_tile),
        Commit::Carried(after) => rows(after)? && case.object.is_none_or(on_tile),
        Commit::Moved(position) => {
            view.own() == TileCoord::new(position.x, position.y) && view.floor() == position.floor
        }
        Commit::Refused(_) => {
            rows(case.carried)? && case.object.is_none_or(on_tile) && view.floor() == OWN.floor
        }
    })
}

async fn until(
    what: &str,
    view: &mut PlayView,
    link: &PlayLink,
    mut done: impl FnMut(&PlayView) -> Result<bool, Error>,
) -> Result<(), Error> {
    tokio::time::timeout(LIMIT, async {
        loop {
            view.tick(link).map_err(debug)?;
            if done(view)? {
                return Ok(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("{what} was never shown"))?
}

async fn scenario(case: Case) -> Result<(), Error> {
    let before = items(case.carried)?;
    let snapshot = WorldMapViewSnapshot {
        header: HEADER,
        tiles: case
            .object
            .map(|appearance| tile(appearance, 3))
            .transpose()?
            .into_iter()
            .collect(),
    };
    let map = wire::world_map::encode_world_map_snapshot(&snapshot).map_err(debug)?;
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let (session, admitted) = tokio::join!(
        admit(client, CAPS),
        admit_item_peer(&mut server, CAPS, &before, Some(&map))
    );
    admitted?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    let mut view = PlayView::new(TileCoord::new(OWN.x, OWN.y), OWN.floor, &[]).map_err(debug)?;
    view.set_live_map(&snapshot).map_err(debug)?;
    let unchanged = Case {
        commit: Commit::Refused(UseDisposition::Rejected),
        ..case
    };
    until("the state before the click", &mut view, &link, |view| {
        shown(&unchanged, view, &link)
    })
    .await?;

    act(&case, &mut view, &link)?;
    let disposition = match case.commit {
        Commit::Refused(disposition) => disposition,
        _ => UseDisposition::Committed,
    };
    tokio::time::timeout(
        LIMIT,
        exchange(
            &mut server,
            0,
            COMMAND_TYPE_USE_INTENT,
            &intent(&case)?,
            CommandStatus::Accepted,
            &encode_use_result(disposition).map_err(debug)?,
        ),
    )
    .await
    .map_err(|_| "the use command was never sent")??;
    if let Some((domain, base, kind, payload)) = committed(case.commit)? {
        let delta = wire::encode_state_delta(1, 42, domain, base, base + 1, kind, &payload)?;
        oteryn_session::write_frame(&mut server, &delta).await?;
    }
    until(case.feedback, &mut view, &link, |view| {
        Ok(link.world_context_feedback().as_deref() == Some(case.feedback)
            && shown(&case, view, &link)?)
    })
    .await?;
    drop(link);
    tokio::time::timeout(LIMIT, task)
        .await
        .map_err(|_| "the play session never ended")??;
    Ok(())
}

fn play(case: Case) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> { oteryn_client_runtime::ClientRuntime::new()?.block_on(scenario(case))? })?
        .join()
        .map_err(|_| "world use scenario panicked")?
}

const COMPLETED: &str = "Use: completed";
const WITH_COMPLETED: &str = "Use with: completed";

#[test]
fn m05_using_a_closed_door_shows_it_open() -> Result<(), Error> {
    play(Case {
        click: Click::Object,
        object: Some(1629),
        carried: &[],
        commit: Commit::Object(1630),
        feedback: COMPLETED,
    })
}

#[test]
fn m06_a_key_opens_its_locked_door_and_a_wrong_key_does_not() -> Result<(), Error> {
    let key = |commit, feedback| Case {
        click: Click::ToolOnObject,
        object: Some(1628),
        carried: &[(2, 2968, 1)],
        commit,
        feedback,
    };
    play(key(
        Commit::Refused(UseDisposition::KeyMismatch),
        "Use with: wrong key",
    ))?;
    play(key(Commit::Object(1630), WITH_COMPLETED))
}

#[test]
fn m07_a_rope_on_a_rope_spot_lifts_the_player_one_floor() -> Result<(), Error> {
    play(Case {
        click: Click::ToolOnObject,
        object: Some(386),
        carried: &[(2, 3003, 1)],
        commit: Commit::Moved(ActorPosition {
            x: 101,
            y: 101,
            floor: 6,
        }),
        feedback: WITH_COMPLETED,
    })
}

#[test]
fn m08_a_shovel_opens_a_stone_pile() -> Result<(), Error> {
    play(Case {
        click: Click::ToolOnObject,
        object: Some(867),
        carried: &[(2, 3457, 1)],
        commit: Commit::Object(868),
        feedback: WITH_COMPLETED,
    })
}

#[test]
fn i13_opening_a_reward_bag_replaces_it_with_its_prize() -> Result<(), Error> {
    play(Case {
        click: Click::Carried,
        object: None,
        carried: &[(2, 6570, 1)],
        commit: Commit::Carried(&[(3, 3598, 10)]),
        feedback: COMPLETED,
    })
}

#[test]
fn w19b_a_seed_used_on_a_pot_shows_the_planted_pot() -> Result<(), Error> {
    play(Case {
        click: Click::CarriedOnCarried,
        object: None,
        carried: &[(2, 13_844, 2), (3, 306, 1)],
        commit: Commit::Carried(&[(2, 13_844, 1), (4, 14_031, 1)]),
        feedback: WITH_COMPLETED,
    })
}

#[test]
fn w19e_rust_remover_turns_rusty_armor_into_clean_armor() -> Result<(), Error> {
    play(Case {
        click: Click::CarriedOnCarried,
        object: None,
        carried: &[(2, 9016, 1), (3, 8908, 1)],
        commit: Commit::Carried(&[(4, 3353, 1)]),
        feedback: WITH_COMPLETED,
    })
}
