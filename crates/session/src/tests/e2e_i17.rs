//! Replay coverage for SCENARIO_MATRIX I17a-d.
//!
//! The production consumers under test are `Session::equip_item_definition` in
//! `crates/session/src/hotkey_equip_transport.rs`, which encodes command 348 and decodes its
//! reply, and the Character Inventory arm of `Session::apply_state_delta` in
//! `crates/session/src/domain_dispatch.rs`. The server row writes the presses it made on a
//! running node with the inventory after each one; without a capture the tests use fixtures of
//! the same shape. The expected worn state of every step is stated here, not in the capture.
use super::*;
use item_view::EquipmentSlot;
use std::num::NonZeroU32;

const HELMET: u32 = 3355;
const BAG: u32 = 2853;
const SHIELD: u32 = 3412;
const BOW: u32 = 3350;
const QUIVER: u32 = 35562;
const ARROW: u32 = 3447;
const AMULET: u32 = 3572;
const RING: u32 = 3004;

/// One step of a capture; `press` is absent for the manual move into the bag.
struct Step {
    press: Option<(u32, ItemMoveOutcome)>,
    after: CharacterInventory,
}

struct Capture {
    start: CharacterInventory,
    steps: Vec<Step>,
}

/// An inventory with the given worn and directly carried `(item, count)` pairs.
fn view(worn: &[(EquipmentSlot, u32)], carried: &[(u32, u32)]) -> CharacterInventory {
    let mut equipment = worn
        .iter()
        .map(|&(slot, item)| item_view::EquippedItem {
            slot,
            item: entry(u64::from(item), item, 1),
        })
        .collect::<Vec<_>>();
    // The wire form lists worn slots in ascending order.
    equipment.sort_by_key(|worn| worn.slot);
    CharacterInventory {
        main_backpack: Some(entry(70, 2854, 1)),
        equipment,
        entries: carried
            .iter()
            .map(|&(item, count)| entry(u64::from(item), item, count))
            .collect(),
        ..CharacterInventory::default()
    }
}

fn pressed(item: u32, outcome: ItemMoveOutcome, after: CharacterInventory) -> Step {
    Step {
        press: Some((item, outcome)),
        after,
    }
}

fn unhex(text: &str) -> Result<Vec<u8>, BoxError> {
    if !text.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|at| Ok(u8::from_str_radix(text.get(at..at + 2).ok_or("hex")?, 16)?))
        .collect()
}

/// Read a capture, with the definition references mapped back to the item ids it names.
fn parse(text: &str) -> Result<Capture, BoxError> {
    let mut items = std::collections::BTreeMap::new();
    let mut start = None;
    let mut steps = Vec::new();
    let inventory = |items: &std::collections::BTreeMap<NonZeroU32, NonZeroU32>,
                     hex: &str|
     -> Result<CharacterInventory, BoxError> {
        let mut view = item_view::decode_character_inventory_with_equip_drop(&unhex(hex)?, true)
            .map_err(|error| format!("I17 inventory: {error:?}"))?;
        // An item the row does not name keeps a reference no table below uses.
        let named =
            |reference: NonZeroU32| items.get(&reference).copied().unwrap_or(NonZeroU32::MAX);
        for item in &mut view.entries {
            item.item_definition_ref = named(item.item_definition_ref);
        }
        for worn in &mut view.equipment {
            worn.item.item_definition_ref = named(worn.item.item_definition_ref);
        }
        Ok(view)
    };
    for line in text.lines() {
        let words = line.split(' ').collect::<Vec<_>>();
        match words.as_slice() {
            ["item", id, reference] => {
                items.insert(reference.parse()?, id.parse()?);
            }
            ["start", hex] => start = Some(inventory(&items, hex)?),
            ["press", reference, outcome, hex] => {
                let item = items
                    .get(&reference.parse::<NonZeroU32>()?)
                    .ok_or("press of an unnamed item")?;
                let outcome = match *outcome {
                    "1" => ItemMoveOutcome::Moved,
                    "9" => ItemMoveOutcome::Rejected,
                    "10" => ItemMoveOutcome::SlotMismatch,
                    other => return Err(format!("unexpected I17 outcome {other}").into()),
                };
                steps.push(pressed(item.get(), outcome, inventory(&items, hex)?));
            }
            ["move", hex] => steps.push(Step {
                press: None,
                after: inventory(&items, hex)?,
            }),
            _ => return Err(format!("invalid I17 capture line: {line}").into()),
        }
    }
    Ok(Capture {
        start: start.ok_or("I17 capture without a start")?,
        steps,
    })
}

