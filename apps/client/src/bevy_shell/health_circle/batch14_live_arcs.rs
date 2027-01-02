//! The arcs as painted, for the vitals a real session receives.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    ActorVitals,
    test_support::wire::{DomainSnapshot, actor_spell},
};

const MAXIMUM: u32 = 1_000;

fn vitals(health: u32) -> TestResult<Vec<u8>> {
    Ok(actor_spell::encode_actor_vitals(&ActorVitals {
        health,
        max_health: MAXIMUM,
        mana: 100,
        max_mana: 100,
        ..default()
    })
    .map_err(|error| format!("{error:?}"))?)
}

/// What one side of the overlay image shows.
#[derive(Debug, PartialEq)]
struct Painted {
    /// The first and the last painted pixel row.
    rows: [usize; 2],
    /// The colour of the stroke inside its dark edge.
    colour: [u8; 3],
}

impl Painted {
    fn height(&self) -> f32 {
        (self.rows[1] - self.rows[0]) as f32
    }
}

/// The empty part of an arc has half of the opacity of the filled one, which is full here.
const TRACK_ALPHA: u8 = 128;

/// The left side is health, the right side is mana.
fn painted(app: &App, right: bool) -> TestResult<Painted> {
    let world = app.world();
    let image = world
        .resource::<Assets<Image>>()
        .get(&world.resource::<ArcLayer>().image)
        .ok_or("no arc image")?;
    let width = image.width() as usize;
    let mut rows: Option<[usize; 2]> = None;
    let mut colour = [0; 3];
    let pixels = image.data.as_ref().ok_or("no pixels")?;
    for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] <= TRACK_ALPHA || (index % width >= width / 2) != right {
            continue;
        }
        let row = index / width;
        let [first, _] = rows.unwrap_or([row; 2]);
        rows = Some([first, row]);
        let brightness = |rgb: &[u8]| rgb.iter().map(|part| u32::from(*part)).sum::<u32>();
        if brightness(&pixel[..3]) > brightness(&colour) {
            colour = [pixel[0], pixel[1], pixel[2]];
        }
    }
    Ok(Painted {
        rows: rows.ok_or("nothing is painted")?,
        colour,
    })
}

/// The server sends this health; the arcs are painted for it.
fn after(live: &mut Live, revision: u64, health: u32) -> TestResult<[Painted; 2]> {
    live.server.push(
        actor_spell::STATE_DOMAIN_ACTOR_VITALS,
        revision,
        actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
        &vitals(health)?,
    )?;
    live.client.wait("the new health", |app| {
        Live::play(app)
            .and_then(|play| play.link.actor_vitals())
            .is_some_and(|vitals| vitals.health == health)
    })?;
    live.client.app.update();
    let app = &live.client.app;
    Ok([painted(app, false)?, painted(app, true)?])
}

#[test]
fn a_quarter_of_the_health_paints_a_quarter_of_the_left_arc() -> TestResult {
    scenario(|| {
        let start = vitals(500)?;
        let mut live = Live::new(
            SIZES[0],
            &[6],
            &[DomainSnapshot {
                domain_id: actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                revision: 1,
                snapshot_type: actor_spell::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                payload: &start,
            }],
        )?;
        {
            let mut owner = live.client.app.world_mut().non_send_mut::<HostOwner>();
            let preferences = &mut owner.settings.preferences;
            preferences.health_circle = true;
            preferences.arcs.health = true;
            preferences.arcs.mana = true;
            preferences.arcs.opacity = 100;
        }
        let [full, mana] = after(&mut live, 1, MAXIMUM)?;
        let [quarter, still] = after(&mut live, 2, MAXIMUM / 4)?;
        // One in a thousand paints little more than the width of the stroke itself.
        let [least, _] = after(&mut live, 3, 1)?;

        // The colours of the reference's health bar over 92 percent and from 9 to 30 percent.
        assert_eq!(full.colour, [0, 188, 0]);
        assert_eq!(quarter.colour, [191, 10, 10]);
        // Health does not move the mana arc, which is full.
        assert_eq!(mana, still);
        assert_eq!(mana.rows, full.rows);
        // The reference clips the arc to the percentage of its height, from the bottom. Painted
        // rows are whole pixels of an arc some eighty pixels high.
        assert_eq!(
            quarter.rows[1], full.rows[1],
            "the arc empties from the top"
        );
        let share = (quarter.height() - least.height()) / (full.height() - least.height());
        assert!(
            (share - 0.25).abs() < 0.06,
            "a quarter paints {share}: {full:?} {quarter:?} {least:?}"
        );

        // Healing fills it again.
        let [healed, _] = after(&mut live, 4, MAXIMUM)?;
        assert_eq!(healed, full);
        Ok(())
    })
}
