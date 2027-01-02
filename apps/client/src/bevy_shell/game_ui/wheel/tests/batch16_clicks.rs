//! The Wheel of Destiny opened over a real session: points added, removed, saved and reset.
mod batch33_inspect;

use super::super::{Control, Kind, Round, Step, WheelChange, round};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{Live, batch23_answers::text_where},
};
use bevy::{prelude::*, ui::InteractionDisabled};
use oteryn_client_runtime::{
    wheel_allocation::{atelier, wheel},
    wheel_presentation::{self as preview, Node, Reply, Request, Revelation, Stage},
};

pub(super) const WHEEL: u32 = wheel::COMMAND_TYPE_WHEEL_ALLOCATION;
/// The points of a knight of level 130.
const AVAILABLE: u32 = 80;
/// The green centre slice; it is full, so the slices next to it are open.
pub(super) const CENTRE: usize = 14;
/// A green slice beside the centre.
pub(super) const MASTERY: usize = 8;

/// The slices of `rulesets/progression/wheel-of-destiny/wheel.json` for a knight.
fn nodes() -> Vec<Node> {
    let slices: [(u8, u16, u32, &[u8], &str); 36] = [
        (0, 200, 375, &[1, 6], "Battle Instinct"),
        (0, 150, 225, &[2, 6, 7], "Mana Leech"),
        (0, 100, 125, &[3, 7, 8], "Life Leech"),
        (1, 100, 125, &[2, 4, 9, 10], "Weapon Skill Boost"),
        (1, 150, 225, &[3, 10, 11], "Gem Vessel"),
        (1, 200, 375, &[4, 11], "Augmented Front Sweep"),
        (0, 150, 225, &[1, 7, 12], "Gem Vessel"),
        (0, 100, 125, &[2, 8, 12, 13], "Augmented Shield Slam"),
        (0, 75, 50, &[2, 7, 9, 13, 14], "Revelation Mastery"),
        (1, 75, 50, &[3, 8, 10, 15, 16], "Gem Vessel"),
        (1, 100, 125, &[3, 9, 16, 17], "Augmented Groundshaker"),
        (1, 150, 225, &[4, 10, 17], "Mana Leech"),
        (
            0,
            100,
            125,
            &[6, 7, 13, 18],
            "Augmented Intense Wound Cleansing",
        ),
        (0, 75, 50, &[7, 8, 12, 14, 19], "Weapon Skill Boost"),
        (0, 50, 0, &[], "Gem Vessel"),
        (1, 50, 0, &[], "Augmented Fierce Berserk"),
        (1, 75, 50, &[9, 10, 15, 17, 22], "Revelation Mastery"),
        (1, 100, 125, &[10, 11, 16, 23], "Life Leech"),
        (3, 100, 125, &[12, 19, 24, 25], "Mana Leech"),
        (3, 75, 50, &[13, 18, 20, 25, 26], "Revelation Mastery"),
        (3, 50, 0, &[], "Augmented Front Sweep"),
        (2, 50, 0, &[], "Gem Vessel"),
        (2, 75, 50, &[16, 21, 23, 27, 28], "Weapon Skill Boost"),
        (2, 100, 125, &[17, 22, 28, 29], "Augmented Shield Slam"),
        (3, 150, 225, &[18, 25, 31], "Life Leech"),
        (3, 100, 125, &[18, 19, 26, 32], "Augmented Groundshaker"),
        (3, 75, 50, &[19, 20, 25, 27, 32], "Gem Vessel"),
        (2, 75, 50, &[21, 22, 26, 28, 33], "Revelation Mastery"),
        (
            2,
            100,
            125,
            &[22, 23, 27, 33],
            "Augmented Intense Wound Cleansing",
        ),
        (2, 150, 225, &[23, 28, 34], "Gem Vessel"),
        (3, 200, 375, &[24, 31], "Augmented Fierce Berserk"),
        (3, 150, 225, &[24, 25, 32], "Gem Vessel"),
        (3, 100, 125, &[25, 26, 31, 33], "Weapon Skill Boost"),
        (2, 100, 125, &[27, 28, 32, 34], "Mana Leech"),
        (2, 150, 225, &[28, 29, 33], "Life Leech"),
        (2, 200, 375, &[29, 34], "Battle Healing"),
    ];
    slices
        .into_iter()
        .map(
            |(domain, capacity, minimum_points, unlock_from, name)| Node {
                domain,
                capacity,
                minimum_points,
                unlock_from: unlock_from.to_vec(),
                name: name.into(),
                per_point: gives(name, "Mitigation multiplier: +0.03 percentage points"),
                full_slot: gives(name, "+0.75% life leech"),
            },
        )
        .collect()
}

