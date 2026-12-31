//! LOOK as a player uses it: the text of every visible creature, NPC, corpse, map object and
//! ground tile. A refusal ("target unavailable" in the client) is never a PASS. The expected
//! names come from the authored content, never from the served text. Browse Field is checked at the
//! same viewpoints on the tiles in reach.

use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::item_look as look;
use oteryn_protocol_oteryn::item_view::{ItemEntry, WorldTilePosition};
use oteryn_protocol_oteryn::world_map::{MapDefinition, MapItem, MapOrigin};
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
use oteryn_protocol_oteryn::{browse_field, container_tree as tree};
use serde_json::Value;
use std::num::NonZeroU32;

/// The server admits ten LOOKs a second (`item_look.rs`, `ITEM_LOOK_COMMANDS_PER_SECOND`).
const PACE: Duration = Duration::from_millis(115);
/// The part of the screen around a viewpoint whose tiles are read.
const VIEW: (u16, u16) = (7, 5);
/// Occurrences kept per definition, so one without a standing tile beside it has others.
const OCCURRENCES: usize = 6;

/// The served description of one target; any refusal is an error that names it.
pub(super) async fn text(
    client: &mut DevClientSession,
    target: look::ItemLookTarget,
) -> TestResult<String> {
    let selection = look::ItemLookSelection { extended: true };
    let payload = look::encode_item_look_intent_for(look::ItemLookIntent { target }, selection)
        .map_err(|error| format!("look-encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        look::ITEM_LOOK_CAPABILITY_ID.ok_or("Look capability absent")?,
        look::ITEM_LOOK_COMMAND_ID.ok_or("Look command absent")?,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("look-refused: {:?}", reply.status).into());
    }
    match look::decode_item_look_result_for(&reply.payload, selection) {
        Ok(look::ItemLookResult::Text(text)) => Ok(text),
        Ok(refused) => Err(format!("look-refused: {refused:?}").into()),
        Err(error) => Err(format!("look-decode: {error:?}").into()),
    }
}

/// LOOK on a creature or an NPC answers exactly `You see <inspection>.`
pub(super) async fn creature(
    client: &mut DevClientSession,
    entity: oteryn_dev_client::EntityRef,
    inspection: &str,
) -> TestResult {
    let served = text(client, look::ItemLookTarget::Creature(entity)).await?;
    let expected = format!("You see {inspection}.");
    if served != expected {
        return Err(format!("look-text: expected {expected:?} got {served:?}").into());
    }
    Ok(())
}

/// Browse Field as a player uses it: the window of the tile opens, and closes again. The entries
/// it listed are the answer; a refusal is an error that names it.
pub(super) async fn browse(
    client: &mut DevClientSession,
    at: WorldTilePosition,
) -> TestResult<Vec<ItemEntry>> {
    let payload =
        browse_field::encode_browse_field_intent(&browse_field::BrowseFieldIntent::Open {
            position: at,
        })
        .map_err(|error| format!("browse-encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        browse_field::CAPABILITY_BROWSE_FIELD_V1,
        browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT,
        &payload,
    )
    .await?;
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("browse-refused: {:?} {error:?}", reply.status))?;
    if reply.status != CommandStatus::Accepted || outcome != tree::ContainerViewOutcome::Opened {
        return Err(format!("browse-refused: {:?} {outcome:?}", reply.status).into());
    }
    let view = character_prep::await_state(client, "browsed tile's window", |client, _| {
        browsed(client, at)
    })
    .await?;
    let closed = client
        .session_mut()
        .container_view(tree::ContainerViewIntent::Close {
            view_id: view.view_id,
        })
        .await?;
    if closed != Some(tree::ContainerViewOutcome::Closed) {
        return Err(format!("browse-close: {closed:?}").into());
    }
    character_prep::await_state(client, "browsed tile's window closed", |client, _| {
        browsed(client, at).is_none().then_some(())
    })
    .await?;
    Ok(view.entries)
}

fn browsed(client: &mut DevClientSession, at: WorldTilePosition) -> Option<tree::ContainerView> {
    client
        .session_mut()
        .container_views()?
        .views
        .iter()
        .find(|view| view.browse.is_some_and(|page| page.position == at))
        .cloned()
}

