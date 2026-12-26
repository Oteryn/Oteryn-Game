//! Scoped Ratha and Fryclops interactions for 20 Years a Cook.
use super::*;

pub(super) const FIRE: &str = "oteryn:quest-callback/authored-cook/fire-catapult";

pub(super) fn rival_for(
    cohorts: &personal_encounter::Cohorts,
    runtime: &ChannelRuntimeV1,
    callback: &Callback,
    fence: CurrentCharacterGameplayFence,
    session: GameSessionId,
) -> Option<ExactActorRef> {
    let removal = callback.effects.creature_removal.as_ref()?;
    if removal.creatures.as_slice() != [COOK_ENCOUNTERS.fryclops] {
        return None;
    }
    cohorts.one_owned_live_creature(
        runtime,
        *fence.character_id.as_bytes(),
        session,
        COOK_ENCOUNTERS.island,
        |actor| {
            runtime
                .check_mount_taming_subject(actor, COOK_ENCOUNTERS.fryclops)
                .is_ok()
                && runtime
                    .read_actor_position(actor)
                    .ok()
                    .and_then(|snapshot| native(snapshot.position()))
                    .is_some_and(|position| {
                        removal.contains(Position {
                            x: position.x,
                            y: position.y,
                            floor: position.floor,
                        })
                    })
        },
    )
}

fn launch(
    runtime: &mut ChannelRuntimeV1,
    exact_rival: ExactActorRef,
) -> Result<(), UseDisposition> {
    let stamp = runtime
        .issue_owner_work()
        .map_err(|_| UseDisposition::StaleState)?;
    let content = runtime.content_pin().server_artifact_digest();
    runtime
        .remove_current_native_encounter_subject(
            stamp,
            exact_rival,
            COOK_ENCOUNTERS.fryclops,
            content,
        )
        .map_err(|_| UseDisposition::StaleState)
}

pub(super) const LURE_RATHA: &str = "oteryn:quest-callback/authored-cook/lure-ratha";
pub(super) const FILL_RATHA_CONTAINER: &str =
    "oteryn:quest-callback/authored-cook/fill-ratha-container";

pub(super) fn recycles_visit(callback: &str) -> bool {
    [
        COOK_ENCOUNTERS.find_ratha,
        COOK_ENCOUNTERS.return_to_ratha,
        COOK_ENCOUNTERS.island,
    ]
    .contains(&callback)
}

pub(super) fn left_ratha_apartment(
    before: MovementLocalPosition,
    after: MovementLocalPosition,
) -> bool {
    // The native Kazordoon exit returns from the apartment to the approach portal.
    before.floor == COOK_ENCOUNTERS.apartment_floor
        && (COOK_ENCOUNTERS.apartment_x.0..=COOK_ENCOUNTERS.apartment_x.1).contains(&before.x)
        && (COOK_ENCOUNTERS.apartment_y.0..=COOK_ENCOUNTERS.apartment_y.1).contains(&before.y)
        && after
            == (MovementLocalPosition {
                x: COOK_ENCOUNTERS.exit.0,
                y: COOK_ENCOUNTERS.exit.1,
                floor: COOK_ENCOUNTERS.exit.2,
            })
}

pub(super) fn ratha_present(
    cohorts: &personal_encounter::Cohorts,
    runtime: &ChannelRuntimeV1,
    fence: CurrentCharacterGameplayFence,
    session: GameSessionId,
) -> bool {
    cohorts
        .one_owned_live_creature(
            runtime,
            *fence.character_id.as_bytes(),
            session,
            COOK_ENCOUNTERS.return_to_ratha,
            |actor| runtime.matches_live_creature_identity(actor, COOK_ENCOUNTERS.ratha.as_bytes()),
        )
        .is_some()
}

/// The original native subject stays reserved until the receipt outcome is known.
pub(super) fn settle(
    runtime: &mut ChannelRuntimeV1,
    reservation: &definition_target::PendingGroundActors,
    committed: bool,
) -> bool {
    reservation.release(runtime);
    if !committed {
        return runtime.owner_fence().is_ok();
    }
    if let [rival] = reservation.actors.as_slice()
        && runtime.owner_fence().is_ok()
        && (!runtime.contains_live_creature(*rival) || launch(runtime, *rival).is_ok())
    {
        return true;
    }
    runtime.retire_owner_cycle();
    false
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CookEncounters<'a> {
    island: &'a str,
    fryclops: &'a str,
    find_ratha: &'a str,
    return_to_ratha: &'a str,
    ratha: &'a str,
    apartment_x: (i32, i32),
    apartment_y: (i32, i32),
    exit: (i32, i32, i16),
    apartment_floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static COOK_ENCOUNTERS: std::sync::LazyLock<CookEncounters<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/cook-encounters.json"
        ))
        .expect("invalid cook-encounters content")
    });

#[test]
fn loads_cook_encounters() {
    assert!(COOK_ENCOUNTERS.find_ratha != COOK_ENCOUNTERS.return_to_ratha);
}