/// Only this slice tells what it gives.
fn gives(name: &str, gain: &str) -> Vec<String> {
    (name == "Life Leech")
        .then(|| gain.to_owned())
        .into_iter()
        .collect()
}

#[test]
fn a_pointed_slice_tells_what_it_gives() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0])?;
        slice_says(&mut live, 34, "0 / 150", "Life Leech")?;
        reads(&mut live, "+0% Mitigation Multiplier")?;
        live.client.wait("what each point gives", |app| {
            let world = app.world_mut();
            let mut hints = world.query::<&super::super::parts::HoverText>();
            hints
                .iter(world)
                .any(|hint| hint.0 == "Each point: +0.03% Mitigation Multiplier")
        })?;
        reads(&mut live, "+0.75% life leech")
    })
}

fn revelations() -> Vec<Revelation> {
    let names = [
        "Gift of Life",
        "Executioner's Throw",
        "Combat Mastery",
        "Avatar of Steel",
    ];
    (0..)
        .zip(names)
        .map(|(domain, name)| Revelation {
            domain,
            name: name.into(),
            stages: [250, 500, 1000]
                .map(|minimum_points| Stage {
                    minimum_points,
                    effects: Vec::new(),
                })
                .to_vec(),
        })
        .collect()
}

/// The full centre and these points beside it.
pub(super) fn spread(mastery: u16) -> [u16; 36] {
    let mut points = [0; 36];
    points[CENTRE] = 50;
    points[MASTERY] = mastery;
    points
}

/// `dispatch-progression`, `gameplay_transport/wheel_allocation.rs`, answers a read, a save and
/// a reset with this frame; a refusal by the rules is part of it.
pub(super) fn allocation(
    refused: bool,
    revision: u64,
    points: [u16; 36],
    vessels: Option<wheel::WheelVessels>,
) -> TestResult<Vec<u8>> {
    let reply = wheel::WheelAllocationReply {
        refused,
        revision,
        points,
        vessels,
    };
    Ok(wheel::encode_wheel_reply(&reply).map_err(|error| format!("{error:?}"))?)
}

/// Serves the reads that follow every change: the allocation and the Atelier, here without gems,
/// and then the preview of `dispatch-progression`, `gameplay_transport/wheel_presentation.rs`.
pub(super) fn current(live: &mut Live, revision: u64, points: [u16; 36]) -> TestResult {
    reread(live, revision, points)?;
    changeable(live)
}

