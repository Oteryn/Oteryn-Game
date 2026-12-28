//! What the boss window's buttons do.
use super::*;

pub(super) fn track(
    event: On<Activate>,
    toggles: Query<&TrackToggle, Without<bevy::ui::InteractionDisabled>>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(toggle) = toggles.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == toggle.generation
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        let intent = if toggle.track {
            oteryn_client_ui::cyclopedia_tracker::Intent::Add
        } else {
            oteryn_client_ui::cyclopedia_tracker::Intent::Remove
        };
        play.link
            .cyclopedia_tracker_change(true, intent, &toggle.key);
    }
}

pub(super) fn activate(
    event: On<Activate>,
    controls: Query<&Action, Without<bevy::ui::InteractionDisabled>>,
    mut search: Query<&mut bevy::text::EditableText, With<BossSearch>>,
    snapshot: Res<Snapshot>,
    mut removal: ResMut<Removal>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(action) = controls.get(event.entity) else {
        return;
    };
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == action.generation
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        // Any other control withdraws the question.
        let confirmed = (removal.0.is_some() && action.kind == Kind::ConfirmRemove)
            && removal
                .asked(action.generation, &play.link.boss_encounter_panel())
                .is_some();
        if removal.0.is_some() {
            removal.0 = None;
        }
        match action.kind {
            Kind::ConfirmRemove if confirmed => {
                play.link.boss_encounter_request(Intent::SlotRemoveSelected)
            }
            Kind::ConfirmRemove | Kind::CancelRemove => {}
            Kind::Request(Intent::SlotRemoveSelected) => {
                let panel = play.link.boss_encounter_panel();
                match removable(&panel) {
                    Some((boss, fee)) => {
                        removal.0 = Some((
                            action.generation,
                            panel.fields[1].clone(),
                            boss.to_owned(),
                            fee,
                        ))
                    }
                    // Nothing to remove: the request explains why.
                    None => play.link.boss_encounter_request(Intent::SlotRemoveSelected),
                }
            }
            Kind::Request(intent @ (Intent::CatalogueNext | Intent::CataloguePrevious)) => {
                if let Some((generation, displayed, _, _)) = &snapshot.0
                    && *generation == action.generation
                {
                    play.link.boss_encounter_page(displayed, intent);
                }
            }
            Kind::Request(intent) => play.link.boss_encounter_request(intent),
            Kind::Stage(i) => play.link.boss_visibility_toggle(false, i),
            Kind::Rarity(i) => play.link.boss_visibility_toggle(true, i),
            Kind::Search | Kind::ClearSearch => {
                let Ok(mut search) = search.single_mut() else {
                    return;
                };
                if action.kind == Kind::ClearSearch {
                    *search = bevy::text::EditableText::new("");
                    // live_search retries once the outstanding catalogue response arrives.
                    if snapshot.0.as_ref().is_none_or(|(_, panel, ..)| {
                        !panel.selected || panel.pending || panel.browser_search.is_empty()
                    }) {
                        return;
                    }
                }
                let value = search.value().to_string();
                if value.trim().len() <= 48 {
                    play.link
                        .boss_encounter_browse(value.trim(), BossCategory::All, false);
                    play.link.boss_encounter_request(Intent::Catalogue);
                }
            }
            Kind::Boss(previous) => play.link.bosstiary_select_boss(previous),
            Kind::Difficulty => play.link.bosstiary_difficulty_open(),
            Kind::Slot => play.link.boss_slot_select_slot(),
            Kind::SlotBoss(previous) => play.link.boss_slot_select_boss(previous),
        }
    }
}
