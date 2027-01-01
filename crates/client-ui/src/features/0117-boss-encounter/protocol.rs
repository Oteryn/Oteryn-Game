use super::BossEncounterPanel;
use oteryn_client_runtime::{
    boss_encounter,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Catalogue,
    CatalogueNext,
    CataloguePrevious,
    CatalogueRefresh,
    Refresh,
    Next,
    Enter,
    Defeated,
    Timeout,
    HazardQuery,
    HazardSelect,
    HazardLower,
    HazardRaise,
    SlotsDetailed,
    SlotEquipSelected,
    SlotRemoveSelected,
    SlotsQuery,
    SlotEquip,
    SlotRemove,
    Rewards,
    RewardsNext,
}
pub fn request(panel: &mut BossEncounterPanel, intent: Intent) -> Option<FeatureCommand> {
    if !panel.selected {
        panel.feedback = Some(tr!("Boss encounter status is unavailable in this session"));
        return None;
    }
    if panel.pending {
        return None;
    }
    if matches!(
        intent,
        Intent::SlotsDetailed | Intent::SlotEquipSelected | Intent::SlotRemoveSelected
    ) {
        let request = match super::slots::request(panel, intent) {
            Ok(r) => r,
            Err(message) => {
                panel.feedback = Some(message);
                return None;
            }
        };
        let payload = request.encode_for_panel()?;
        panel.pending = true;
        panel.pending_kind = boss_encounter::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS;
        panel.pending_catalogue = None;
        panel.feedback = None;
        return Some(FeatureCommand {
            capability: 117,
            kind: panel.pending_kind,
            payload,
        });
    }
    if matches!(
        intent,
        Intent::Catalogue
            | Intent::CatalogueNext
            | Intent::CataloguePrevious
            | Intent::CatalogueRefresh
    ) {
        let mut query = boss_encounter::catalogue::Query {
            after: 0,
            category: panel.browser_category.server_filter(),
            search: panel.browser_search.trim().into(),
        };
        if matches!(
            intent,
            Intent::CatalogueNext | Intent::CataloguePrevious | Intent::CatalogueRefresh
        ) && let Some(previous) = panel.catalogue_query.as_ref()
            && previous.category == query.category
            && previous.search == query.search
        {
            query.after = if intent == Intent::CatalogueNext {
                panel.catalogue.as_ref()?.next?
            } else if intent == Intent::CataloguePrevious {
                *panel.catalogue_history.last()?
            } else {
                previous.after
            };
        }
        let Some(payload) = query.encode() else {
            panel.feedback = Some("Search must fit 48 UTF-8 bytes");
            return None;
        };
        panel.pending = true;
        panel.pending_kind = boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS;
        panel.pending_catalogue = Some(query);
        panel.feedback = None;
        return Some(FeatureCommand {
            capability: 117,
            kind: 133,
            payload,
        });
    }
    panel.pending_catalogue = None;
    if matches!(intent, Intent::Enter | Intent::Defeated | Intent::Timeout) {
        let key = boss_encounter::soul_war_room_key(&panel.fields[0])
            .or_else(|| super::catalogue_view::cooldown_key(panel, &panel.fields[0]))
            .unwrap_or(&panel.fields[0]);
        let Ok(payload) = boss_encounter::encode_boss_key(key) else {
            panel.feedback = Some(tr!("Enter a valid boss key"));
            return None;
        };
        let kind = match intent {
            Intent::Enter => boss_encounter::COMMAND_TYPE_BOSS_LEVER,
            Intent::Defeated => boss_encounter::COMMAND_TYPE_BOSS_DEFEATED,
            Intent::Timeout => boss_encounter::COMMAND_TYPE_BOSS_TIMEOUT,
            _ => return None,
        };
        panel.pending = true;
        panel.pending_kind = kind;
        panel.feedback = None;
        return Some(FeatureCommand {
            capability: boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            kind,
            payload,
        });
    }
    if !matches!(intent, Intent::Refresh | Intent::Next) {
        let Some(command) = super::auxiliary::command(panel, intent) else {
            panel.feedback = Some(tr!("Enter valid boss, slot (1-2), or hazard level (1-12)"));
            return None;
        };
        panel.pending = true;
        panel.pending_kind = command.kind;
        panel.feedback = None;
        return Some(command);
    }
    let after = match intent {
        Intent::Refresh => "",
        Intent::Next => {
            let page = panel.snapshot.as_ref()?;
            match (&page.cooldown_next, &page.progress_next) {
                (Some(a), Some(b)) => a.min(b).as_str(),
                (Some(a), None) | (None, Some(a)) => a.as_str(),
                (None, None) => return None,
            }
        }
        _ => return None,
    };
    let command = boss_encounter::query_taints(after)?;
    panel.pending = true;
    panel.pending_kind = command.kind;
    panel.feedback = None;
    Some(command)
}
pub fn apply_result(panel: &mut BossEncounterPanel, result: &GatedCommandResult) -> bool {
    panel.pending = false;
    if let Some(query) = panel.pending_catalogue.take() {
        let target = panel.tracker_target.take();
        if !matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            panel.feedback = Some("The server refused the boss catalogue query");
            return false;
        }
        let Some(page) = boss_encounter::catalogue::Page::decode(&result.payload) else {
            panel.feedback = Some("Invalid boss catalogue reply");
            return false;
        };
        if page.next.is_some_and(|next| next <= query.after)
            || page.entries.iter().any(|e| {
                query.category != 0 && e.category != query.category
                    || !e.name.to_lowercase().contains(&query.search.to_lowercase())
            })
        {
            panel.feedback = Some("Mismatched boss catalogue reply");
            return false;
        }
        if !page.entries.iter().any(|e| e.key == panel.fields[0]) {
            panel.fields[0] = page
                .entries
                .first()
                .map_or_else(String::new, |e| e.key.clone());
        }
        for entry in &page.entries {
            if panel.boss_names.len() >= 1024 && !panel.boss_names.contains_key(&entry.key) {
                panel.boss_names.clear();
            }
            panel
                .boss_names
                .insert(entry.key.clone(), entry.name.clone());
        }
        if query.after == 0 {
            panel.catalogue_history.clear();
        } else if panel.catalogue_history.last() == Some(&query.after) {
            panel.catalogue_history.pop();
        } else if let Some(previous) = &panel.catalogue_query
            && previous.category == query.category
            && previous.search == query.search
            && previous.after < query.after
        {
            panel.catalogue_history.push(previous.after);
        }
        if panel.catalogue_query.as_ref() != Some(&query) {
            panel.filtered_selection = None;
        }
        panel.catalogue = Some(page);
        panel.catalogue_query = Some(query);
        if !super::catalogue_cards(panel)
            .iter()
            .any(|e| e.key == panel.fields[0])
        {
            panel.fields[0] = super::catalogue_cards(panel)
                .first()
                .map(|e| e.key.clone())
                .unwrap_or_default();
        }
        panel.feedback = None;
        if let Some(key) = target {
            if let Some(entry) = panel
                .catalogue
                .iter()
                .flat_map(|page| &page.entries)
                .find(|entry| super::catalogue_view::matches_boss_key(&entry.key, &key))
            {
                panel.fields[0].clone_from(&entry.key);
            } else if panel
                .catalogue
                .as_ref()
                .is_some_and(|page| page.next.is_some())
            {
                panel.fields[0].clear();
                panel.tracker_target = Some(key);
            } else {
                panel.fields[0].clear();
                panel.feedback = Some("Tracked boss is absent from the catalogue");
            }
        }
        return true;
    }
    if matches!(
        panel.pending_kind,
        boss_encounter::COMMAND_TYPE_BOSS_LEVER
            | boss_encounter::COMMAND_TYPE_BOSS_DEFEATED
            | boss_encounter::COMMAND_TYPE_BOSS_TIMEOUT
    ) {
        let accepted = matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        );
        if !accepted && result.status != CommandStatus::Rejected {
            panel.feedback = Some(tr!("The server refused the boss request"));
            return false;
        }
        if !accepted && result.payload == boss_encounter::COMMAND_BUSY_REFUSAL {
            panel.feedback = Some(tr!("Arena busy; retry"));
            return true;
        }
        if !accepted && result.payload.is_empty() {
            panel.feedback = Some(tr!("The server refused the boss request"));
            return false;
        }
        let Ok(reply) = boss_encounter::decode_boss_activity_reply(&result.payload) else {
            panel.feedback = Some(tr!("The server returned invalid boss activity data"));
            return false;
        };
        match reply {
            boss_encounter::BossActivityReply::Accepted {
                deadline_unix_ms, ..
            } if accepted => {
                panel.summary = match deadline_unix_ms {
                    Some(deadline) => lfmt!(
                        "Boss entry accepted. Deadline: {deadline}",
                        deadline = deadline
                    ),
                    None => tr!("Boss return accepted").into(),
                };
                panel.feedback = None;
            }
            boss_encounter::BossActivityReply::Refused(reason) if !accepted => {
                panel.summary = activity_refusal(panel.pending_kind, reason).into();
                panel.feedback = Some(
                    if reason == boss_encounter::BossActivityRefusal::ContentUnavailable {
                        tr!("Arena content unavailable")
                    } else {
                        "The server refused the boss request"
                    },
                );
            }
            _ => {
                panel.feedback = Some("The server returned invalid boss activity data");
                return false;
            }
        }
        return true;
    }
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = Some(
            if panel.pending_kind == boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN {
                tr!("The server refused the boss reward chest request.")
            } else {
                tr!("The server refused the boss status query")
            },
        );
        return false;
    }
    if panel.pending_kind != boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS {
        let Some(summary) = super::auxiliary::summary(panel, &result.payload) else {
            panel.feedback = Some(
                if panel.pending_kind == boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN {
                    tr!("The server returned invalid boss reward chest data.")
                } else {
                    tr!("The server returned invalid boss data")
                },
            );
            return false;
        };
        panel.summary = summary;
        panel.feedback = None;
        return true;
    }
    let Some(snapshot) = boss_encounter::decode(&result.payload) else {
        panel.feedback = Some(tr!("The server returned invalid boss status"));
        return false;
    };
    if let Some(page) = &mut panel.catalogue {
        page.points = snapshot.points;
        for entry in &mut page.entries {
            if let Some((_, kills)) = snapshot.progress.iter().find(|(key, _)| key == &entry.key) {
                entry.kills = *kills;
            }
        }
    }
    panel.snapshot = Some(snapshot);
    panel.cooldown_received_at = Some(std::time::Instant::now());
    panel.feedback = None;
    true
}