fn known_name(semantics: &Value) -> Option<&str> {
    semantics["presentation"]["value"]["name"]["value"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
}

/// What the content says about the Items, by key.
#[derive(Default)]
struct Authored {
    /// A definition without a name is absent.
    names: BTreeMap<String, String>,
    movable: std::collections::BTreeSet<String>,
}

fn names() -> TestResult<&'static BTreeMap<String, String>> {
    Ok(&authored()?.names)
}

fn authored() -> TestResult<&'static Authored> {
    static AUTHORED: std::sync::OnceLock<Result<Authored, String>> = std::sync::OnceLock::new();
    let read = || -> TestResult<Authored> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/items/definitions");
        let mut authored = Authored::default();
        let mut immovable = std::collections::BTreeSet::new();
        for file in std::fs::read_dir(root)? {
            let path = file?.path();
            let name = path.file_name().and_then(std::ffi::OsStr::to_str);
            let Some(name) = name.filter(|name| name.ends_with(".json")) else {
                continue;
            };
            let profiles = matches!(
                name,
                "spell-native-profiles.json" | "srx1-item-updates.json"
            );
            if !profiles && !name.starts_with("items-") {
                continue;
            }
            let document: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
            for record in document["records"].as_array().into_iter().flatten() {
                let (key, semantics) = if profiles {
                    (
                        &record["production_binding"]["target"]["key"],
                        &record["semantics"],
                    )
                } else {
                    (
                        &record["definition"]["identity"]["key"],
                        &record["definition"]["semantics"],
                    )
                };
                let Some(key) = key.as_str() else {
                    continue;
                };
                if let Some(name) = known_name(semantics) {
                    authored.names.insert(key.to_owned(), name.to_owned());
                }
                match semantics["physical"]["value"]["movable"]["value"].as_bool() {
                    Some(true) => {
                        authored.movable.insert(key.to_owned());
                    }
                    Some(false) => {
                        immovable.insert(key.to_owned());
                    }
                    None => {}
                }
            }
        }
        // Where two sources disagree there is no expected value.
        authored.movable.retain(|key| !immovable.contains(key));
        if authored.names.is_empty() || authored.movable.is_empty() {
            return Err("no authored item names or movable items".into());
        }
        Ok(authored)
    };
    AUTHORED
        .get_or_init(|| read().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|error| format!("look-names: {error}").into())
}

/// An authored name is part of the description; a stack may show its plural instead. An Item
/// without an authored name still has a description in the reference client.
fn describes(served: &str, name: Option<&str>, count: u32) -> bool {
    let Some(rest) = served.strip_prefix("You see ") else {
        return false;
    };
    let Some(name) = name else {
        return !rest.trim().is_empty();
    };
    rest.to_lowercase().contains(&name.to_lowercase())
        || count > 1 && rest.starts_with(&format!("{count} "))
}

fn item_name(
    items: &crate::content::item_ref::ItemDefinitionIndex,
    reference: NonZeroU32,
) -> TestResult<(String, Option<&'static str>)> {
    let (key, _) = items
        .definition_at(reference)
        .ok_or_else(|| format!("look-oracle: item reference {reference} is not in the content"))?;
    Ok((key.to_owned(), names()?.get(key).map(String::as_str)))
}

/// LOOK on a corpse or another item entity.
pub(super) async fn item(
    client: &mut DevClientSession,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    reference: u32,
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
) -> TestResult<String> {
    let reference = NonZeroU32::new(reference).ok_or("look-oracle: item reference is zero")?;
    let (key, name) = item_name(items, reference)?;
    let served = text(client, look::ItemLookTarget::Item(handle)).await?;
    if !describes(&served, name, 1) {
        return Err(format!("look-text: {key} is {name:?}, got {served:?}").into());
    }
    Ok(served)
}

/// One standing tile and the map definitions it is there to show.
pub(super) struct Viewpoint {
    pub(super) at: TilePos,
    shows: Vec<(TilePos, u8, u32)>,
}

