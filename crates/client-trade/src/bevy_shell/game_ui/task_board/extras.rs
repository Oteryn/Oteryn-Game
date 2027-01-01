//! Preference and Soulseal controls reuse the retained Task Board and fight owners.
use super::*;
use crate::bevy_shell::ui::sheet;
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Preferred(u8, String),
    Unwanted(u8, String),
    Unlock,
    /// Takes the reward of the finished bounty.
    Claim,
    Fight(u16),
    Page(u16),
}
/// One of the choices that stand in columns; without an action it waits.
fn choice(rows: &mut Vec<Entry>, text: impl Into<String>, action: Option<Kind>) {
    place(rows, Place::Choice, text, action);
    if let Some(row) = rows.last_mut() {
        row.button = true;
    }
}
pub fn entries(panel: &TaskBoardPanel, tab: Tab) -> Vec<Entry> {
    filtered(panel, tab, "", None, 0)
}
pub(super) fn category_label(category: Option<u8>) -> &'static str {
    category
        .and_then(|c| {
            [
                "Harmless",
                "Trivial",
                "Easy",
                "Medium",
                "Hard",
                "Challenging",
            ]
            .get(usize::from(c))
            .copied()
        })
        .unwrap_or("All categories")
}
fn matches_fight(
    fight: &model::task_board::soulpit::Fight,
    search: &str,
    category: Option<u8>,
) -> bool {
    fight.name.to_lowercase().contains(search) && category.is_none_or(|c| c == fight.stars)
}

pub(super) fn restart_filter(
    link: &crate::play::PlayLink,
    panel: &TaskBoardPanel,
    state: &mut State,
) {
    if state.tab == Tab::Soulseals && state.fight_cursor != 0 {
        if panel.fights.pending.is_some() {
            state.restart_fights = true;
            return;
        }
        state.fight_cursor = 0;
        link.soulseal_catalogue_request(0);
    }
}

/// Reads the fights from the first page. The cursor follows the page that is shown, so while
/// another page is on its way the first one is asked for after it.
pub(super) fn reload_fights(
    link: &crate::play::PlayLink,
    panel: &TaskBoardPanel,
    state: &mut State,
) {
    use model::task_board::soulpit::Request;
    match panel.fights.pending {
        Some(Request::Catalogue { after: 0 }) => state.fight_cursor = 0,
        Some(Request::Catalogue { .. }) => state.restart_fights = true,
        // The answer to the entry stays readable; the link says that it is awaited.
        Some(Request::Enter { .. }) => link.soulseal_catalogue_request(0),
        None => {
            state.fight_cursor = 0;
            link.soulseal_catalogue_request(0);
        }
    }
}

pub(super) fn next_matching_page(
    link: &crate::play::PlayLink,
    panel: &TaskBoardPanel,
    state: &mut State,
) {
    if panel.fights.pending.is_some() {
        return;
    }
    if state.restart_fights {
        state.restart_fights = false;
        state.fight_cursor = 0;
        link.soulseal_catalogue_request(0);
        return;
    }
    if state.search.trim().is_empty() && state.category.is_none() {
        return;
    }
    let Some(reply) = &panel.fights.reply else {
        return;
    };
    let Some(after) = reply.next.filter(|next| *next > state.fight_cursor) else {
        return;
    };
    let search = state.search.trim().to_lowercase();
    if !reply
        .entries
        .iter()
        .any(|f| matches_fight(f, &search, state.category))
    {
        state.fight_cursor = after;
        link.soulseal_catalogue_request(after);
    }
}

/// The key of the creature with this name, as the server spells it.
fn named_creature(name: &str) -> Option<String> {
    let words: Vec<_> = name
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    (!words.is_empty()).then(|| format!("oteryn:creature.{}", words.join("_")))
}

