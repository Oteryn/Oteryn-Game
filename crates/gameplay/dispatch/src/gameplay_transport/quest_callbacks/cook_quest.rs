//! Scoped Ratha and Fryclops interactions for 20 Years a Cook.
use super::*;

pub(super) const FIRE: &str = "oteryn:quest-callback/authored-cook/fire-catapult";
const ISLAND: &str = "oteryn:quest-callback/authored-cook/fryclops-island";
const FRYCLOPS: &str = "oteryn:creature.fryclops";

pub(super) fn rival_for(
    cohorts: &personal_encounter::Cohorts,
    runtime: &ChannelRuntimeV1,
    callback: &Callback,
    fence: CurrentCharacterGameplayFence,
    session: GameSessionId,
) -> Option<ExactActorRef> {
    let removal = callback.effects.creature_removal.as_ref()?;
    if removal.creatures.as_slice() != [FRYCLOPS] {
        return None;
    }
    cohorts.one_owned_live_creature(
        runtime,
        *fence.character_id.as_bytes(),
        session,
        ISLAND,
        |actor| {
            runtime.check_mount_taming_subject(actor, FRYCLOPS).is_ok()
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
        .remove_current_native_encounter_subject(stamp, exact_rival, FRYCLOPS, content)
        .map_err(|_| UseDisposition::StaleState)
}

pub(super) const LURE_RATHA: &str = "oteryn:quest-callback/authored-cook/lure-ratha";
pub(super) const FILL_RATHA_CONTAINER: &str =
    "oteryn:quest-callback/authored-cook/fill-ratha-container";
const FIND_RATHA: &str = "oteryn:quest-callback/authored-cook/find-ratha";
const RETURN_TO_RATHA: &str = "oteryn:quest-callback/authored-cook/return-to-ratha";
const RATHA: &str = "oteryn:creature.the_rest_of_ratha";

pub(super) fn recycles_visit(callback: &str) -> bool {
    matches!(callback, FIND_RATHA | RETURN_TO_RATHA | ISLAND)
}

pub(super) fn left_ratha_apartment(
    before: MovementLocalPosition,
    after: MovementLocalPosition,
) -> bool {
    // The native Kazordoon exit returns from the apartment to the approach portal.
    before.floor == 15
        && (33389..=33394).contains(&before.x)
        && (31452..=31454).contains(&before.y)
        && after
            == (MovementLocalPosition {
                x: 32592,
                y: 31938,
                floor: 5,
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
            RETURN_TO_RATHA,
            |actor| runtime.matches_live_creature_identity(actor, RATHA.as_bytes()),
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
