use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::boss_encounter::{BossCategory, BossEncounterPanel, Intent, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn tracked_boss_open(&self, key: &str) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.boss_encounter;
        if !panel.selected || panel.pending {
            return false;
        }
        let mut candidate = panel.clone();
        candidate.hidden_stages = 0;
        candidate.hidden_rarities = 0;
        let known = panel
            .boss_names
            .get(key)
            .filter(|name| name.len() <= 48)
            .cloned()
            .unwrap_or_default();
        browse(&mut candidate, &known, BossCategory::All, false);
        enqueue_panel(&mut candidate, &self.commands, Intent::Catalogue);
        if !candidate.pending {
            panel.feedback = candidate.feedback;
            panel.tracker_target = None;
            return false;
        }
        candidate.tracker_target = Some(key.to_owned());
        *panel = candidate;
        true
    }
    #[cfg(bevy_shell)]
    pub(crate) fn tracked_boss_continue(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.boss_encounter;
        if panel.tracker_target.is_some() && !panel.pending {
            enqueue_panel(panel, &self.commands, Intent::CatalogueNext);
            if !panel.pending {
                panel.tracker_target = None;
            }
        }
    }
    #[cfg(bevy_shell)]
    pub(crate) fn bosstiary_select_boss(&self, previous: bool) {
        use oteryn_client_runtime::boss_difficulty::boss_maximum;
        use oteryn_client_ui::boss_difficulty::Intent::Open;

        let mut mailbox = lock(&self.mailbox);
        let mailbox = &mut *mailbox;
        let panel = &mut mailbox.boss_encounter;
        let difficulty = &mut mailbox.boss_difficulty;
        let request_pity = difficulty.selected && difficulty.pity_selected;
        if !panel.selected || panel.pending {
            return;
        }
        let search = panel.browser_search.clone();
        browse(panel, &search, panel.browser_category, previous);

        let key = &panel.fields[0];
        if request_pity
            && !difficulty.open
            && !difficulty.pending
            && (difficulty.context.is_none() || difficulty.browsing)
            && boss_maximum(key).is_some()
        {
            // Catalogue rows identify the creature; Open expects the boss room key.
            difficulty.boss_key = key
                .strip_prefix("oteryn:creature.")
                .map_or_else(|| key.clone(), |name| format!("oteryn:boss.{name}"));
            send_difficulty(difficulty, &self.commands, Open);
            difficulty.browsing = difficulty.pending;
        }
    }

    pub fn boss_encounter_browse(&self, search: &str, category: BossCategory, previous: bool) {
        browse(
            &mut lock(&self.mailbox).boss_encounter,
            search,
            category,
            previous,
        );
    }

    pub fn boss_visibility_toggle(&self, rarity: bool, bit: u8) {
        let panel = &mut lock(&self.mailbox).boss_encounter;
        if panel.pending || !panel.selected || bit > 4 {
            return;
        }
        if rarity {
            panel.hidden_rarities ^= 1 << bit;
        } else {
            panel.hidden_stages ^= 1 << bit;
        }
        if !oteryn_client_ui::boss_encounter::catalogue_cards(panel)
            .iter()
            .any(|e| e.key == panel.fields[0])
        {
            panel.select_boss(false);
        }
    }
    pub fn boss_slot_select_boss(&self, previous: bool) {
        lock(&self.mailbox)
            .boss_encounter
            .select_slot_boss(previous);
    }
    pub fn boss_slot_select_slot(&self) {
        lock(&self.mailbox).boss_encounter.select_slot();
    }

    pub fn boss_encounter_edit(&self, field: usize, value: String) {
        edit(&mut lock(&self.mailbox).boss_encounter, field, value);
    }
    pub fn boss_encounter_difficulty_request(
        &self,
        intent: oteryn_client_ui::boss_difficulty::Intent,
        difficulty: u16,
    ) {
        enqueue_difficulty(&mut lock(&self.mailbox), &self.commands, intent, difficulty);
    }
    pub fn boss_encounter_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn boss_encounter_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::boss_encounter::cooldowns_key(events) {
            self.boss_encounter_request(Intent::Refresh);
            lock(&self.mailbox).boss_encounter.cooldowns_open = true;
            return true;
        }
        if !oteryn_client_ui::boss_encounter::open_key(events) {
            return false;
        }
        self.boss_encounter_request(Intent::Refresh);
        lock(&self.mailbox).boss_encounter.open = true;
        true
    }
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    enqueue_panel(&mut mailbox.boss_encounter, commands, intent);
}

fn enqueue_panel(
    panel: &mut BossEncounterPanel,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if panel
        .fields
        .iter()
        .any(|value| !oteryn_client_ui::modal_dialogs::TextEditor::accepts(value, 512))
        || !oteryn_client_ui::modal_dialogs::TextEditor::accepts(&panel.browser_search, 512)
    {
        panel.feedback = Some("A form field exceeds its UTF-8 byte limit or contains invalid text");
        return;
    }
    if intent == Intent::CatalogueNext
        && panel.catalogue_query.as_ref().is_none_or(|query| {
            query.search != panel.browser_search.trim()
                || query.category != panel.browser_category.server_filter()
        })
    {
        panel.feedback = Some("Browse again after changing boss catalogue filters");
        return;
    }
    if let Some(command) = request(panel, intent)
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        panel.pending = false;
        panel.feedback = Some(tr!("The session has ended"));
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::boss_encounter::BossEncounterPanel,
    field: usize,
    value: String,
) {
    // Keep invalid input for whole-form validation instead of reusing a stale value.
    if !panel.pending
        && let Some(slot) = panel.fields.get_mut(field)
    {
        *slot = value;
    }
}

pub(in crate::play) fn browse(
    panel: &mut BossEncounterPanel,
    search: &str,
    category: BossCategory,
    previous: bool,
) {
    if !panel.selected || panel.pending || search.len() > 512 || search.contains('\0') {
        return;
    }
    panel.tracker_target = None;
    panel.boss_search = search.to_owned();
    panel.browser_search = search.to_owned();
    panel.browser_category = category;
    panel.select_boss(previous);
}

/// The integrated Archfoe controls use the same server context as the standalone window.
pub(in crate::play) fn enqueue_difficulty(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: oteryn_client_ui::boss_difficulty::Intent,
    difficulty: u16,
) {
    let Some(oteryn_client_runtime::boss_difficulty::Reply::Window {
        boss_key,
        boss_creature_key,
        ..
    }) = &mailbox.boss_difficulty.reply
    else {
        return;
    };
    if mailbox.boss_encounter.fields[0] != *boss_key
        && mailbox.boss_encounter.fields[0] != *boss_creature_key
    {
        return;
    }
    if matches!(
        intent,
        oteryn_client_ui::boss_difficulty::Intent::Preview
            | oteryn_client_ui::boss_difficulty::Intent::Start
    ) && !crate::play::feature_0225_boss_difficulty::view::native::difficulty_levels(
        mailbox.boss_difficulty.reply.as_ref(),
    )
    .contains(&difficulty)
    {
        return;
    }
    mailbox.boss_difficulty.difficulty = difficulty;
    send_difficulty(&mut mailbox.boss_difficulty, commands, intent);
}

fn send_difficulty(
    panel: &mut oteryn_client_ui::boss_difficulty::BossDifficultyPanel,
    commands: &UnboundedSender<PlayCommand>,
    intent: oteryn_client_ui::boss_difficulty::Intent,
) {
    if let Some(command) = oteryn_client_ui::boss_difficulty::request(panel, intent)
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        panel.pending = false;
        panel.feedback = Some(tr!("The session has ended"));
    }
}