pub(super) fn filtered(
    panel: &TaskBoardPanel,
    tab: Tab,
    search: &str,
    category: Option<u8>,
    shown: u8,
) -> Vec<Entry> {
    let search = search.trim().to_lowercase();
    let mut rows = Vec::new();
    if tab == Tab::Soulseals {
        // A question on its way does not move the fights that are already listed.
        let waiting = crate::bevy_shell::game_ui::shared::says_waiting(&panel.fights.feedback);
        if !waiting || panel.fights.reply.is_none() {
            entry(&mut rows, &panel.fights.feedback, None);
        }
        let Some(reply) = &panel.fights.reply else {
            entry(&mut rows, tr!("Refresh to load Soulseal fights"), None);
            return rows;
        };
        entry(
            &mut rows,
            lfmt!(
                "Soulseals: {}",
                reply
                    .balance
                    .map_or_else(|| tr!("unavailable").into(), |v| v.to_string())
            ),
            None,
        );
        mark(&mut rows, Mark::after(pictures::SOULSEALS));
        for fight in reply
            .entries
            .iter()
            .filter(|f| matches_fight(f, &search, category))
        {
            choice(
                &mut rows,
                lfmt!(
                    "{} · {} stars · {} Soulseals",
                    fight.name,
                    fight.stars,
                    fight.cost
                ),
                (panel.fights.pending.is_none()
                    && reply.balance.is_some_and(|b| b >= u64::from(fight.cost)))
                .then_some(Kind::Extra(Action::Fight(fight.race))),
            );
        }
        if let Some(after) = reply.next {
            choice(
                &mut rows,
                tr!("Next fights"),
                (panel.fights.pending.is_none()).then_some(Kind::Extra(Action::Page(after))),
            );
        }
        return rows;
    }
    let Some(reply) = &panel.weekly else {
        entry(&mut rows, tr!("Refresh to load preferences"), None);
        return rows;
    };
    entry(
        &mut rows,
        lfmt!("Bounty points: {}", reply.bounty_points),
        None,
    );
    mark(&mut rows, Mark::after(pictures::BOUNTY_POINTS));
    let choices = model::creature_choices(panel);
    for (i, list) in reply.bounty.lists.iter().enumerate() {
        let Ok(slot) = u8::try_from(i) else {
            continue;
        };
        if !list.unlocked {
            let cost = i as u64 * 300;
            entry(
                &mut rows,
                lfmt!("Unlock list {} · {} bounty points", i + 1, cost),
                (reply.bounty_points >= cost).then_some(Kind::Extra(Action::Unlock)),
            );
            break;
        }
        entry(
            &mut rows,
            lfmt!(
                "List {}: preferred {} · unwanted {}",
                i + 1,
                model::creature_name(&list.preferred),
                model::creature_name(&list.unwanted)
            ),
            (slot != shown).then_some(Kind::List(slot)),
        );
        if slot != shown {
            continue;
        }
        for race in choices.iter().filter(|key| {
            key.is_empty() || model::creature_name(key).to_lowercase().contains(&search)
        }) {
            let label = if race.is_empty() {
                tr!("Clear (10 bounty points)").into()
            } else {
                model::creature_name(race)
            };
            if race != &list.preferred {
                choice(
                    &mut rows,
                    lfmt!("Preferred: {}", label),
                    Some(Kind::Extra(Action::Preferred(slot, race.clone()))),
                );
            }
            if race != &list.unwanted {
                choice(
                    &mut rows,
                    lfmt!("Unwanted: {}", label),
                    Some(Kind::Extra(Action::Unwanted(slot, race.clone()))),
                );
            }
        }
        // The board only names the creatures on it; the server takes every other one by name.
        if let Some(race) = named_creature(&search).filter(|race| !choices.contains(race)) {
            let label = model::creature_name(&race);
            choice(
                &mut rows,
                lfmt!("Preferred by exact name: {}", label),
                Some(Kind::Extra(Action::Preferred(slot, race.clone()))),
            );
            choice(
                &mut rows,
                lfmt!("Unwanted by exact name: {}", label),
                Some(Kind::Extra(Action::Unwanted(slot, race))),
            );
        }
    }
    rows
}
pub(super) fn summary(panel: &TaskBoardPanel, action: &Action) -> String {
    match action {
        Action::Preferred(slot, race) | Action::Unwanted(slot, race) => {
            let (race, cost) = if race.is_empty() {
                (tr!("none").into(), tr!("Clearing costs 10 bounty points."))
            } else {
                (model::creature_name(race), tr!("No assignment cost."))
            };
            let list = slot + 1;
            let question = if matches!(action, Action::Preferred(..)) {
                lfmt!("Set preferred for list {} to {}?", list, race)
            } else {
                lfmt!("Set unwanted for list {} to {}?", list, race)
            };
            format!("{question} {cost}")
        }
        Action::Unlock => lfmt!(
            "Unlock the next list for {} bounty points?",
            panel
                .weekly
                .as_ref()
                .and_then(|r| r.bounty.lists.iter().position(|l| !l.unlocked))
                .unwrap_or(0)
                * 300
        ),
        Action::Fight(race) => panel
            .fights
            .reply
            .as_ref()
            .and_then(|r| r.entries.iter().find(|f| f.race == *race))
            .map_or_else(
                || tr!("Refresh the fight catalogue").into(),
                |f| {
                    lfmt!(
                        "Enter a solo fight against {} for {} Soulseals?",
                        f.name,
                        f.cost
                    )
                },
            ),
        Action::Claim => tr!("Claim reward for completing the bounty task?").into(),
        Action::Page(_) => tr!("Load the next fight page?").into(),
    }
}
pub(super) fn send(link: &crate::play::PlayLink, expected: &TaskBoardPanel, action: &Action) {
    match action {
        Action::Preferred(slot, race) => {
            link.task_board_action_bound(expected, FullIntent::Preferred(*slot, race.clone()));
        }
        Action::Unwanted(slot, race) => {
            link.task_board_action_bound(expected, FullIntent::Unwanted(*slot, race.clone()));
        }
        Action::Unlock => {
            link.task_board_action_bound(expected, FullIntent::UnlockList);
        }
        Action::Fight(race) => {
            link.soulseal_fight_bound(expected, *race);
        }
        Action::Claim => {
            if let Some(claim) = intent(expected, &mut false, &Kind::Claim) {
                link.task_board_full_request(claim);
            }
        }
        Action::Page(after) => link.soulseal_catalogue_request(*after),
    }
}