fn load(name: &str, fixture: Capture) -> Result<Capture, BoxError> {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(path) => parse(&std::fs::read_to_string(
            std::path::Path::new(&path).join(name),
        )?),
        None => Ok(fixture),
    }
}

fn worn(inventory: &CharacterInventory, item: u32) -> Option<EquipmentSlot> {
    inventory
        .equipment
        .iter()
        .find(|worn| worn.item.item_definition_ref.get() == item)
        .map(|worn| worn.slot)
}

fn carried(inventory: &CharacterInventory, item: u32) -> u32 {
    inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref.get() == item)
        .map(|entry| entry.count.get())
        .sum()
}

fn encoded(inventory: &CharacterInventory) -> Result<Vec<u8>, BoxError> {
    item_view::encode_character_inventory_with_equip_drop(inventory, true)
        .map_err(|error| format!("I17 encode: {error:?}").into())
}

/// Play the capture through a real session: the peer checks each command and answers with the
/// recorded outcome. Returns what the session shows after admission and after every step.
fn replay(capture: Capture) -> Result<Vec<CharacterInventory>, BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || replay_on_large_stack(capture).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I17 replay thread panicked")?
        .map_err(Into::into)
}

fn replay_on_large_stack(capture: Capture) -> Result<Vec<CharacterInventory>, BoxError> {
    block_on(async move {
        const SELECTED: &[u32] = &[4, 6, 12, 14, 179, 180, 485];
        let start = encoded(&capture.start)?;
        let mut script = Vec::new();
        let mut previous = capture.start.clone();
        for step in &capture.steps {
            let delta = (step.after != previous)
                .then(|| encoded(&step.after))
                .transpose()?;
            previous = step.after.clone();
            script.push((step.press, delta));
        }
        let (client, mut server) = tokio::io::duplex(1024 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                CLIENT_SUPPORTED_CAPABILITIES,
                SELECTED,
                &[],
                item_snapshot(vec![])?,
                &[(9, 1, 1, start), (14, 1, 1, vec![])],
            )
            .await?;
            let (mut sequence, mut revision) = (41, 1);
            for (press, delta) in script {
                let command_id = match press {
                    Some((item, _)) => {
                        let frame = read_frame(&mut server).await?;
                        let envelope = decode_wire_envelope(&frame)?;
                        let command = envelope.client_command(1)?;
                        // The definition, then tier zero for the capability 485 session.
                        let mut expected = item.to_be_bytes().to_vec();
                        expected.push(0);
                        if command.command_type != 348 || command.payload != expected {
                            return Err(format!("unexpected I17 command for item {item}").into());
                        }
                        Some(command.command_id)
                    }
                    None => None,
                };
                if let Some(delta) = delta {
                    let frame =
                        encode_state_delta(1, sequence, 9, revision, revision + 1, 1, &delta)?;
                    write_frame(&mut server, &frame).await?;
                    sequence += 1;
                    revision += 1;
                }
                if let (Some(command_id), Some((_, outcome))) = (command_id, press) {
                    let frame = encode_command_result(
                        1,
                        sequence,
                        command_id,
                        CommandStatus::Accepted,
                        &[8, outcome as u8],
                    )?;
                    write_frame(&mut server, &frame).await?;
                    sequence += 1;
                }
            }
            let mut rest = Vec::new();
            server.read_to_end(&mut rest).await?;
            Ok::<(), BoxError>(())
        });
        let mut admission = item_admission()?;
        admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
        let mut session = Session::admit(client, admission).await?;
        let mut shown = vec![session.inventory().cloned().ok_or("no inventory")?];
        for step in &capture.steps {
            match step.press {
                Some((item, outcome)) => {
                    let definition = NonZeroU32::new(item).ok_or("item zero")?;
                    let reply = session.equip_item_definition(definition).await?;
                    assert_eq!(reply.outcome, outcome, "item {item}");
                }
                None => {
                    session
                        .wait_for_events(std::time::Duration::from_secs(5))
                        .await?;
                }
            }
            session.take_events();
            shown.push(session.inventory().cloned().ok_or("no inventory")?);
        }
        assert_eq!(shown.first(), Some(&capture.start));
        for (step, seen) in capture.steps.iter().zip(shown.iter().skip(1)) {
            assert_eq!(seen, &step.after);
        }
        drop(session);
        peer.await??;
        Ok::<_, BoxError>(shown)
    })?
}