fn activity_refusal(kind: u32, reason: boss_encounter::BossActivityRefusal) -> &'static str {
    use boss_encounter::{
        BossActivityRefusal::*, COMMAND_TYPE_BOSS_DEFEATED, COMMAND_TYPE_BOSS_TIMEOUT,
    };
    match reason {
        InvalidInput => tr!("The boss request contains an invalid selection."),
        AuthorityRejected if kind == COMMAND_TYPE_BOSS_DEFEATED => {
            tr!("The server could not confirm this boss's defeat.")
        }
        AuthorityRejected if kind == COMMAND_TYPE_BOSS_TIMEOUT => {
            tr!("The server could not authorize a return from this timed boss encounter.")
        }
        AuthorityRejected => tr!("Your character cannot enter this boss room from here."),
        NoCapacity => tr!("There is no space available in the boss room."),
        ContentUnavailable => tr!("This boss room is currently unavailable."),
        ContentChanged => tr!("The boss room has changed. Refresh the Bosstiary and try again."),
        ReplayConflict => tr!("This request conflicts with an earlier boss request."),
        NotDue if kind == COMMAND_TYPE_BOSS_DEFEATED => {
            tr!("The boss defeat has not been recorded or the exit is still locked.")
        }
        NotDue if kind == COMMAND_TYPE_BOSS_TIMEOUT => {
            tr!(
                "The boss encounter deadline has not elapsed yet or the encounter has already ended."
            )
        }
        NotDue => tr!("The boss encounter is not ready yet."),
        AlreadyReturned => tr!("You have already returned from this boss encounter."),
        OwnerStillCurrent => tr!("The encounter is still active."),
        PartyCount => tr!("The party does not meet this encounter's size requirement."),
        Position => tr!("A party member is not on a required entry tile."),
        Level => tr!("A party member does not meet the level requirement."),
        Cooldown => tr!("A party member is still on cooldown for this boss."),
    }
}
