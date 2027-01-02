//! The perks the player chose but did not apply yet. Apply sends them one fenced command at a
//! time, each after the server confirmed the one before.
use super::*;
use oteryn_client_runtime::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_BROWSE, ProficiencyCatalogueEntry,
};
use oteryn_client_runtime::weapon_proficiency_state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE;
use std::collections::BTreeMap;
#[derive(Default)]
pub struct Draft {
    choices: BTreeMap<usize, Option<usize>>,
    base: Option<ProficiencyCatalogueEntry>,
    waiting: Option<(usize, Option<usize>)>,
    generation: Option<(u64, u64)>,
    pub(super) applying: bool,
    // A pending Close can have been requested with no notice visible.
    close: Option<Option<RecoveryPresentation>>,
    pub feedback: String,
    /// The click made during the periodic progress read and the choices the player saw then.
    queued: Option<(Kind, WeaponProficiencyPanel)>,
}
impl Draft {
    /// Whether the player chose perks that are not saved.
    pub(super) fn unsaved(&self) -> bool {
        !self.choices.is_empty()
    }
    /// Gives the choices up and says why.
    fn abandon(&mut self, feedback: &str) {
        *self = Self {
            generation: self.generation,
            feedback: feedback.into(),
            ..Self::default()
        };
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
/// The catalogue is read again page by page, and the page of the chosen weapon is still to come.
pub(super) fn reading_weapon(panel: &WeaponProficiencyPanel) -> bool {
    panel.weapon != 0
        && panel.weapon_entry().is_none()
        && (panel.pending || panel.catalogue_next.is_some())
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
pub fn resume(owner: &mut HostOwner, state: &mut State, panel: Option<&WeaponProficiencyPanel>) {
    let blocked = owner.phase != Phase::Playing
        || owner.input_locked()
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
    let generation = link.proficiency_draft_generation();
    if state.draft.generation != Some(generation) {
        state.draft = Draft {
            generation: Some(generation),
            ..Draft::default()
        };
    }
    // What only chooses the shown rows and page never waits for the server.
    match kind {
        Kind::Filter(change) => {
            state.filters.change(change);
            state.top = true;
            state.dirty = true;
            return;
        }
        Kind::Page(page) => {
            state.page = page;
            state.dirty = true;
            let current = link.weapon_proficiency_panel();
            if page == Page::Shaping && current.shaping.is_none() && current.weapon != 0 {
                state.wanted = Some(current.weapon);
                switch(link, state);
            }
            return;
        }
        Kind::Weapon(row) => {
            let entry = panel
                .catalogue
                .as_ref()
                .and_then(|page| page.entries.get(row));
            if let Some(entry) = entry.filter(|entry| entry.definition != 0) {
                // As in OTClient, another weapon drops the choices without a question.
                if !state.draft.applying && entry.definition != panel.weapon {
                    state.draft.abandon("");
                }
                state.wanted = Some(entry.definition);
                switch(link, state);
            }
            state.dirty = true;
            return;
        }
        _ => {}
    }
    let recovery_control = matches!(kind, Kind::AcknowledgeNotice | Kind::LogoutToReconnect);
    let d = &mut state.draft;
    // Ok saves what is not saved yet and closes.
    let kind = match kind {
        Kind::Ok if d.unsaved() && !d.applying => Kind::SaveClose,
        Kind::Ok => Kind::Close,
        kind => kind,
    };
    if d.applying && !recovery_control {
        if matches!(kind, Kind::Close) {
            d.close.get_or_insert_with(|| state.recovery_notice.clone());
            d.feedback = tr!("Waiting for the server").into();
            state.dirty = true;
        }
        return;
    }
    // Saving at the close records the intent against the displayed choices; advance rechecks
    // the catalogue before sending, even if the refresh reply has already arrived.
    let save_after_refresh = panel.pending && matches!(kind, Kind::SaveClose);
    if !recovery_control {
        let current = link.weapon_proficiency_panel();
        let refused = (!save_after_refresh && current != *panel)
            || (panel.pending
                && !matches!(kind, Kind::Close | Kind::SaveClose | Kind::DiscardClose));
        // The last click counts.
        d.queued = (refused && only_polled(panel, &current)).then(|| (kind, choices(panel)));
        if refused {
            return;
        }
    }
    state.dirty = true;
    match kind {
        // Handled above.
        Kind::Filter(_) | Kind::Page(_) | Kind::Weapon(_) | Kind::Ok => {}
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
            // A second click takes the choice back; a saved perk itself only yields to another.
            if entry.levels[level].selected.map(usize::from) == Some(perk)
                || d.choices.get(&level) == Some(&Some(perk))
            {
                d.choices.remove(&level);
            } else if shaping::shapes(panel, level) {
                d.feedback = shaped(level);
                return;
            } else {
                d.choices.insert(level, Some(perk));
            }
            if d.choices.is_empty() {
                d.base = None;
            } else {
                d.base.get_or_insert_with(|| entry.clone());
            }
            d.feedback.clear();
        }
        Kind::Reset => {
            let Some(entry) = panel
                .weapon_entry()
                .filter(|_| panel.selected && !panel.mutation_uncertain)
            else {
                return;
            };
            let choices: BTreeMap<_, _> = entry
                .levels
                .iter()
                .enumerate()
                .filter_map(|(level, data)| data.selected.map(|_| (level, None)))
                .collect();
            if let Some(level) = refused_level(panel, &choices) {
                d.feedback = shaped(level);
                return;
            }
            d.abandon("");
            d.choices = choices;
            if d.unsaved() {
                d.base = Some(entry.clone());
                d.applying = true;
                send_next(link, d, panel);
            }
        }
        Kind::Apply | Kind::SaveClose if !d.unsaved() => {}
        Kind::Apply | Kind::SaveClose => {
            // New experience, as the progress read brings it, does not change the build.
            let reading = reading_weapon(panel);
            if !reading
                && d.base
                    .as_ref()
                    .zip(panel.weapon_entry())
                    .is_none_or(|(base, current)| !same_catalogue(base, current, false))
            {
                d.abandon(tr!(
                    "The weapon changed on the server. Choose the perks again."
                ));
                return;
            }
            if let Some(level) = refused_level(panel, &d.choices) {
                d.feedback = shaped(level);
                return;
            }
            d.applying = true;
            d.close = matches!(kind, Kind::SaveClose).then(|| state.recovery_notice.clone());
            if panel.pending || reading {
                d.feedback = tr!("Waiting for the server").into();
            } else {
                send_next(link, d, panel);
            }
        }
        Kind::Close if d.unsaved() => state.ask = Some(Question::Save),
        Kind::DiscardClose | Kind::Close => {
            *d = Draft::default();
            link.close_weapon_proficiency(panel, state.recovery_notice.as_ref());
        }
        Kind::Modify(_) | Kind::Shape(_) if d.unsaved() => {
            d.feedback = tr!("Apply your perks before you shape a slot.").into();
        }
        Kind::Slot(slot) => {
            d.feedback.clear();
            link.weapon_proficiency_action_bound(panel, ModelAction::Slot(slot));
        }
        Kind::Offer(choice) => {
            d.feedback.clear();
            link.weapon_proficiency_action_bound(panel, ModelAction::Offer(choice));
        }
        Kind::Modify(level) => {
            d.feedback.clear();
            link.weapon_proficiency_action_bound(panel, ModelAction::Modify(level));
        }
        Kind::Shape(Intent::Clear) => {
            state.ask = shaping::clearing(panel).map(Question::Clear);
        }
        Kind::Shape(Intent::ConfirmClear) => {
            d.feedback.clear();
            // The dust is spent only on the slot the question was about.
            if state.confirmed.take() == shaping::clearing(panel)
                && link.weapon_proficiency_action_bound(panel, ModelAction::Shape(Intent::Clear))
            {
                link.weapon_proficiency_action_bound(
                    &link.weapon_proficiency_panel(),
                    ModelAction::Shape(Intent::ConfirmClear),
                );
            } else {
                d.feedback = tr!("The slot changed on the server. It was not cleared.").into();
            }
        }
        Kind::Shape(intent) => {
            d.feedback.clear();
            link.weapon_proficiency_action_bound(panel, ModelAction::Shape(intent));
        }
        Kind::Refresh => {
            d.feedback.clear();
            link.weapon_proficiency_action_bound(panel, ModelAction::Refresh);
        }
    }
}
/// The first level the server would refuse. Nothing is sent then: the levels are saved one by
/// one, and the ones before it would be gone.
fn refused_level(
    panel: &WeaponProficiencyPanel,
    choices: &BTreeMap<usize, Option<usize>>,
) -> Option<usize> {
    choices
        .keys()
        .copied()
        .find(|&level| shaping::shapes(panel, level))
}
fn shaped(level: usize) -> String {
    lfmt!(
        "A slot shapes level {}. Clear the slot before you change this perk.",
        level + 1
    )
}
/// Shows the wanted weapon as soon as no answer is on its way. Returns whether the panel changed.
pub(super) fn switch(link: &crate::play::PlayLink, state: &mut State) -> bool {
    let Some(wanted) = state.wanted.filter(|_| !state.draft.applying) else {
        return false;
    };
    let panel = link.weapon_proficiency_panel();
    let row = panel.catalogue.as_ref().and_then(|page| {
        page.entries
            .iter()
            .position(|entry| entry.definition == wanted)
    });
    // The read of this weapon can already be on its way: a refusal of it is not asked again.
    let asked = panel.pending && panel.command_kind == COMMAND_TYPE_WEAPON_PROFICIENCY_STATE;
    let here =
        panel.weapon == wanted && (panel.shaping.is_some() || !panel.state_selected || asked);
    if panel.pending && !here {
        return false;
    }
    state.wanted = None;
    let Some(row) = row.filter(|_| !here) else {
        return false;
    };
    if panel.weapon != wanted {
        state.draft.abandon("");
    }
    link.weapon_proficiency_action_bound(&panel, ModelAction::Weapon(row))
}
fn send_next(link: &crate::play::PlayLink, d: &mut Draft, panel: &WeaponProficiencyPanel) {
    if let Some((&level, &perk)) = d.choices.first_key_value() {
        if link.weapon_proficiency_action_bound(panel, ModelAction::Perk(level, perk)) {
            d.waiting = Some((level, perk));
        } else {
            d.abandon(tr!(
                "The server no longer allows these perks. Choose them again."
            ));
        }
    } else {
        d.applying = false;
        d.base = None;
        d.feedback = oteryn_client_ui::localization::tr(SAVED).into();
        if let Some(observed) = d.close.take() {
            link.close_weapon_proficiency(panel, observed.as_ref());
        }
    }
}
pub const SAVED: &str = "The server saved your perks.";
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
    if state.generation != owner.generation() || panel.is_none() {
        state.draft = Draft::default();
        return;
    }
    let (Some(play), Some(panel)) = (&owner.play, panel) else {
        return;
    };
    let d = &mut state.draft;
    if d.generation
        .is_some_and(|generation| generation != play.link.proficiency_draft_generation())
    {
        state.dirty |= d.unsaved() || d.applying;
        *d = Draft::default();
        return;
    }
    // A dialog of the server holds the choices back and does not throw them away.
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    if !d.applying || panel.pending || reading_weapon(panel) {
        return;
    }
    state.dirty = true;
    if panel.recovery_guidance.is_some() && d.waiting.is_some() {
        d.abandon("");
        return;
    }
    if d.base
        .as_ref()
        .zip(panel.weapon_entry())
        .is_none_or(|(base, current)| !same_catalogue(base, current, d.waiting.is_some()))
    {
        d.abandon(tr!(
            "The weapon changed on the server. The other perks were not sent."
        ));
        return;
    }
    if let Some((level, perk)) = d.waiting.take() {
        if panel
            .weapon_entry()
            .and_then(|e| e.levels.get(level))
            .and_then(|l| l.selected)
            .map(usize::from)
            != perk
        {
            d.abandon(tr!(
                "The server did not save the perk. The other perks were not sent."
            ));
            return;
        }
        d.choices.remove(&level);
    }
    send_next(&play.link, d, panel);
}
