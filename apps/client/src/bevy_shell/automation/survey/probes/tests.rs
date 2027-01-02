//! The fake server of the click harness shows which answer makes a use work.
use super::{Job, Probes, Stage, Watch};
use crate::{
    automation::{
        rules::Thing,
        survey::{Finding, Verdict},
    },
    bevy_shell::{
        automation::Controls,
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        owner::HostOwner,
    },
    combat_input::PlayCommand,
};
use bevy::prelude::*;
use oteryn_client_ui::world_interaction::menu::Action;
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const TILE: TileCoord = TileCoord { x: 99, y: 100 };
/// A magical watch of the pinned client: an item that is only used.
const WATCH: u16 = 112;
/// The clock of the probes runs ahead, so the test does not wait for the real time.
const FRAME: Duration = Duration::from_millis(50);

/// The probes of the test with their clock, and the result of the run when it is over.
struct Driven {
    probes: Option<Probes>,
    watch: Watch,
    now: Instant,
    found: Option<Vec<Finding>>,
}

fn drive(
    mut driven: NonSendMut<Driven>,
    mut owner: NonSendMut<HostOwner>,
    mut controls: Controls,
    mut commands: Commands,
) {
    let driven = &mut *driven;
    driven.now += FRAME;
    let Some(probes) = &mut driven.probes else {
        return;
    };
    probes.advance(
        driven.now,
        &mut owner,
        &mut controls,
        &mut commands,
        &mut driven.watch,
    );
    // Only the one job of the test matters, not the parts that would follow.
    if !probes.findings.is_empty() {
        driven.found = driven.probes.take().map(|probes| probes.findings);
    }
}

fn watch_on_the_ground() -> TestResult<WorldSpatialEntity> {
    let entity = EntityRef {
        identity: [9; 16],
        generation: 3,
    };
    Ok(WorldSpatialEntity {
        display_name: None,
        detail: EntityDetail::ObjectWithAppearance {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: Some(9.try_into()?),
            appearance_id: WATCH.try_into()?,
        },
        ..actor(EntityKind::GroundItem, entity, "", [TILE.x, TILE.y])
    })
}

/// The client as it begins to use the item on the ground, with these actors around it.
fn using(actors: Vec<WorldSpatialEntity>) -> TestResult<Client> {
    let mut client = Client::new(SIZES[0], |owner, outbox| {
        let mut rows = vec![watch_on_the_ground()?];
        rows.extend(actors);
        outbox.bevy_hud_fixture(&rows, None);
        outbox.bevy_target_walk_selected();
        outbox.bevy_world_look_selected();
        outbox.bevy_use_with_selected();
        outbox.battle_publish(None, Some(7), &rows);
        show_actors(owner, rows)?;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.prime_icon_assets(root);
        Ok(())
    })?;
    client.wait("the item on its tile", |app| {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .is_some_and(|play| play.view.world_context_target(TILE).is_some())
    })?;
    client.drain();
    let thing = Thing {
        at: ActorPosition {
            x: TILE.x,
            y: TILE.y,
            floor: 7,
        },
        definition: 42,
        appearance: WATCH,
        usable: true,
    };
    let probes = Probes {
        stage: Stage::Next { at: None },
        queue: VecDeque::from([Job::Use {
            thing,
            name: "watch".into(),
            walked: false,
        }]),
        ..Probes::default()
    };
    client.app.insert_non_send(Driven {
        probes: Some(probes),
        watch: Watch::default(),
        now: Instant::now(),
        found: None,
    });
    client.app.add_systems(Last, drive);
    Ok(client)
}

/// Uses the item on the ground. `answer` is what the server then does to the world.
fn used(answer: impl FnOnce(&mut Client) -> TestResult) -> TestResult<Vec<Finding>> {
    let mut client = using(Vec::new())?;
    let action = client.command("use", |command| match command {
        PlayCommand::WorldContext(command) => Some(command.action),
        _ => None,
    })?;
    assert_eq!(action, Action::Use);
    answer(&mut client)?;
    client.wait("the finding", |app| {
        app.world().non_send::<Driven>().found.is_some()
    })?;
    let mut driven = client.app.world_mut().non_send_mut::<Driven>();
    Ok(driven.found.take().unwrap_or_default())
}

#[test]
fn a_use_without_any_answer_is_reported_as_broken() -> TestResult {
    scenario(|| {
        let findings = used(|_| Ok(()))?;
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].check, "use_map_item:watch");
        assert_eq!(findings[0].result, Verdict::Broken, "{findings:?}");
        assert!(findings[0].detail.starts_with("silent"), "{findings:?}");
        Ok(())
    })
}

#[test]
fn a_use_that_takes_the_item_away_works() -> TestResult {
    scenario(|| {
        let findings = used(|client| {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            show_actors(&mut owner, Vec::new())
        })?;
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].result, Verdict::Works, "{findings:?}");
        Ok(())
    })
}

#[test]
fn a_thing_under_a_creature_is_not_used() -> TestResult {
    scenario(|| {
        let entity = EntityRef {
            identity: [8; 16],
            generation: 1,
        };
        let rat = actor(EntityKind::Creature, entity, "Rat", [TILE.x, TILE.y]);
        let mut client = using(vec![rat])?;
        client.wait("the finding", |app| {
            app.world().non_send::<Driven>().found.is_some()
        })?;
        let mut driven = client.app.world_mut().non_send_mut::<Driven>();
        let findings = driven.found.take().unwrap_or_default();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].result, Verdict::NotTested, "{findings:?}");
        Ok(())
    })
}