fn around(at: TilePos) -> impl Iterator<Item = TilePos> {
    let (dx, dy) = (i32::from(VIEW.0), i32::from(VIEW.1));
    (-dy..=dy).flat_map(move |y| {
        (-dx..=dx).filter_map(move |x| {
            Some(TilePos {
                x: u16::try_from(i32::from(at.x) + x).ok()?,
                y: u16::try_from(i32::from(at.y) + y).ok()?,
                floor: at.floor,
            })
        })
    })
}

/// The entries of a full tile that the map view sends, with their ordinals: the lowest and the
/// nine topmost.
fn published<T>(entries: Vec<T>) -> impl Iterator<Item = (u8, T)> {
    let kept: Vec<usize> = crate::map::view::cut_indices(entries.len()).0.collect();
    (0_u8..=u8::MAX)
        .zip(entries)
        .filter(move |(ordinal, _)| kept.contains(&usize::from(*ordinal)))
}

/// A set of standing tiles from which every kind of map entry (Item or terrain) is on screen
/// once. A kind that has no standing tile near any kept occurrence is reported, never dropped.
pub(super) fn viewpoints(bytes: &[u8], world: &BundleWorld) -> TestResult<Vec<Viewpoint>> {
    let mut placed = BTreeMap::<u32, Vec<(TilePos, u8)>>::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            let entries = tile.items.iter().filter(|item| item.depth == 0).collect();
            for (ordinal, item) in published(entries) {
                if let Some(palette) = manifest.palette.get(item.palette as usize) {
                    let kept = placed.entry(palette.id).or_default();
                    // Spread the kept occurrences: neighbours share their lack of a standing tile.
                    if kept.len() < OCCURRENCES
                        && kept.last().is_none_or(|(last, _)| {
                            last.floor != at.floor
                                || last.x.abs_diff(at.x).max(last.y.abs_diff(at.y)) > 40
                        })
                    {
                        kept.push((at, ordinal));
                    }
                }
            }
        }
        Ok(())
    })?;
    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for (id, occurrences) in &placed {
        if seen.contains(id) {
            continue;
        }
        let Some(at) = occurrences
            .iter()
            .find_map(|(target, _)| character_prep::nearby_start(world, *target, |_| true))
        else {
            evidence(&format!(
                "interaction_sweep census-gap map-definition={id} cause=harness-gap.no-standing-tile at={:?}",
                occurrences.first()
            ));
            continue;
        };
        let mut shows = Vec::new();
        for tile_at in around(at) {
            let Some(tile) = world.base().tile(tile_at.x, tile_at.y, tile_at.floor) else {
                continue;
            };
            let entries = tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .collect();
            for (ordinal, (shown, _)) in published(entries) {
                if seen.insert(*shown) {
                    shows.push((tile_at, ordinal, *shown));
                }
            }
        }
        found.push(Viewpoint { at, shows });
    }
    evidence(&format!(
        "interaction_sweep looks map_definitions={} viewpoints={}",
        placed.len(),
        found.len()
    ));
    Ok(found)
}

/// The target the client sends for a map entry (`0011-world-interaction/state.rs`).
fn target(
    world: &BundleWorld,
    at: TilePos,
    item: &MapItem,
) -> TestResult<Option<look::ItemLookTarget>> {
    Ok(match item.origin {
        MapOrigin::Handle(handle) => Some(look::ItemLookTarget::Item(handle)),
        MapOrigin::BaseOrdinal {
            ordinal,
            object_revision,
        } => {
            let key =
                crate::map::view::placement_key(at, ordinal).ok_or("look-target: no placement")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            Some(look::ItemLookTarget::WorldObject(WorldObjectTarget {
                placement,
                expected_revision: object_revision,
            }))
        }
        MapOrigin::DisplayOnly => None,
    })
}

fn kind(definition: MapDefinition) -> (bool, u32) {
    match definition {
        MapDefinition::Item(reference) => (true, reference.get()),
        MapDefinition::Terrain(reference) => (false, reference.get()),
    }
}

