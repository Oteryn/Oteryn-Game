//! Replay coverage for SCENARIO_MATRIX I18a-c and I19.
//!
//! The production consumers under test are `container_tree::apply` in
//! `crates/session/src/container_tree.rs`, which stores the browse and container views, and the
//! Character Inventory arm of `Session::apply_state_delta` in
//! `crates/session/src/domain_dispatch.rs`. The server row writes every state it observed on a
//! running node; without a capture the tests use fixtures of the same shape. The expected
//! meaning of each state is stated here, not in the capture.
use super::*;
use container_tree::{ContainerView, ContainerViews};
use item_view::WorldTilePosition;
use std::num::NonZeroU32;

const AMULET: u32 = 3572;
const RING: u32 = 3004;
const BASKET: u32 = 2855;
const RUBY: u32 = 676;

struct State {
    actor: WorldTilePosition,
    views: ContainerViews,
    inventory: CharacterInventory,
}

struct Capture {
    field: WorldTilePosition,
    states: Vec<State>,
}

const FIELD: WorldTilePosition = WorldTilePosition {
    x: 100,
    y: 200,
    floor: 7,
};

fn inventory(carried: &[(u32, u32)]) -> CharacterInventory {
    CharacterInventory {
        main_backpack: Some(entry(70, 2854, 1)),
        entries: carried
            .iter()
            .map(|&(item, count)| entry(u64::from(item), item, count))
            .collect(),
        ..CharacterInventory::default()
    }
}

/// The browse view of [`FIELD`] listing `items`.
fn browsing(items: &[u32]) -> Result<ContainerViews, BoxError> {
    Ok(ContainerViews {
        views: vec![ContainerView {
            view_id: 3,
            container_handle: handle(50),
            parent_handle: None,
            capacity: 30,
            entries: items
                .iter()
                .map(|&item| entry(100_000 + u64::from(item), item, 1))
                .collect(),
            browse: Some(browse_field::BrowseFieldPage {
                position: FIELD,
                index: 0,
                total: u16::try_from(items.len())?,
            }),
        }],
    })
}

fn at_field(views: ContainerViews, carried: &[(u32, u32)]) -> State {
    State {
        actor: FIELD,
        views,
        inventory: inventory(carried),
    }
}

fn bytes(text: &str) -> Result<Vec<u8>, BoxError> {
    if text == "-" {
        return Ok(Vec::new());
    }
    if !text.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(text.get(at..at + 2).ok_or("hex")?, 16)?))
        .collect()
}

fn tile(x: &str, y: &str, floor: &str) -> Result<WorldTilePosition, BoxError> {
    Ok(WorldTilePosition {
        x: x.parse()?,
        y: y.parse()?,
        floor: floor.parse()?,
    })
}

/// Read a capture, with the definition references mapped back to the item ids it names.
fn parse(text: &str) -> Result<Capture, BoxError> {
    let mut items = std::collections::BTreeMap::<NonZeroU32, NonZeroU32>::new();
    let mut field = None;
    let mut states = Vec::new();
    for line in text.lines() {
        let words = line.split(' ').collect::<Vec<_>>();
        match words.as_slice() {
            ["item", id, reference] => {
                items.insert(reference.parse()?, id.parse()?);
            }
            ["field", x, y, floor] => field = Some(tile(x, y, floor)?),
            ["state", x, y, floor, views, inventory] => {
                let mut views = container_tree::decode_container_views_for(&bytes(views)?, true)
                    .map_err(|error| format!("I18 views: {error:?}"))?;
                let mut inventory =
                    item_view::decode_character_inventory_with_equip_drop(&bytes(inventory)?, true)
                        .map_err(|error| format!("I18 inventory: {error:?}"))?;
                let listed = views.views.iter_mut().flat_map(|view| &mut view.entries);
                for item in listed.chain(&mut inventory.entries) {
                    // An item the row does not name keeps a reference no check below uses.
                    item.item_definition_ref = items
                        .get(&item.item_definition_ref)
                        .copied()
                        .unwrap_or(NonZeroU32::MAX);
                }
                states.push(State {
                    actor: tile(x, y, floor)?,
                    views,
                    inventory,
                });
            }
            _ => return Err(format!("invalid I18 capture line: {line}").into()),
        }
    }
    Ok(Capture {
        field: field.ok_or("I18 capture without a field")?,
        states,
    })
}

fn load(name: &str, states: Vec<State>) -> Result<Capture, BoxError> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => parse(&std::fs::read_to_string(
            std::path::Path::new(&path).join(name),
        )?),
        None => Ok(Capture {
            field: FIELD,
            states,
        }),
    }
}

/// What the client session shows after admission and after each later state's deltas.
type Shown = Vec<(ContainerViews, CharacterInventory)>;