/// Filters the open list by what the player types, letter by letter.
pub(super) fn search(
    fields: Query<(&SearchField, &bevy::text::EditableText)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Ok((field, text)) = fields.single() else {
        return;
    };
    let value = text.value().to_string();
    if field.0 != state.tab
        || state.generation != owner.generation()
        || value == state.search
        || crate::bevy_shell::pending_text::editing(text)
    {
        return;
    }
    state.search = value;
    state.dirty = true;
    if let Some(play) = &owner.play {
        let panel = play.link.task_board_panel();
        restart_filter(&play.link, &panel, &mut state);
    }
}

pub(super) fn search_controls(
    commands: &mut Commands,
    skins: &Skins,
    head: Entity,
    state: &State,
    draft: &str,
) {
    if !matches!(state.tab, Tab::Preferences | Tab::Soulseals) {
        return;
    }
    let bar = |commands: &mut Commands| {
        commands
            .spawn((
                sheet::styled(
                    "task_board.search.bar",
                    Node {
                        width: percent(100.),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                ChildOf(head),
            ))
            .id()
    };
    let controls = bar(commands);
    let label = tr!("Search by name");
    widget(commands, skins, controls, state, label, None);
    let border = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled("task_board.search.frame", Node::default()),
            ChildOf(controls),
        ))
        .id();
    let mut edit = bevy::text::EditableText::new(draft);
    edit.max_characters = Some(128);
    commands.spawn((
        SearchField(state.tab),
        KeepFocus("task_board.search"),
        bevy::ui_widgets::TextInput,
        edit,
        source::font(skins.font.clone(), false),
        TextColor(source::TEXT_COLOR),
        bevy::input_focus::tab_navigation::TabIndex(0),
        sheet::styled(
            "task_board.search.field",
            Node {
                width: percent(100.),
                ..default()
            },
        ),
        ChildOf(border),
    ));
    if state.tab == Tab::Soulseals {
        let label = tr(category_label(state.category));
        let list = Some(Kind::Open(Choices::Category));
        widget(commands, skins, controls, state, label, list);
        if state.choices == Some(Choices::Category) {
            let choices = bar(commands);
            for category in std::iter::once(None).chain((0..6).map(Some)) {
                let label = tr(category_label(category));
                let choice = Some(Kind::Category(category));
                widget(commands, skins, choices, state, label, choice);
            }
        }
    }
}

/// The open question of the board, over the page.
pub fn questions(
    commands: &mut Commands,
    skins: &Skins,
    head: Entity,
    state: &State,
    panel: &TaskBoardPanel,
) {
    if let Some(extra) = &state.extra {
        let yes = Kind::ConfirmExtra(extra.clone());
        let text = summary(panel, extra);
        layout::question(commands, skins, (head, state), &text, yes);
    }
    if let Some(offer) = state.shop_selection.and_then(|id| {
        let mut shop = panel.weekly.as_ref()?.shop.iter();
        shop.find(|offer| offer.index == id)
    }) {
        let text = lfmt!(
            "Confirm purchase of {} for {} points?",
            model::shop_offer_name(offer),
            offer.price
        );
        let yes = Kind::ConfirmShop(offer.index);
        layout::question(commands, skins, (head, state), &text, yes);
    }
    if let Some(chosen) = state.delivery {
        let name = state.names.get(&chosen.item()).map(String::as_str);
        let text = chosen.prompt(name);
        layout::question(commands, skins, (head, state), &text, Kind::ConfirmDeliver);
    }
}

pub(super) fn select_tab(link: &crate::play::PlayLink, state: &mut State, tab: Tab) {
    if state.tab == Tab::Weekly && tab != Tab::Weekly {
        link.market_cancel_open_book();
    }
    state.restart_fights = false;
    if tab == Tab::Soulseals {
        reload_fights(link, &link.task_board_panel(), state);
    }
    state.extra = None;
    state.tab = tab;
    state.search.clear();
    state.category = None;
    state.confirm = false;
    state.choices = None;
    state.dirty = true;
}