/// Looks once at every kind of entry on the screen, as a player clicking each of them would.
pub(super) async fn look_around(
    client: &mut DevClientSession,
    world: &BundleWorld,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    viewpoint: &Viewpoint,
) -> TestResult<String> {
    let here = tile(client.world_spatial().actor_position)?;
    if here != viewpoint.at {
        return Err(format!(
            "look-viewpoint: standing at {here:?}, not {:?}",
            viewpoint.at
        )
        .into());
    }
    let mut entries = Vec::new();
    let mut published = std::collections::BTreeSet::new();
    let snapshot = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("look-map: no map on the wire")?;
    for shown in &snapshot.tiles {
        let at = tile(shown.position)?;
        if at.floor != here.floor
            || at.x.abs_diff(here.x) > VIEW.0
            || at.y.abs_diff(here.y) > VIEW.1
        {
            continue;
        }
        for item in &shown.items {
            if item.origin == MapOrigin::DisplayOnly {
                continue;
            }
            if published.insert(kind(item.definition)) {
                entries.push((at, *item));
            }
        }
    }
    let facts = world.facts().pinned();
    let mut failures = 0_usize;
    let mut first = String::new();
    let mut fail = |detail: String| {
        evidence(&format!(
            "interaction_sweep look-defect {}",
            detail.split_whitespace().collect::<Vec<_>>().join("-")
        ));
        failures += 1;
        if first.is_empty() {
            first = detail;
        }
    };
    let planned = viewpoint.shows.len();
    for (at, ordinal, id) in &viewpoint.shows {
        let Some(entry) = facts.base_entry(*at, *ordinal, *id) else {
            continue;
        };
        if !published.contains(&kind(entry.definition)) {
            fail(format!(
                "cause=not-on-the-wire definition={:?} at={at:?}",
                entry.definition
            ));
        }
    }
    let looked = entries.len();
    for (at, item) in entries {
        let Some(target) = target(world, at, &item)? else {
            continue;
        };
        let (key, name) = match item.definition {
            MapDefinition::Item(reference) => item_name(items, reference)?,
            MapDefinition::Terrain(_) => {
                let key = format!("oteryn:item.tibia.i{}", item.appearance_id);
                let name = names()?.get(&key).map(String::as_str);
                (key, name)
            }
        };
        let what = format!(
            "item={key} terrain={} name={name:?} at={at:?}",
            matches!(item.definition, MapDefinition::Terrain(_))
        );
        match text(client, target).await {
            Ok(served) if describes(&served, name, item.count) => {}
            Ok(served) => fail(format!("cause=look-text {what} got={served:?}")),
            // Only a refusal is a finding about this entry; a broken exchange ends the row.
            Err(error) if error.to_string().starts_with("look-refused") => {
                fail(format!("cause=look-refused {what} error={error}"));
            }
            Err(error) => return Err(error),
        }
        client.service_liveness(PACE).await?;
        client.take_events();
        verdict::Harness::global().progress("interaction-sweep-look");
    }
    if failures > 0 {
        return Err(
            format!("look-defects: {failures} of {looked} kinds on screen; first {first}").into(),
        );
    }
    Ok(format!("looked:{looked};planned:{planned}"))
}