/// Drive the states through a real session: the first as admission snapshots, each later one
/// as the deltas of the domains it changed.
fn replay(capture: &Capture) -> Result<Shown, BoxError> {
    let states = capture
        .states
        .iter()
        .map(|state| (state.views.clone(), state.inventory.clone()))
        .collect::<Vec<_>>();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || replay_on_large_stack(states).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I18 replay thread panicked")?
        .map_err(Into::into)
}

fn encoded(state: &(ContainerViews, CharacterInventory)) -> Result<(Vec<u8>, Vec<u8>), BoxError> {
    Ok((
        container_tree::encode_container_views_for(&state.0, true)
            .map_err(|error| format!("I18 views encode: {error:?}"))?,
        item_view::encode_character_inventory_with_equip_drop(&state.1, true)
            .map_err(|error| format!("I18 inventory encode: {error:?}"))?,
    ))
}

fn replay_on_large_stack(states: Shown) -> Result<Shown, BoxError> {
    use oteryn_protocol_oteryn::world_map;
    block_on(async move {
        const SELECTED: &[u32] = &[4, 6, 12, 14, 18, 230];
        let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
            header: world_map::MapViewHeader {
                content_generation: CONTENT_GENERATION,
                bundle_digest: [0x22; 32],
                reset_epoch: 0,
                origin: at(0, 0),
                first_visible_floor: 0,
            },
            tiles: vec![],
        })
        .map_err(|error| format!("I18 map: {error:?}"))?;
        let mut previous = encoded(states.first().ok_or("I18 capture without states")?)?;
        let (views, inventory) = previous.clone();
        let (client, mut server) = tokio::io::duplex(1024 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                SELECTED,
                SELECTED,
                &[],
                item_snapshot(vec![])?,
                &[(9, 1, 1, inventory), (14, 1, 1, views), (17, 0, 1, map)],
            )
            .await?;
            let mut rest = Vec::new();
            server.read_to_end(&mut rest).await?;
            Ok::<(), BoxError>(())
        });
        let mut admission = item_admission()?;
        admission.supported_capabilities = SELECTED;
        let mut session = Session::admit(client, admission).await?;
        let shown = |session: &Session<_>| {
            Ok::<_, BoxError>((
                session.container_views().cloned().ok_or("no views")?,
                session.inventory().cloned().ok_or("no inventory")?,
            ))
        };
        let mut seen = vec![shown(&session)?];
        let (mut sequence, mut views_revision, mut inventory_revision) = (41, 1, 1);
        for state in states.iter().skip(1) {
            let next = encoded(state)?;
            for (domain, revision, before, after) in [
                (14, &mut views_revision, &previous.0, &next.0),
                (9, &mut inventory_revision, &previous.1, &next.1),
            ] {
                if before == after {
                    continue;
                }
                let frame =
                    encode_state_delta(1, sequence, domain, *revision, *revision + 1, 1, after)?;
                session.apply_state_delta(sequence, decode_wire_envelope(&frame)?.payload())?;
                *revision += 1;
                sequence += 1;
            }
            previous = next;
            seen.push(shown(&session)?);
        }
        assert_eq!(seen, states);

        // A malformed update changes nothing.
        let retained = shown(&session)?;
        let invalid = encode_state_delta(
            1,
            sequence,
            14,
            views_revision,
            views_revision + 1,
            1,
            &[0xff],
        )?;
        assert!(
            session
                .apply_state_delta(sequence, decode_wire_envelope(&invalid)?.payload())
                .is_err()
        );
        assert_eq!(shown(&session)?, retained);
        drop(session);
        peer.await??;
        Ok::<_, BoxError>(seen)
    })?
}

fn carried(inventory: &CharacterInventory, item: u32) -> u32 {
    inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref.get() == item)
        .map(|entry| entry.count.get())
        .sum()
}

/// How often the browse view of `field` lists `item`; `None` while no such view is open.
fn listed(views: &ContainerViews, field: WorldTilePosition, item: u32) -> Option<usize> {
    views
        .views
        .iter()
        .find(|view| view.browse.is_some_and(|page| page.position == field))
        .map(|view| {
            view.entries
                .iter()
                .filter(|entry| entry.item_definition_ref.get() == item)
                .count()
        })
}

/// `(listed, carried)` of `item` in every state.
fn custody(shown: &Shown, field: WorldTilePosition, item: u32) -> Vec<(Option<usize>, u32)> {
    shown
        .iter()
        .map(|(views, inventory)| (listed(views, field, item), carried(inventory, item)))
        .collect()
}

fn distance(from: WorldTilePosition, to: WorldTilePosition) -> u32 {
    assert_eq!(from.floor, to.floor);
    from.x.abs_diff(to.x).max(from.y.abs_diff(to.y))
}