/// The same reads for a window that closes with the answer.
pub(super) fn reread(live: &mut Live, revision: u64, points: [u16; 36]) -> TestResult {
    let id = live.asks_for("the current points", WHEEL, &[8, 0])?;
    let read = allocation(false, revision, points, None)?;
    live.server.accept(id, &read)?;
    let atelier = atelier::encode_reply(&atelier::AtelierReply {
        refused: false,
        revision: 3,
        gems: Vec::new(),
        grades: Vec::new(),
        quality_quotes: Vec::new(),
        grade_quotes: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    let id = live.asks_for("the gems", atelier::COMMAND_TYPE_ATELIER_QUERY, &[])?;
    live.server.accept(id, &atelier)?;
    preview_answered(live, revision, points)
}

/// The client asks what these points give; the server finds them valid.
pub(super) fn previewed(live: &mut Live, revision: u64, points: [u16; 36]) -> TestResult {
    preview_answered(live, revision, points)?;
    changeable(live)
}

fn changeable(live: &mut Live) -> TestResult {
    // Reset is enabled only while the points can be changed.
    live.client.wait("the wheel can be changed", |app| {
        control(app, &Kind::Reset)
            .is_some_and(|reset| app.world().get::<InteractionDisabled>(reset).is_none())
    })
}

pub(super) fn preview_answered(live: &mut Live, revision: u64, points: [u16; 36]) -> TestResult {
    // The revision of the Atelier follows that of the wheel.
    let mut wanted = [revision, 3].map(u64::to_le_bytes).concat();
    for slice in points {
        wanted.extend(slice.to_le_bytes());
    }
    // Four empty vessels.
    wanted.extend([0; 4]);
    let (id, asked) = live.asks("the preview", preview::COMMAND_TYPE_WHEEL_PRESENTATION)?;
    // The client's own number of the preview comes first.
    assert_eq!(asked.get(8..), Some(wanted.as_slice()));
    let reply = Reply {
        request: Request::decode(&asked).ok_or("the asked preview")?,
        catalogue: "wheel-of-destiny@1".into(),
        vocation: "elite_knight".into(),
        available: AVAILABLE,
        unlock_points: AVAILABLE,
        removal_permitted: true,
        eligible: true,
        draft_valid: true,
        reason: String::new(),
        nodes: nodes(),
        revelations: revelations(),
        current: Vec::new(),
        draft: Vec::new(),
    };
    live.server
        .accept(id, &reply.encode().ok_or("the preview")?)
}

/// The server's wheel with the full centre slice, opened with its toolbar button.
pub(super) fn open(size: [u32; 2]) -> TestResult<Live> {
    let capability = wheel::CAPABILITY_WHEEL_ALLOCATION_V1;
    let mut live = Live::opened_by(size, "wheel", &[capability], &[])?;
    let id = live.asks_for("the wheel", WHEEL, &[8, 0])?;
    live.server
        .accept(id, &allocation(false, 7, spread(0), None)?)?;
    current(&mut live, 7, spread(0))?;
    left(&mut live, 30)?;
    Ok(live)
}

pub(super) fn control(app: &mut App, kind: &Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| (control.0 == *kind).then_some(entity))
}

pub(super) fn press(live: &mut Live, what: &str, kind: &Kind) -> TestResult {
    live.client.click(what, |app| control(app, kind))
}

/// The pixel in the middle of a slice of the round picture.
pub(super) fn slice_point(client: &mut Client, index: usize) -> TestResult<Vec2> {
    let (_, place) = client.shown("the round picture", |app| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<Round>>()
            .single(world)
            .ok()
    })?;
    Ok(place.min + round::slice_centre(index) / round::SIZE as f32 * place.size())
}

/// Clicks one of the four buttons below the perks of the chosen slice.
pub(super) fn step(client: &mut Client, change: WheelChange) -> TestResult {
    client.click(&format!("{change:?}"), |app| step_button(app, change))
}

pub(super) fn step_button(app: &mut App, change: WheelChange) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Step)>()
        .iter(world)
        .find_map(|(entity, step)| (step.0 == change).then_some(entity))
}

/// Points at the slice and reads its points and name in the information box.
pub(super) fn slice_says(live: &mut Live, index: usize, points: &str, name: &str) -> TestResult {
    let point = slice_point(&mut live.client, index)?;
    live.client.point_at(point)?;
    for wanted in [points, name] {
        reads(live, wanted)?;
    }
    Ok(())
}

/// Waits for exactly this text.
pub(super) fn reads(live: &mut Live, wanted: &str) -> TestResult {
    live.client.wait(wanted, |app| {
        text_where(app, |text| text == wanted).is_some()
    })
}

/// The points that are left, of the 80 of this knight.
pub(super) fn left(live: &mut Live, points: u32) -> TestResult {
    reads(live, &format!("{points} / {AVAILABLE}"))
}

/// The request of a save (1) or a reset (2), written out byte by byte around the number that the
/// client gives to every change.
pub(super) fn change(
    action: u8,
    revision: u8,
    points: [u16; 36],
    asked: &[u8],
    vessels: bool,
) -> TestResult<Vec<u8>> {
    let mut bytes = vec![8, action, 18, 16];
    bytes.extend(asked.get(4..20).ok_or("the number of the change")?);
    bytes.extend([24, revision]);
    for slice in points {
        bytes.extend([32, u8::try_from(slice)?]);
    }
    if vessels {
        // Four empty vessels.
        bytes.extend([42, 0].repeat(4));
    }
    Ok(bytes)
}