/// The press of every step, in order.
fn presses(capture: &Capture) -> Vec<Option<(u32, ItemMoveOutcome)>> {
    capture.steps.iter().map(|step| step.press).collect()
}

#[test]
fn e2e_i17a_replays_backpack_and_nested_bag_presses() -> Result<(), BoxError> {
    use EquipmentSlot::Head;
    let moved = ItemMoveOutcome::Moved;
    let capture = load(
        "i17a-presses.txt",
        Capture {
            start: view(&[], &[(BAG, 1), (HELMET, 1)]),
            steps: vec![
                pressed(HELMET, moved, view(&[(Head, HELMET)], &[(BAG, 1)])),
                pressed(HELMET, moved, view(&[], &[(HELMET, 1), (BAG, 1)])),
                Step {
                    press: None,
                    after: view(&[], &[(BAG, 1)]),
                },
                pressed(HELMET, moved, view(&[(Head, HELMET)], &[(BAG, 1)])),
            ],
        },
    )?;
    let press = Some((HELMET, moved));
    assert_eq!(presses(&capture), [press, press, None, press]);
    let shown = replay(capture)?;
    let states = shown
        .iter()
        .map(|view| (worn(view, HELMET), carried(view, HELMET)))
        .collect::<Vec<_>>();
    // In the fourth state the only helmet is inside the bag, so nothing shows it.
    assert_eq!(
        states,
        [
            (None, 1),
            (Some(Head), 0),
            (None, 1),
            (None, 0),
            (Some(Head), 0)
        ]
    );
    assert!(shown.iter().all(|view| carried(view, BAG) >= 1));
    Ok(())
}

#[test]
fn e2e_i17b_replays_worn_toggle() -> Result<(), BoxError> {
    use EquipmentSlot::Head;
    let moved = ItemMoveOutcome::Moved;
    let capture = load(
        "i17b-presses.txt",
        Capture {
            start: view(&[], &[(HELMET, 1)]),
            steps: vec![
                pressed(HELMET, moved, view(&[(Head, HELMET)], &[])),
                pressed(HELMET, moved, view(&[], &[(HELMET, 1)])),
                pressed(HELMET, moved, view(&[(Head, HELMET)], &[])),
            ],
        },
    )?;
    assert_eq!(presses(&capture), [Some((HELMET, moved)); 3]);
    let shown = replay(capture)?;
    let held = carried(shown.first().ok_or("no start")?, HELMET);
    assert!(held >= 1);
    let states = shown
        .iter()
        .map(|view| (worn(view, HELMET), carried(view, HELMET)))
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        [
            (None, held),
            (Some(Head), held - 1),
            (None, held),
            (Some(Head), held - 1)
        ]
    );
    Ok(())
}