#[test]
fn e2e_i18a_replays_browse_after_walk_and_pickup() -> Result<(), BoxError> {
    let mut away = at_field(ContainerViews::default(), &[]);
    away.actor.x += 4;
    let capture = load(
        "i18a-states.txt",
        vec![
            away,
            at_field(browsing(&[AMULET])?, &[]),
            at_field(browsing(&[])?, &[(AMULET, 1)]),
        ],
    )?;
    let distances = capture
        .states
        .iter()
        .map(|state| distance(state.actor, capture.field))
        .collect::<Vec<_>>();
    let &[start, opened, taken] = distances.as_slice() else {
        return Err("I18a needs three states".into());
    };
    assert!(start >= 4 && opened <= 1 && taken == opened);
    let shown = replay(&capture)?;
    let held = carried(&shown.first().ok_or("no start")?.1, AMULET);
    assert_eq!(
        custody(&shown, capture.field, AMULET),
        [(None, held), (Some(1), held), (Some(0), held + 1)]
    );
    Ok(())
}

#[test]
fn e2e_i18b_replays_browse_transfer_both_ways() -> Result<(), BoxError> {
    let capture = load(
        "i18b-states.txt",
        vec![
            at_field(ContainerViews::default(), &[(RING, 1)]),
            at_field(browsing(&[])?, &[(RING, 1)]),
            at_field(browsing(&[RING])?, &[]),
            at_field(browsing(&[])?, &[(RING, 1)]),
            at_field(ContainerViews::default(), &[(RING, 1)]),
        ],
    )?;
    let shown = replay(&capture)?;
    let held = carried(&shown.first().ok_or("no start")?.1, RING);
    assert!(held >= 1);
    assert_eq!(
        custody(&shown, capture.field, RING),
        [
            (None, held),
            (Some(0), held),
            (Some(1), held - 1),
            (Some(0), held),
            (None, held)
        ]
    );
    Ok(())
}

#[test]
fn e2e_i18c_replays_up_from_ground_container() -> Result<(), BoxError> {
    let inside = ContainerViews {
        views: vec![ContainerView {
            view_id: 3,
            container_handle: handle(100_000 + u64::from(BASKET)),
            parent_handle: Some(handle(50)),
            capacity: 8,
            entries: vec![],
            browse: None,
        }],
    };
    let capture = load(
        "i18c-states.txt",
        vec![
            at_field(ContainerViews::default(), &[]),
            at_field(browsing(&[BASKET])?, &[]),
            at_field(inside, &[]),
            at_field(browsing(&[BASKET])?, &[]),
            at_field(browsing(&[])?, &[(BASKET, 1)]),
        ],
    )?;
    let shown = replay(&capture)?;
    let held = carried(&shown.first().ok_or("no start")?.1, BASKET);
    assert_eq!(
        custody(&shown, capture.field, BASKET),
        [
            (None, held),
            (Some(1), held),
            (None, held),
            (Some(1), held),
            (Some(0), held + 1)
        ]
    );
    // The basket opened from the field names the field as its parent, which is what Up needs.
    let [_, (field, _), (inside, _), ..] = shown.as_slice() else {
        return Err("I18c needs the field and the basket".into());
    };
    let field = field
        .views
        .iter()
        .find(|view| view.browse.is_some())
        .ok_or("no field")?;
    let basket = field
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref.get() == BASKET)
        .ok_or("no basket")?;
    let inside = inside
        .views
        .iter()
        .find(|view| view.container_handle == basket.handle)
        .ok_or("no basket view")?;
    assert_eq!(inside.parent_handle, Some(field.container_handle));
    assert_eq!(inside.browse, None);
    Ok(())
}

#[test]
fn e2e_i19_replays_enchanted_ruby_recipes() -> Result<(), BoxError> {
    let none = ContainerViews::default;
    let capture = load(
        "i19-states.txt",
        vec![
            at_field(none(), &[(RUBY, 2), (8077, 1), (9020, 1)]),
            at_field(none(), &[(RUBY, 1), (8078, 1), (9020, 1)]),
            at_field(none(), &[(8078, 1), (9019, 1)]),
        ],
    )?;
    let shown = replay(&capture)?;
    let counts = shown
        .iter()
        .map(|(_, inventory)| {
            [RUBY, 8077, 8078, 9020, 9019].map(|item| i64::from(carried(inventory, item)))
        })
        .collect::<Vec<_>>();
    let &[start, shield, boots] = counts.as_slice() else {
        return Err("I19 needs three states".into());
    };
    let change = |from: [i64; 5], to: [i64; 5]| {
        from.iter()
            .zip(to)
            .map(|(before, after)| after - before)
            .collect::<Vec<_>>()
    };
    assert_eq!(change(start, shield), [-1, -1, 1, 0, 0]);
    assert_eq!(change(shield, boots), [-1, 0, 0, -1, 1]);
    Ok(())
}
