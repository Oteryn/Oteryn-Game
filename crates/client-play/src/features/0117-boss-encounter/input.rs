use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::boss_encounter::{BossEncounterPanel, Intent, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    /// Selects a tracked boss, reading the rest of the list until it is found.
    #[cfg(bevy_shell)]
    pub fn tracked_boss_open(&self, key: &str) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.boss_encounter;
        if !panel.selected {
            return false;
        }
        panel.tracker_target = Some(key.to_owned());
        if panel.find_target() || panel.pending {
            return true;
        }
        read_to_target(panel, &self.commands)
    }
    /// The boss the window turns to after a click in a tracker.
    #[cfg(bevy_shell)]
    pub fn boss_focus_take(&self) -> Option<String> {
        lock(&self.mailbox).boss_encounter.focus.take()
    }
    #[cfg(bevy_shell)]
    pub fn tracked_boss_continue(&self) {
        use oteryn_client_runtime::boss_difficulty::Reply;

        let mut guard = lock(&self.mailbox);
        let mailbox = &mut *guard;
        let panel = &mut mailbox.boss_encounter;
        if !panel.selected || panel.pending {
            return;
        }
        if panel.tracker_target.is_some() && !panel.find_target() {
            read_to_target(panel, &self.commands);
            return;
        }
        // Catalogue replies can select a boss after the click has finished.
        let key = &panel.fields[0];
        let difficulty = &mut mailbox.boss_difficulty;
        let room_name = difficulty.boss_key.strip_prefix("oteryn:boss.");
        let same_boss = key == &difficulty.boss_key
            || key
                .strip_prefix("oteryn:creature.")
                .is_some_and(|name| Some(name) == room_name);
        // Remember an automatic attempt until a fresh selection or refresh.
        let attempted = difficulty.browsing && same_boss;
        let settled = match &difficulty.reply {
            Some(Reply::Window {
                boss_key,
                boss_creature_key,
                ..
            }) => key == boss_key || key == boss_creature_key,
            Some(
                Reply::Closed { .. }
                | Reply::Refused {
                    context: Some(_), ..
                },
            ) => same_boss,
            _ => false,
        };
        if !attempted && !settled {
            request_pity(difficulty, &self.commands, key);
        }
    }
    #[cfg(bevy_shell)]
    pub fn bosstiary_difficulty_open(&self) {
        let mut guard = lock(&self.mailbox);
        let mailbox = &mut *guard;
        let difficulty = &mut mailbox.boss_difficulty;
        if !difficulty.selected {
            return;
        }
        let boss_key = boss_room_key(&mailbox.boss_encounter.fields[0]);
        if difficulty.boss_key != boss_key {
            if difficulty.pending {
                return;
            }
            *difficulty = oteryn_client_ui::boss_difficulty::BossDifficultyPanel {
                selected: difficulty.selected,
                pity_selected: difficulty.pity_selected,
                boss_key,
                ..Default::default()
            };
        }
        difficulty.open = true;
    }

    pub fn boss_encounter_edit(&self, field: usize, value: String) {
        let mut guard = lock(&self.mailbox);
        let mailbox = &mut *guard;
        let panel = &mut mailbox.boss_encounter;
        edit(panel, field, value);
        if field == 0 && panel.selected && !panel.pending {
            request_pity(
                &mut mailbox.boss_difficulty,
                &self.commands,
                &panel.fields[0],
            );
        }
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

    #[cfg(bevy_shell)]
    pub fn boss_encounter_page(&self, displayed: &BossEncounterPanel, intent: Intent) {
        let mut mailbox = lock(&self.mailbox);
        let live = &mailbox.boss_encounter;
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || !live.selected
            || live.pending
        {
            return;
        }
        let matches_page = match intent {
            Intent::Next => {
                cooldown_cursor(displayed).is_some_and(|shown| cooldown_cursor(live) == Some(shown))
            }
            Intent::RewardsNext => {
                let cursor = |panel: &BossEncounterPanel| {
                    let chest = panel.rewards.as_ref()?;
                    if chest.entries.len()
                        != oteryn_client_runtime::boss_encounter::REWARD_CHEST_PAGE_SIZE
                    {
                        return None;
                    }
                    chest.entries.last().map(|entry| entry.death)
                };
                cursor(displayed).is_some() && cursor(displayed) == cursor(live)
            }
            _ => false,
        };
        if matches_page {
            enqueue(&mut mailbox, &self.commands, intent);
        }
    }

    #[cfg(bevy_shell)]
    pub fn boss_cooldown_tracker_page(&self, displayed_cursor: &str) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.world_input_blocked()
            && !mailbox.scope_initialize
            && !mailbox.activity_reset_commands
            && mailbox.boss_encounter.cooldowns_open
            && cooldown_cursor(&mailbox.boss_encounter) == Some(displayed_cursor)
        {
            enqueue(&mut mailbox, &self.commands, Intent::Next);
        }
    }

    pub fn boss_encounter_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::boss_encounter::cooldowns_key(events) {
            let mut mailbox = lock(&self.mailbox);
            let panel = &mut mailbox.boss_encounter;
            panel.refresh_wished = panel.pending;
            enqueue(&mut mailbox, &self.commands, Intent::Refresh);
            mailbox.boss_encounter.cooldowns_open = true;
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

#[cfg(bevy_shell)]
pub(in crate::play) fn cooldown_cursor(panel: &BossEncounterPanel) -> Option<&str> {
    let page = panel.snapshot.as_ref()?;
    page.cooldown_next
        .as_deref()
        .into_iter()
        .chain(page.progress_next.as_deref())
        .min()
}

/// Sends the read the open tracker still waits for once the request before it was answered.
pub(in crate::play) fn cooldown_tick(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    let panel = &mut mailbox.boss_encounter;
    if !panel.pending && std::mem::take(&mut panel.refresh_wished) {
        enqueue(mailbox, commands, Intent::Refresh);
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

/// Asks for the next part of the boss list while a tracked boss is still missing from it.
#[cfg(bevy_shell)]
fn read_to_target(panel: &mut BossEncounterPanel, commands: &UnboundedSender<PlayCommand>) -> bool {
    let next = match &panel.catalogue {
        None => Intent::Catalogue,
        Some(page) if page.next.is_some() => Intent::CatalogueNext,
        Some(_) => {
            panel.tracker_target = None;
            panel.feedback = Some("Tracked boss is absent from the catalogue");
            return false;
        }
    };
    enqueue_panel(panel, commands, next);
    if panel.pending {
        panel.fields[0].clear();
    } else {
        panel.tracker_target = None;
    }
    panel.pending
}

// Catalogue rows identify the creature; Open expects the boss room key.
fn boss_room_key(key: &str) -> String {
    key.strip_prefix("oteryn:creature.")
        .map_or_else(|| key.to_owned(), |name| format!("oteryn:boss.{name}"))
}

fn request_pity(
    difficulty: &mut oteryn_client_ui::boss_difficulty::BossDifficultyPanel,
    commands: &UnboundedSender<PlayCommand>,
    key: &str,
) {
    use oteryn_client_runtime::boss_difficulty::boss_maximum;
    use oteryn_client_ui::boss_difficulty::Intent::Open;
    if difficulty.selected
        && difficulty.pity_selected
        && !difficulty.open
        && !difficulty.pending
        && (difficulty.context.is_none() || difficulty.browsing)
        && boss_maximum(key).is_some()
    {
        difficulty.boss_key = boss_room_key(key);
        send_difficulty(difficulty, commands, Open);
        difficulty.browsing = true;
    }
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
