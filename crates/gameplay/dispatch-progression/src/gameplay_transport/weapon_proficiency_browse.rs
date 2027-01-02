//! CL7 P08: read-only, pinned catalogue and live session progress. No custody or XP writes.
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner, pinned_index};
use oteryn_protocol_oteryn::weapon_proficiency::{
    PROFICIENCY_PAGE_SIZE, ProficiencyPage, ProficiencyRow,
};

pub async fn execute(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    offset: u32,
) -> Option<ProficiencyPage> {
    let catalogue = owner.proficiency_catalogue.as_ref()?;
    // The same lock fences both the content pin and the session that owns the XP tracks.
    let runtime = owner.runtime.lock().await;
    runtime.owner_fence().ok()?;
    runtime.player_control_facts(actor, session).ok()?;
    let index = pinned_index(&runtime, owner.active_generation)?;
    let native = owner.active_generation?.native_gameplay()?;
    let states = owner.host.proficiencies().lock().ok()?;
    let progress = states.get(&session);
    let mut rows = Vec::with_capacity(PROFICIENCY_PAGE_SIZE);
    let mut total = 0u32;
    for key in catalogue.weapon_keys() {
        let Some(revision) = index.revision(key) else {
            continue;
        };
        let definition = index.definition_ref("Item", key, revision)?;
        if total >= offset && rows.len() < PROFICIENCY_PAGE_SIZE {
            let track = progress.and_then(|state| state.track(key));
            let empty = catalogue.empty_track(key)?;
            let track = track.unwrap_or(&empty);
            rows.push(ProficiencyRow {
                definition,
                name: catalogue
                    .browse_display_name(native, key, revision)?
                    .to_owned(),
                experience: track.progress,
                level: track.shape.track_shape().level(track.progress),
                selections: track.selections.clone(),
            });
        }
        total = total.checked_add(1)?;
    }
    if offset > total {
        return None;
    }
    Some(ProficiencyPage {
        offset,
        total,
        rows,
    })
}