/// The neighbours of the round picture are the slices that open each other, so a slice lies where
/// OTClient draws it and not only in the right ring.
#[test]
fn a_slice_lies_beside_the_slices_that_open_it() {
    for (index, node) in nodes().iter().enumerate() {
        let near = |other: &u8| {
            let other = round::slice_centre(usize::from(*other));
            round::slice_centre(index).distance(other)
        };
        for other in &node.unlock_from {
            assert!(near(other) < 150., "slice {index} is far from {other}");
        }
    }
}

#[test]
fn points_are_added_to_the_chosen_slice_taken_back_and_applied() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            let point = slice_point(&mut live.client, MASTERY)?;
            live.client.player_click_at(point)?;
            live.shows("Dedication Perk")?;
            for points in [1, 2] {
                step(&mut live.client, WheelChange::Add(1))?;
                previewed(&mut live, 7, spread(points))?;
            }
            slice_says(&mut live, MASTERY, "2 / 75", "Revelation Mastery")?;
            left(&mut live, 28)?;

            step(&mut live.client, WheelChange::Remove(1))?;
            previewed(&mut live, 7, spread(1))?;
            slice_says(&mut live, MASTERY, "1 / 75", "Revelation Mastery")?;
            left(&mut live, 29)?;

            press(&mut live, "Apply", &Kind::Apply)?;
            let (id, asked) = live.asks("the save", WHEEL)?;
            assert_eq!(asked, change(1, 7, spread(1), &asked, true)?);
            let saved = allocation(false, 8, spread(1), Some([None; 4]))?;
            live.server.accept(id, &saved)?;
            current(&mut live, 8, spread(1))?;
            live.shows("The server confirmed the request")?;
            slice_says(&mut live, MASTERY, "1 / 75", "Revelation Mastery")?;
            slice_says(&mut live, CENTRE, "50 / 50", "Gem Vessel")?;
            left(&mut live, 29)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_reset_brings_the_points_back_and_an_accepted_one_empties_the_wheel() -> TestResult {
    const NONE: [u16; 36] = [0; 36];
    scenario(|| {
        for size in SIZES {
            let mut live = open(size)?;
            press(&mut live, "Reset", &Kind::Reset)?;
            previewed(&mut live, 7, NONE)?;
            slice_says(&mut live, CENTRE, "0 / 50", "Gem Vessel")?;
            left(&mut live, 80)?;

            // A fight has begun since the preview.
            press(&mut live, "Apply", &Kind::Apply)?;
            let (id, asked) = live.asks("the reset", WHEEL)?;
            assert_eq!(asked, change(2, 7, NONE, &asked, false)?);
            live.server
                .accept(id, &allocation(true, 7, spread(0), None)?)?;
            current(&mut live, 7, spread(0))?;
            live.shows("The server refused the change")?;
            slice_says(&mut live, CENTRE, "50 / 50", "Gem Vessel")?;
            left(&mut live, 30)?;

            press(&mut live, "Reset", &Kind::Reset)?;
            previewed(&mut live, 7, NONE)?;
            press(&mut live, "Apply", &Kind::Apply)?;
            let (id, again) = live.asks("the second reset", WHEEL)?;
            assert_eq!(again, change(2, 7, NONE, &again, false)?);
            assert_ne!(again, asked, "a new reset has its own number");
            live.server.accept(id, &allocation(false, 8, NONE, None)?)?;
            current(&mut live, 8, NONE)?;
            live.shows("The server confirmed the request")?;
            slice_says(&mut live, CENTRE, "0 / 50", "Gem Vessel")?;
            left(&mut live, 80)?;
        }
        Ok(())
    })
}

#[test]
fn a_polish_player_reads_and_uses_the_wheel_in_polish() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            for size in SIZES {
                let mut live = open(size)?;
                for caption in ["Dostępne punkty awansu", "Pracownia klejnotów"] {
                    live.shows(caption)?;
                }
                live.shows("Atuty oddania")?;
                press(&mut live, "the summary", &Kind::Fold)?;
                live.shows("Podsumowanie")?;
                for english in ["Promotion Points", "Gem Atelier", "Dedication Perks"] {
                    assert!(!live.says(english), "{size:?} {english}");
                }
            }
            Ok(())
        })
    })
}