#[test]
fn e2e_i17c_replays_hand_displacement_and_quiver_arrows() -> Result<(), BoxError> {
    let moved = ItemMoveOutcome::Moved;
    let weapon = item_view::wire_slot(5).ok_or("weapon slot")?;
    let off_hand = item_view::wire_slot(6).ok_or("shield slot")?;
    let (bow, shield, quiver) = ((weapon, BOW), (off_hand, SHIELD), (off_hand, QUIVER));
    let capture = load(
        "i17c-presses.txt",
        Capture {
            start: view(&[], &[(BOW, 1), (SHIELD, 1), (ARROW, 10), (QUIVER, 1)]),
            steps: vec![
                pressed(
                    SHIELD,
                    moved,
                    view(&[shield], &[(BOW, 1), (ARROW, 10), (QUIVER, 1)]),
                ),
                pressed(
                    BOW,
                    moved,
                    view(&[bow], &[(SHIELD, 1), (ARROW, 10), (QUIVER, 1)]),
                ),
                pressed(
                    ARROW,
                    ItemMoveOutcome::SlotMismatch,
                    view(&[bow], &[(SHIELD, 1), (ARROW, 10), (QUIVER, 1)]),
                ),
                pressed(
                    SHIELD,
                    moved,
                    view(&[shield], &[(BOW, 1), (ARROW, 10), (QUIVER, 1)]),
                ),
                pressed(
                    SHIELD,
                    moved,
                    view(&[], &[(SHIELD, 1), (BOW, 1), (ARROW, 10), (QUIVER, 1)]),
                ),
                pressed(
                    BOW,
                    moved,
                    view(&[bow], &[(SHIELD, 1), (ARROW, 10), (QUIVER, 1)]),
                ),
                pressed(
                    QUIVER,
                    moved,
                    view(&[bow, quiver], &[(SHIELD, 1), (ARROW, 10)]),
                ),
                pressed(ARROW, moved, view(&[bow, quiver], &[(SHIELD, 1)])),
            ],
        },
    )?;
    assert_eq!(
        presses(&capture),
        [
            Some((SHIELD, moved)),
            Some((BOW, moved)),
            Some((ARROW, ItemMoveOutcome::SlotMismatch)),
            Some((SHIELD, moved)),
            Some((SHIELD, moved)),
            Some((BOW, moved)),
            Some((QUIVER, moved)),
            Some((ARROW, moved)),
        ]
    );
    let shown = replay(capture)?;
    let start = shown.first().ok_or("no start")?;
    let (bows, shields) = (carried(start, BOW), carried(start, SHIELD));
    let (quivers, arrows) = (carried(start, QUIVER), carried(start, ARROW));
    assert!(bows >= 1 && shields >= 1 && quivers >= 1 && arrows >= 1);
    // Bow worn, shield worn, quiver worn, arrows directly carried.
    let expected = [
        (false, false, false, arrows),
        (false, true, false, arrows),
        (true, false, false, arrows),
        (true, false, false, arrows),
        (false, true, false, arrows),
        (false, false, false, arrows),
        (true, false, false, arrows),
        (true, false, true, arrows),
        (true, false, true, 0),
    ];
    assert_eq!(shown.len(), expected.len());
    for (index, (view, (bow_on, shield_on, quiver_on, direct))) in
        shown.iter().zip(expected).enumerate()
    {
        assert_eq!(worn(view, BOW), bow_on.then_some(weapon), "bow {index}");
        assert_eq!(
            worn(view, SHIELD),
            shield_on.then_some(off_hand),
            "shield {index}"
        );
        assert_eq!(
            worn(view, QUIVER),
            quiver_on.then_some(off_hand),
            "quiver {index}"
        );
        // A displaced piece returns to the backpack; nothing is lost or copied.
        assert_eq!(carried(view, BOW) + u32::from(bow_on), bows, "{index}");
        assert_eq!(
            carried(view, SHIELD) + u32::from(shield_on),
            shields,
            "{index}"
        );
        assert_eq!(
            carried(view, QUIVER) + u32::from(quiver_on),
            quivers,
            "{index}"
        );
        assert_eq!(carried(view, ARROW), direct, "arrows {index}");
    }
    Ok(())
}

#[test]
fn e2e_i17d_replays_jewelry_delay_refusals() -> Result<(), BoxError> {
    use EquipmentSlot::{Necklace, Ring};
    let moved = ItemMoveOutcome::Moved;
    let refused = ItemMoveOutcome::Rejected;
    let capture = load(
        "i17d-presses.txt",
        Capture {
            start: view(&[], &[(RING, 1), (AMULET, 1)]),
            steps: vec![
                pressed(AMULET, moved, view(&[(Necklace, AMULET)], &[(RING, 1)])),
                pressed(AMULET, refused, view(&[(Necklace, AMULET)], &[(RING, 1)])),
                pressed(AMULET, moved, view(&[], &[(AMULET, 1), (RING, 1)])),
                pressed(RING, moved, view(&[(Ring, RING)], &[(AMULET, 1)])),
                pressed(RING, refused, view(&[(Ring, RING)], &[(AMULET, 1)])),
                pressed(RING, moved, view(&[], &[(RING, 1), (AMULET, 1)])),
            ],
        },
    )?;
    let steps = presses(&capture);
    let shown = replay(capture)?;
    let mut at = 0;
    // For each piece: presses that commit, one refusal inside the delay, one commit after it.
    for (item, slot) in [(AMULET, Necklace), (RING, Ring)] {
        let mut on = false;
        let mut outcomes = Vec::new();
        while let Some(&Some((pressed, outcome))) = steps.get(at) {
            if pressed != item {
                break;
            }
            on ^= outcome == moved;
            let view = shown.get(at + 1).ok_or("missing state")?;
            assert_eq!(worn(view, item), on.then_some(slot), "step {at}");
            outcomes.push(outcome);
            at += 1;
        }
        let refusal = outcomes
            .iter()
            .position(|&outcome| outcome == refused)
            .ok_or("no refusal inside the jewelry delay")?;
        assert!(refusal >= 1);
        assert_eq!(outcomes.get(refusal + 1..), Some(&[moved][..]));
    }
    assert_eq!(at, steps.len());
    Ok(())
}
