use super::*;
use crate::bevy_shell::game_ui::{GameRegions, feature_dialogs, hud};
use tokio::sync::oneshot;
use wire::death_protection::{DeathItemLoss, DeathOutcome, DeathSkillLoss};

pub(super) const SELECTED: &[u32] = &[
    199,
    382,
    503,
    584,
    692,
    wire::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
];
const REPORT: &str = "Experience lost: 1234";
const PROTECTION_REFUSED: &str = "The server refused the death protection query.";
const REPORT_REFUSED: &str = "The server refused the death report query.";

pub(super) fn install_views(app: &mut App) {
    feature_dialogs::install_notice_input_for_test(app);
    let sidebar = app.world_mut().spawn(Node::default()).id();
    let world = app
        .world_mut()
        .spawn((Name::new("Game world"), Node::default()))
        .id();
    app.insert_resource(GameRegions {
        vitals: sidebar,
        minimap: sidebar,
        equipment: sidebar,
        containers: sidebar,
        battle: sidebar,
        skills: sidebar,
        vip: sidebar,
        analyzers: sidebar,
        chat: sidebar,
        bars: sidebar,
        world,
    });
    hud::install(app);
    assert!(!app.world().resource::<hud::DevOverlay>().0);
}

async fn admission(stream: &mut tokio::io::DuplexStream) -> TestResult {
    admit_peer(stream, SELECTED).await?;
    let initial = read_command(stream, 664, &[]).await?;
    send_result(stream, initial, CommandStatus::Accepted, &[0]).await?;
    let (kind, request, reply) = general(legacy_stats());
    let stats = read_command(stream, kind, &request).await?;
    send_result(stream, stats, CommandStatus::Accepted, &reply).await
}

fn accepted_report(outcome: &DeathOutcome) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    DeathReportReply(Some(DeathReport {
        protection: protection(),
        death_type: DeathType::Pve,
        experience_lost: 1234,
    }))
    .encode_with_outcome(outcome)
    .ok_or_else(|| "encode death report".into())
}

fn refresh(outbox: &Outbox) {
    outbox.push(vec![oteryn_session::SessionEvent::ActorVitals(
        oteryn_session::AppliedDelta {
            server_sequence: 3,
            base_revision: 2,
            new_revision: 3,
            value: oteryn_session::ActorVitals {
                health: 99,
                max_health: 100,
                ..default()
            },
        },
    )]);
}

fn visible_under(world: &World, mut entity: Entity, root: Entity) -> bool {
    loop {
        if world
            .get::<Node>(entity)
            .is_some_and(|node| node.display == Display::None)
            || world.get::<Visibility>(entity) == Some(&Visibility::Hidden)
        {
            return false;
        }
        if entity == root {
            return true;
        }
        let Some(parent) = world.get::<ChildOf>(entity) else {
            return false;
        };
        entity = parent.parent();
    }
}

fn visible_hud_text(app: &mut App) -> Vec<&str> {
    let root = app.world().resource::<GameRegions>().world;
    let mut nodes = app.world_mut().query::<(Entity, &Text, &Node)>();
    let world = app.world();
    nodes
        .iter(world)
        .filter(|(entity, _, _)| visible_under(world, *entity, root))
        .map(|(_, text, _)| text.0.as_str())
        .collect()
}

pub(super) async fn visible_hud(app: &mut App, expected: &[&str]) -> TestResult {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            tick(app)?;
            app.update();
            let nodes = visible_hud_text(app);
            if expected
                .iter()
                .all(|needle| nodes.iter().any(|text| text.contains(needle)))
            {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .map_err(|_| format!("visible production HUD nodes did not contain {expected:?}"))?
}

/// Ok closes the reference death window.
pub(super) fn press_ok(app: &mut App) -> TestResult {
    app.update();
    let button = ok_button(app).ok_or("the death window")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    assert!(ok_button(app).is_none(), "the death window is closed");
    Ok(())
}

fn ok_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "death.ok").then_some(entity))
}

#[test]
fn default_death_hud_shows_retry_item_and_skill_losses_after_ok() -> TestResult {
    let report = accepted_report(&DeathOutcome {
        skills: vec![DeathSkillLoss {
            family: 0,
            levels_lost: 1,
            progress_bps_lost: Some(125),
        }],
        items: vec![DeathItemLoss {
            instance: [3; 16],
            item_type: "oteryn:item.tibia.i3031".into(),
            count: 4,
            backpack: false,
        }],
    })?;
    let (request_seen, retry_requested) = oneshot::channel();
    let (continue_clicked, send_retry) = oneshot::channel();
    play_reports_with_peer(
        SELECTED,
        install_views,
        async move |mut stream| {
            admission(&mut stream).await?;
            let first = read_command(&mut stream, 6331, &[1]).await?;
            send_result(&mut stream, first, CommandStatus::Rejected, &[]).await?;
            let retry = read_command(&mut stream, 6331, &[]).await?;
            request_seen
                .send(())
                .map_err(|()| "retry request receiver closed")?;
            send_retry.await?;
            send_result(&mut stream, retry, CommandStatus::Accepted, &report).await?;
            std::future::pending().await
        },
        async move |app, outbox| {
            rendered(app, "Level: 42").await?;
            respawn(outbox, Some(id(7)));
            death_text(app, REPORT_REFUSED).await?;
            refresh(outbox);
            retry_requested.await?;
            press_ok(app)?;
            continue_clicked
                .send(())
                .map_err(|()| "retry reply receiver closed")?;
            visible_hud(
                app,
                &[
                    "4 × oteryn:item.tibia.i3031",
                    "Magic · Levels lost 1 · Progress lost 1.25%",
                ],
            )
            .await
        },
    )
}

fn accepted_report_in_hud(refuse_refresh: bool) -> TestResult {
    let report = accepted_report(&DeathOutcome::default())?;
    play_reports_with_peer(
        SELECTED,
        install_views,
        async move |mut stream| {
            admission(&mut stream).await?;
            let request = read_command(&mut stream, 6331, &[1]).await?;
            send_result(&mut stream, request, CommandStatus::Accepted, &report).await?;
            if refuse_refresh {
                let refresh = read_command(&mut stream, 664, &[]).await?;
                send_result(&mut stream, refresh, CommandStatus::Rejected, &[]).await?;
            }
            std::future::pending().await
        },
        async move |app, outbox| {
            rendered(app, "Level: 42").await?;
            respawn(outbox, Some(id(7)));
            death_text(app, REPORT).await?;
            press_ok(app)?;
            if refuse_refresh {
                refresh(outbox);
                visible_hud(app, &[REPORT, PROTECTION_REFUSED]).await?;
                let nodes = visible_hud_text(app);
                assert!(
                    nodes.iter().any(|text| text.contains(REPORT) && !text.contains(PROTECTION_REFUSED))
                        && nodes.iter().any(|text| text.contains(PROTECTION_REFUSED) && !text.contains(REPORT)),
                    "expected separate report and refusal nodes, got {nodes:?}"
                );
                Ok(())
            } else {
                visible_hud(app, &[REPORT]).await
            }
        },
    )
}

#[test]
fn default_death_hud_shows_accepted_report_after_ok() -> TestResult {
    accepted_report_in_hud(false)
}

#[test]
fn default_death_hud_shows_accepted_report_and_background_664_refusal() -> TestResult {
    accepted_report_in_hud(true)
}
