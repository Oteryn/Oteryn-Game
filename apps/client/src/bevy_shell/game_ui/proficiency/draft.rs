//! A reviewed local build is applied one fenced perk command at a time.
use super::*;
use oteryn_client_runtime::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_BROWSE, ProficiencyCatalogueEntry,
};
use std::collections::BTreeMap;
#[derive(Default)]
pub(super) struct Draft {
    choices: BTreeMap<usize, Option<usize>>,
    base: Option<ProficiencyCatalogueEntry>,
    waiting: Option<(usize, Option<usize>)>,
    generation: Option<(u64, u64)>,
    pub(super) applying: bool,
    // A pending Close can have been requested with no notice visible.
    close: Option<Option<RecoveryPresentation>>,
    ask_close: bool,
    feedback: String,
    /// The click made during the periodic progress read and the choices the player saw then.
    queued: Option<(Kind, WeaponProficiencyPanel)>,
}
impl Draft {
    pub(super) fn controls(&self) -> (bool, bool, String) {
        (
            !self.choices.is_empty(),
            self.ask_close,
            self.feedback.clone(),
        )
    }
    pub(super) fn queued(&self) -> bool {
        self.queued.is_some()
    }
}
/// Whether the last read is the periodic progress read, which no player asked for.
fn polled(panel: &WeaponProficiencyPanel) -> bool {
    panel.command_kind == COMMAND_TYPE_PROFICIENCY_BROWSE
}
/// Whether the player has to wait for an answer; the periodic progress read is not one.
pub(super) fn busy(panel: &WeaponProficiencyPanel) -> bool {
    panel.pending && !polled(panel)
}
/// The panel without what the periodic progress read changes.
fn choices(panel: &WeaponProficiencyPanel) -> WeaponProficiencyPanel {
    let mut choices = WeaponProficiencyPanel {
        pending: false,
        command_kind: 0,
        page: None,
        requested_offset: 0,
        progress_next: None,
        next_poll: None,
        advancements: Vec::new(),
        progress_weapon: 0,
        feedback: None,
        ..panel.clone()
    };
    for entry in choices.catalogue.iter_mut().flat_map(|p| &mut p.entries) {
        entry.experience = 0;
    }
    choices
}
/// Whether only the periodic progress read keeps a click on `shown` from acting at once.
fn only_polled(shown: &WeaponProficiencyPanel, current: &WeaponProficiencyPanel) -> bool {
    (shown.pending || shown != current)
        && (polled(shown) || polled(current))
        && !busy(shown)
        && !busy(current)
        && choices(shown) == choices(current)
}
/// Acts on the queued click once the progress read is in, unless what it was about has changed.
pub(super) fn resume(
    owner: &mut HostOwner,
    state: &mut State,
    panel: Option<&WeaponProficiencyPanel>,
) {
    let blocked = owner.phase != Phase::Playing
        || owner.modal_active()
        || owner
            .play
            .as_ref()
            .is_none_or(|play| play.view.gameplay_input_blocked(&play.link));
    let Some(panel) = panel.filter(|panel| !blocked && !busy(panel)) else {
        state.draft.queued = None;
        return;
    };
    if panel.pending {
        return;
    }
    if let Some((kind, seen)) = state.draft.queued.take()
        && seen == choices(panel)
    {
        perform(owner, state, panel, kind);
    }
}
pub(super) fn projection(panel: &WeaponProficiencyPanel, draft: &Draft) -> WeaponProficiencyPanel {
    let mut result = panel.clone();
    if let Some(entry) = result
        .catalogue
        .as_mut()
        .and_then(|p| p.entries.iter_mut().find(|e| e.definition == panel.weapon))
    {
        for (&level, &perk) in &draft.choices {
            if let Some(row) = entry.levels.get_mut(level) {
                row.selected = perk.and_then(|index| u8::try_from(index).ok());
            }
        }
    }
    result
}
pub(super) fn perform(
    owner: &mut HostOwner,
    state: &mut State,
    panel: &WeaponProficiencyPanel,
    kind: Kind,
) {
    let Some(play) = &mut owner.play else {
        return;
    };
    let link = &play.link;
    let recovery_control = matches!(kind, Kind::AcknowledgeNotice | Kind::LogoutToReconnect);
    let d = &mut state.draft;
    let generation = link.proficiency_draft_generation();
    if d.generation != Some(generation) {
        *d = Draft {
            generation: Some(generation),
            ..Draft::default()
        };
    }
    if d.applying && !recovery_control {
        if matches!(kind, Kind::Close) {
            d.close.get_or_insert_with(|| state.recovery_notice.clone());
            d.feedback = tr!("Waiting for the server").into();
            state.dirty = true;
        }
        return;
    }
    // Save and close records the intent against the displayed draft; advance rechecks
    // the catalogue before sending, even if the refresh reply has already arrived.
    let save_after_refresh = panel.pending && matches!(kind, Kind::SaveClose);
    // A filter only chooses the rows shown here, so a refresh in flight must not lose its click.
    if !recovery_control && !matches!(kind, Kind::Filter(_)) {
        let current = link.weapon_proficiency_panel();
        let refused = (!save_after_refresh && current != *panel)
            || (panel.pending
                && !matches!(
                    kind,
                    Kind::Close | Kind::SaveClose | Kind::DiscardClose | Kind::CancelClose
                ));
        // The last click counts.
        d.queued = (refused && only_polled(panel, &current)).then(|| (kind, choices(panel)));
        if refused {
            return;
        }
    }
    state.dirty = true;
    match kind {
        Kind::AcknowledgeNotice => {
            if let Some(record) = &state.recovery_notice {
                link.acknowledge_weapon_proficiency_recovery(record);
            }
        }
        Kind::LogoutToReconnect => {
            if state.recovery_guidance.is_some_and(|observed| {
                link.weapon_proficiency_recovery_guidance_is_current(observed)
            }) {
                // A stalled logout opens the dialog, which offers the local disconnect.
                if owner.settings.preferences.miscellaneous.confirm_logout
                    || play
                        .link
                        .stalled_logout(std::time::Instant::now())
                        .is_some()
                {
                    owner.request_logout_confirmation();
                } else {
                    play.view.logout(&play.link);
                }
            }
        }
        Kind::Filter(change) => state.filters.change(change),
        Kind::Perk(level, perk) => {
            let Some(entry) = panel.weapon_entry() else {
                return;
            };
            if !panel.selected
                || panel.mutation_uncertain
                || entry
                    .thresholds
                    .get(level)
                    .is_none_or(|xp| entry.experience < *xp)
                || entry
                    .levels
                    .get(level)
                    .is_none_or(|row| perk >= row.perks.len())
            {
                return;
            }
            d.base.get_or_insert_with(|| entry.clone());
            if entry.levels[level].selected.map(usize::from) == Some(perk) {
                d.choices.remove(&level);
            } else {
                d.choices.insert(level, Some(perk));
            }
            if d.choices.is_empty() {
                d.base = None;
            }
            d.feedback = "Preview only; Apply sends the reviewed build.".into();
        }
        Kind::ResetCommitted => {
            let Some(entry) = panel
                .weapon_entry()
                .filter(|_| panel.selected && !panel.mutation_uncertain)
            else {
                return;
            };
            d.choices = entry
                .levels
                .iter()
                .enumerate()
                .filter_map(|(level, data)| data.selected.map(|_| (level, None)))
                .collect();
            d.base = (!d.choices.is_empty()).then(|| entry.clone());
            d.feedback = "Apply to clear the selected weapon’s committed perks.".into();
        }
        Kind::Apply | Kind::SaveClose => {
            // New experience, as the progress read brings it, does not change the reviewed build.
            if d.base
                .as_ref()
                .zip(panel.weapon_entry())
                .is_none_or(|(base, current)| !same_catalogue(base, current, false))
            {
                d.feedback = "Server state changed; reset and review the draft again.".into();
                return;
            }
            d.applying = true;
            d.close = matches!(kind, Kind::SaveClose).then(|| state.recovery_notice.clone());
            d.ask_close = false;
            if panel.pending {
                d.feedback = tr!("Waiting for the server").into();
            } else {
                send_next(link, d, panel);
            }
        }
        Kind::Reset | Kind::CancelClose => {
            if matches!(kind, Kind::Reset) {
                *d = Draft::default();
            } else {
                d.ask_close = false;
            }
        }
        Kind::Close if !d.choices.is_empty() => d.ask_close = true,
        Kind::DiscardClose | Kind::Close => {
            *d = Draft::default();
            link.close_weapon_proficiency(panel, state.recovery_notice.as_ref());
        }
        Kind::Slot(_) | Kind::Offer(_) | Kind::Modify(_) | Kind::Shape(_)
            if !d.choices.is_empty() =>
        {
            d.feedback = "Apply or Reset the draft before shaping a slot.".into()
        }
        Kind::Slot(slot) => {
            link.weapon_proficiency_action_bound(panel, ModelAction::Slot(slot));
        }
        Kind::Offer(choice) => {
            link.weapon_proficiency_action_bound(panel, ModelAction::Offer(choice));
        }
        Kind::Modify(level) => {
            link.weapon_proficiency_action_bound(panel, ModelAction::Modify(level));
        }
        Kind::Shape(intent) => {
            link.weapon_proficiency_action_bound(panel, ModelAction::Shape(intent));
        }
        Kind::Refresh | Kind::Weapon(_) if !d.choices.is_empty() => {
            d.feedback = "Apply or Reset the draft before changing weapons or refreshing.".into()
        }
        Kind::Refresh => {
            *d = Draft::default();
            link.weapon_proficiency_action_bound(panel, ModelAction::Refresh);
        }
        Kind::Weapon(row) => {
            *d = Draft::default();
            link.weapon_proficiency_action_bound(panel, ModelAction::Weapon(row));
        }
    }
}
fn send_next(link: &crate::play::PlayLink, d: &mut Draft, panel: &WeaponProficiencyPanel) {
    if let Some((&level, &perk)) = d.choices.first_key_value() {
        if link.weapon_proficiency_action_bound(panel, ModelAction::Perk(level, perk)) {
            d.waiting = Some((level, perk));
        } else {
            d.applying = false;
            d.close = None;
            d.feedback =
                "The server observation no longer permits this draft. Reset and review it again."
                    .into();
        }
    } else {
        d.applying = false;
        d.base = None;
        d.feedback = "Draft confirmed by the server.".into();
        if let Some(observed) = d.close.take() {
            link.close_weapon_proficiency(panel, observed.as_ref());
        }
    }
}
fn same_catalogue(
    base: &ProficiencyCatalogueEntry,
    current: &ProficiencyCatalogueEntry,
    waiting: bool,
) -> bool {
    let mut expected = base.clone();
    expected.experience = current.experience;
    if waiting {
        for (level, observed) in expected.levels.iter_mut().zip(&current.levels) {
            level.selected = observed.selected;
        }
    }
    expected == *current
}
pub(super) fn advance(
    owner: &HostOwner,
    state: &mut State,
    panel: Option<&WeaponProficiencyPanel>,
) {
    if state.key.generation != owner.generation() || panel.is_none() {
        state.draft = Draft::default();
        return;
    }
    let (Some(play), Some(panel)) = (&owner.play, panel) else {
        return;
    };
    let d = &mut state.draft;
    if play.view.gameplay_input_blocked(&play.link)
        || d.generation
            .is_some_and(|generation| generation != play.link.proficiency_draft_generation())
    {
        state.dirty |= !d.choices.is_empty() || d.applying || d.ask_close;
        *d = Draft::default();
        return;
    }
    if !d.applying {
        return;
    }
    if panel.pending {
        return;
    }
    if panel.recovery_guidance.is_some() && d.waiting.is_some() {
        d.applying = false;
        d.close = None;
        d.waiting = None;
        d.feedback.clear();
        state.dirty = true;
        return;
    }
    if d.base
        .as_ref()
        .zip(panel.weapon_entry())
        .is_none_or(|(base, current)| !same_catalogue(base, current, d.waiting.is_some()))
    {
        d.applying = false;
        d.close = None;
        d.waiting = None;
        d.feedback = "The weapon catalogue changed; remaining choices were not sent.".into();
        state.dirty = true;
        return;
    }
    state.dirty = true;
    if let Some((level, perk)) = d.waiting.take() {
        if panel
            .weapon_entry()
            .and_then(|e| e.levels.get(level))
            .and_then(|l| l.selected)
            .map(usize::from)
            != perk
        {
            d.applying = false;
            d.close = None;
            d.feedback =
                "The server did not confirm the draft; remaining choices were not sent.".into();
            return;
        }
        d.choices.remove(&level);
    }
    send_next(&play.link, d, panel);
}
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    widgets: &widgets::Widgets,
    key: Key,
    (dirty, ask_close, feedback): (bool, bool, String),
) {
    use oteryn_client_ui_bevy as source;
    let parent = widgets.content.unwrap_or(widgets.window);
    let label = commands
        .spawn(source::button_caption(feedback, skin.font.clone()))
        .id();
    commands.entity(parent).add_child(label);
    let actions = if ask_close {
        vec![
            (Kind::SaveClose, tr!("Save draft and close")),
            (Kind::DiscardClose, tr!("Discard draft and close")),
            (Kind::CancelClose, tr!("Keep editing")),
        ]
    } else if dirty {
        vec![
            (Kind::Apply, tr!("Apply draft")),
            (Kind::Reset, tr!("Reset draft")),
        ]
    } else {
        Vec::new()
    };
    for (kind, label) in actions {
        let e = commands
            .spawn((
                source::button(skin.buttons.clone(), 220.),
                Control { key, kind },
            ))
            .observe(super::activate)
            .id();
        let text = commands
            .spawn(source::button_caption(label, skin.font.clone()))
            .id();
        commands.entity(e).add_child(text);
        commands.entity(parent).add_child(e);
    }
}
