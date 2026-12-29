//! The Status button of a battle row under the player's pointer, over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, visible_texts},
};

const ZED: EntityRef = EntityRef {
    identity: id(10),
    generation: 4,
};
/// No capability for names: the rows are told apart by their creatures.
const CAPABILITIES: [u32; 2] = [6, zones_nologout::CAPABILITY_PLAYER_STATUS_V1];
const LABEL: &str = "Away · No logout";

fn status_button(app: &mut App, target: EntityRef) -> Option<Entity> {
    let world = app.world_mut();
    let rows: Vec<Entity> = world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .filter(|(_, action)| matches!(action.command, Command::Attack(row) if row == target))
        .map(|(entity, _)| entity)
        .collect();
    world
        .query::<(Entity, &Name, &ChildOf)>()
        .iter(world)
        .find_map(|(entity, name, parent)| {
            (name.as_str() == "Player status" && rows.contains(&parent.parent())).then_some(entity)
        })
}

/// The frame the dispatch's `connection/visibility.rs` sends when players come or go.
fn visible(
    played: &mut Played,
    base: u64,
    enter: Vec<WorldSpatialEntity>,
    leave: Vec<EntityRef>,
) -> TestResult {
    let delta = spatial::encode_world_spatial_entities_delta(&spatial::WorldSpatialEntitiesDelta {
        content_generation: CONTENT,
        actor_position: POSITION,
        enter,
        update: Vec::new(),
        leave,
    })
    .map_err(oteryn_session::SessionError::WorldSpatial)?;
    played.push(
        wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        base,
        spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        delta,
    )
}

/// The reply of the dispatch's `connection/routing/player_status.rs`: the presence and the
/// no-logout zone. The first request is refused, as for a player who has just hidden.
#[test]
fn status_on_the_second_battle_row_asks_for_that_player_until_he_leaves() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(size, &CAPABILITIES, &[], move |kind, _| {
                Ok(
                    if kind == zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY
                        && std::mem::replace(&mut refused, true)
                    {
                        Answer::accept(vec![2, 1])
                    } else {
                        Answer::reject(Vec::new())
                    },
                )
            })?;
            visible(&mut played, 1, vec![player(ZED, POSITION.x + 2)], vec![])?;
            let second = |app: &mut App| status_button(app, ZED);
            let (_, lower) = played.client.shown("Status of the second row", second)?;
            let (_, upper) = played
                .client
                .shown("Status of the first row", |app| status_button(app, TARGET))?;
            assert!(upper.max.y <= lower.min.y, "{upper:?} above {lower:?}");

            let mut wanted = ZED.identity.to_vec();
            wanted.extend_from_slice(&ZED.generation.to_be_bytes());
            let kind = zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY;
            played.client.click("Status of the second row", second)?;
            assert_eq!(played.sent(kind)?, wanted);
            // The refusal gives the button back; the second click is answered.
            let end = std::time::Instant::now() + DEADLINE;
            while played.unread(kind).is_empty() {
                assert!(
                    std::time::Instant::now() < end,
                    "a refused request stays open"
                );
                assert!(!visible_texts(&mut played.client.app).contains(&LABEL.to_owned()));
                played.client.click("Status of the second row", second)?;
            }
            assert_eq!(played.sent(kind)?, wanted);
            played.texts("the label of the second player", |texts| {
                texts.iter().filter(|text| *text == LABEL).count() == 1
            })?;

            visible(&mut played, 2, vec![], vec![ZED])?;
            played.texts("no label after the player left", |texts| {
                !texts.iter().any(|text| text == LABEL)
            })?;
            played
                .client
                .wait("the row to go with the player", |app| second(app).is_none())?;
            assert!(status_button(&mut played.client.app, TARGET).is_some());
        }
        Ok(())
    })
}