/// Browse Field on every tile in reach of the viewpoint that was planned for a kind: it opens, and
/// lists each movable Item of the tile from the lowest to the highest (Crystal
/// `container.cpp:55-90`: a placement with a unique id is left out).
pub(super) async fn browse_around(
    client: &mut DevClientSession,
    world: &BundleWorld,
    items: &crate::content::item_ref::ItemDefinitionIndex,
    viewpoint: &Viewpoint,
) -> TestResult<String> {
    let movable = &authored()?.movable;
    let here = viewpoint.at;
    let tiles: std::collections::BTreeSet<_> = viewpoint
        .shows
        .iter()
        .map(|(at, ..)| *at)
        .chain([here])
        .filter(|at| at.x.abs_diff(here.x) <= 1 && at.y.abs_diff(here.y) <= 1)
        // A house shows its own furniture through its owner.
        .filter(|at| !world.facts().house_tile(*at))
        .collect();
    let (mut listed_items, mut defects) = (0_usize, Vec::new());
    for at in &tiles {
        let mut expected = Vec::new();
        for item in client
            .session_mut()
            .world_map_snapshot()
            .into_iter()
            .flat_map(|map| map.tiles)
            .filter(|shown| tile(shown.position).is_ok_and(|shown| shown == *at))
            .flat_map(|shown| shown.items)
        {
            let MapDefinition::Item(reference) = item.definition else {
                continue;
            };
            let listed = match item.origin {
                MapOrigin::Handle(_) => true,
                MapOrigin::BaseOrdinal { ordinal, .. } => world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.unique(ordinal).is_none()),
                MapOrigin::DisplayOnly => false,
            };
            if listed && movable.contains(&item_name(items, reference)?.0) {
                expected.push((reference, item.count));
            }
        }
        let position = WorldTilePosition {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        };
        match browse(client, position).await {
            Ok(entries) => {
                let listed: Vec<_> = entries
                    .iter()
                    .map(|entry| (entry.item_definition_ref, entry.count.get()))
                    .collect();
                if lists_in_order(&listed, &expected) {
                    listed_items += expected.len();
                } else {
                    defects.push(format!(
                        "cause=browse-list at={at:?} expected={expected:?} listed={listed:?}"
                    ));
                }
            }
            Err(error) if error.to_string().starts_with("browse-refused") => {
                defects.push(format!("cause=browse-refused at={at:?} error={error}"));
            }
            Err(error) => return Err(error),
        }
        client.service_liveness(PACE).await?;
        verdict::Harness::global().progress("interaction-sweep-browse");
    }
    for defect in &defects {
        evidence(&format!(
            "interaction_sweep browse-defect {}",
            defect.split_whitespace().collect::<Vec<_>>().join("-")
        ));
    }
    if let Some(first) = defects.first() {
        return Err(format!(
            "browse-defects: {} of {} tiles; first {first}",
            defects.len(),
            tiles.len()
        )
        .into());
    }
    Ok(format!("browsed:{};movable:{listed_items}", tiles.len()))
}

/// Every expected stack is listed, in the expected order; other entries may stand between them.
fn lists_in_order(listed: &[(NonZeroU32, u32)], expected: &[(NonZeroU32, u32)]) -> bool {
    let mut listed = listed.iter();
    expected
        .iter()
        .all(|wanted| listed.any(|entry| entry == wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_names_the_entry() {
        assert!(describes("You see grass.", Some("grass"), 1));
        assert!(describes("You see 3 leaves.", Some("leaf"), 3));
        assert!(describes("You see an item of type 7.", None, 1));
        assert!(!describes("You see a wall.", Some("grass"), 1));
        assert!(!describes("You see 3 leaves.", Some("leaf"), 2));
        assert!(!describes("Look refused", None, 1));
    }

    #[test]
    fn a_browsed_tile_lists_its_movable_items_from_the_lowest() {
        let stack = |id| (NonZeroU32::MIN.saturating_add(id), 1);
        let listed = [stack(1), stack(2), stack(3)];
        assert!(lists_in_order(&listed, &[]));
        assert!(lists_in_order(&listed, &[stack(1), stack(3)]));
        assert!(!lists_in_order(&listed, &[stack(3), stack(1)]));
        assert!(!lists_in_order(&listed, &[stack(1), stack(1)]));
        assert!(!lists_in_order(&[], &[stack(1)]));
    }

    #[test]
    fn a_full_tile_shows_the_lowest_and_the_nine_topmost() {
        let shown: Vec<u8> = published((0..12).collect::<Vec<u32>>())
            .map(|(ordinal, _)| ordinal)
            .collect();
        assert_eq!(shown, [0, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    }

    #[test]
    fn movable_items_are_read_from_the_content() -> TestResult {
        let movable = &authored()?.movable;
        assert!(movable.contains("oteryn:item.tibia.i3031"));
        assert!(!movable.contains("oteryn:item.tibia.i12047"));
        Ok(())
    }

    #[test]
    fn authored_names_are_read_from_the_content() -> TestResult {
        let names = names()?;
        assert_eq!(
            names.get("oteryn:item.tibia.i3031").map(String::as_str),
            Some("gold coin")
        );
        Ok(())
    }
}
