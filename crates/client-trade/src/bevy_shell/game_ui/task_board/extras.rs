//! Preference and Soulseal controls reuse the retained Task Board and fight owners.
use super::*;
use crate::bevy_shell::ui::sheet;
use model::task_board::{full::catalogue::Page as CreaturePage, soulpit::Fight};
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Preferred(u8, String),
    Unwanted(u8, String),
    Unlock,
    /// Spends the daily claim on a token that replaces the oldest of a full set.
    ReplaceOldestToken,
    /// Takes the reward of the finished bounty.
    Claim,
    /// Begins the week at this difficulty.
    Start(u8),
    Fight(u16),
    Page(u16),
}
impl Action {
    /// Costs nothing and can be changed again, so nobody is asked about it.
    pub(super) fn is_free(&self) -> bool {
        match self {
            Self::Page(_) => true,
            Self::Preferred(_, race) | Self::Unwanted(_, race) => !race.is_empty(),
            _ => false,
        }
    }
}
/// One of the choices that stand in columns; without an action it waits.
fn choice(rows: &mut Vec<Entry>, text: impl Into<String>, action: Option<Kind>) {
    place(rows, Place::Choice, text, action);
    if let Some(row) = rows.last_mut() {
        row.button = true;
    }
}
/// A choice with the picture of its creature.
fn creature(rows: &mut Vec<Entry>, text: String, action: Option<Kind>, race: &str) {
    let picture = Picture::Creature(race.to_owned());
    place(rows, Place::Creature(picture), text, action);
    if let Some(row) = rows.last_mut() {
        row.button = true;
    }
}
/// The bounty points that the server takes for an empty place in a creature list.
const CLEARING: u64 = 10;
pub fn entries(panel: &TaskBoardPanel, tab: Tab) -> Vec<Entry> {
    filtered(panel, tab, &State::default())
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
fn matches_fight(fight: &Fight, search: &str, category: Option<u8>) -> bool {
    fight.name.to_lowercase().contains(search) && category.is_none_or(|c| c == fight.stars)
}

/// Keeps the fights of every page that has arrived, and enters the one that waits for a permit.
pub(super) fn follow_fights(
    link: &crate::play::PlayLink,
    panel: &TaskBoardPanel,
    state: &mut State,
) {
    use model::task_board::soulpit::Status;
    if panel.fights.pending.is_some() {
        return;
    }
    let Some(reply) = &panel.fights.reply else {
        return;
    };
    if reply.status == Status::Catalogue {
        for fight in &reply.entries {
            let place = state
                .fights
                .binary_search_by_key(&fight.race, |known| known.race);
            match place {
                Ok(known) => {
                    if let Some(known) = state.fights.get_mut(known)
                        && *known != *fight
                    {
                        known.clone_from(fight);
                    }
                }
                Err(place) => state.fights.insert(place, fight.clone()),
            }
        }
        state.fights_end |= reply.next.is_none();
    }
    if let Some(race) = state.enter.filter(|_| !panel.pending) {
        state.enter = None;
        if permitted(panel, race) {
            link.soulseal_fight_bound(panel, race);
        }
    }
}

/// Whether the last answer lets the player enter this fight, with a second for the way there.
fn permitted(panel: &TaskBoardPanel, race: u16) -> bool {
    let fights = &panel.fights;
    let fresh = |rules: &model::task_board::soulpit::EntryRules| {
        let lasts = std::time::Duration::from_millis(u64::from(rules.authorization_ms));
        fights
            .received_at
            .is_some_and(|at| at.elapsed() + std::time::Duration::from_secs(1) < lasts)
    };
    fights.reply.as_ref().is_some_and(|reply| {
        reply.authorization.is_some()
            && fresh(&reply.rules)
            && reply.entries.iter().any(|fight| fight.race == race)
    })
}

/// Enters a fight. A permit lives only some seconds and belongs to the page that it came with, so
/// an old one is renewed first and the fight follows with the answer.
pub(super) fn enter(
    link: &crate::play::PlayLink,
    panel: &TaskBoardPanel,
    state: &mut State,
    race: u16,
) {
    if permitted(panel, race) {
        link.soulseal_fight_bound(panel, race);
    } else if panel.fights.pending.is_none() {
        state.enter = Some(race);
        link.soulseal_catalogue_request(race.saturating_sub(1));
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
    let Some(after) = next_page(reply, state).filter(|next| *next > state.fight_cursor) else {
        return;
    };
    let search = state.search.trim().to_lowercase();
    if !listed(reply, state)
        .iter()
        .any(|f| matches_fight(f, &search, state.category))
    {
        state.fight_cursor = after;
        link.soulseal_catalogue_request(after);
    }
}

/// The fights of all pages read so far; before the first one is kept, those of the answer.
fn listed<'a>(reply: &'a model::task_board::soulpit::Reply, state: &'a State) -> &'a [Fight] {
    if state.fights.is_empty() {
        &reply.entries
    } else {
        &state.fights
    }
}

/// Where the fights that are not read yet begin.
fn next_page(reply: &model::task_board::soulpit::Reply, state: &State) -> Option<u16> {
    let read = state.fights.last().map(|fight| fight.race);
    reply.next.max(read).filter(|_| !state.fights_end)
}

/// The key of the creature with this name, as the server spells it.
fn named_creature(name: &str) -> Option<String> {
    let words: Vec<_> = name
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    (!words.is_empty()).then(|| format!("oteryn:creature.{}", words.join("_")))
}

pub(super) fn filtered(panel: &TaskBoardPanel, tab: Tab, state: &State) -> Vec<Entry> {
    let (category, shown) = (state.category, state.list);
    let search = state.search.trim().to_lowercase();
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
                    .map_or_else(|| tr!("unavailable").into(), grouped)
            ),
            None,
        );
        mark(&mut rows, Mark::after(pictures::SOULSEALS));
        hover(&mut rows, help::soulseals());
        let mut fights: Vec<_> = listed(reply, state)
            .iter()
            .filter(|f| matches_fight(f, &search, category))
            .collect();
        fights.sort_by_cached_key(|fight| fight.name.to_lowercase());
        for fight in fights {
            let payable = panel.fights.pending.is_none()
                && reply.balance.is_some_and(|b| b >= u64::from(fight.cost));
            let shown = layout::FightRow {
                picture: named_creature(&fight.name).map_or(Picture::Unknown, Picture::Creature),
                difficulty: category_label(Some(fight.stars)),
                cost: fight.cost,
            };
            let enter = payable.then_some(Kind::Extra(Action::Fight(fight.race)));
            place(&mut rows, Place::Fight(shown), &fight.name, enter);
            if let Some(row) = rows.last_mut() {
                row.button = true;
            }
        }
        if let Some(after) = next_page(reply, state) {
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
        lfmt!("Bounty points: {}", grouped(reply.bounty_points)),
        None,
    );
    mark(&mut rows, Mark::after(pictures::BOUNTY_POINTS));
    let page = panel.creatures.as_ref();
    let choices: Vec<String> = match page {
        Some(page) => std::iter::once(String::new())
            .chain(page.races.iter().cloned())
            .collect(),
        None => model::creature_choices(panel),
    };
    // The server has searched already; only a page of an older search is filtered here.
    let searched = page.is_some_and(|page| page.search == search);
    // A creature stands in one list only.
    let used = |race: &str| {
        let mut lists = reply.bounty.lists.iter();
        lists.any(|list| list.preferred == race || list.unwanted == race)
    };
    for (i, list) in reply.bounty.lists.iter().enumerate() {
        let Ok(slot) = u8::try_from(i) else {
            continue;
        };
        if !list.unlocked {
            let cost = i as u64 * 300;
            entry(
                &mut rows,
                lfmt!("Unlock list {} · {} bounty points", i + 1, grouped(cost)),
                (reply.bounty_points >= cost).then_some(Kind::Extra(Action::Unlock)),
            );
            break;
        }
        entry(
            &mut rows,
            lfmt!(
                "List {}: preferred {} · unwanted {}",
                i + 1,
                race_name(&list.preferred),
                race_name(&list.unwanted)
            ),
            (slot != shown).then_some(Kind::List(slot)),
        );
        if slot != shown {
            continue;
        }
        let clearing = reply.bounty_points >= CLEARING;
        for race in choices.iter().filter(|key| {
            key.is_empty() || searched || race_name(key).to_lowercase().contains(&search)
        }) {
            let clear = race.is_empty();
            if !clear && used(race) {
                continue;
            }
            let label = if clear {
                tr!("Clear (10 bounty points)").into()
            } else {
                race_name(race)
            };
            for (now, preferred) in [(&list.preferred, true), (&list.unwanted, false)] {
                if race == now {
                    continue;
                }
                let (text, action) = if preferred {
                    let action = Action::Preferred(slot, race.clone());
                    (lfmt!("Preferred: {}", label), action)
                } else {
                    let action = Action::Unwanted(slot, race.clone());
                    (lfmt!("Unwanted: {}", label), action)
                };
                let action = (!clear || clearing).then_some(Kind::Extra(action));
                if clear {
                    choice(&mut rows, text, action);
                } else {
                    creature(&mut rows, text, action, race);
                }
            }
        }
        // The board only names the creatures on it; the server takes every other one by name.
        if let Some(race) = named_creature(&search)
            .filter(|race| page.is_none() && !choices.contains(race) && !used(race))
        {
            let label = race_name(&race);
            let preferred = Kind::Extra(Action::Preferred(slot, race.clone()));
            let text = lfmt!("Preferred by exact name: {}", label);
            creature(&mut rows, text, Some(preferred), &race);
            let unwanted = Kind::Extra(Action::Unwanted(slot, race.clone()));
            let text = lfmt!("Unwanted by exact name: {}", label);
            creature(&mut rows, text, Some(unwanted), &race);
        }
    }
    if let Some(page) = page {
        creature_pages(&mut rows, page, panel.pending);
    }
    rows
}

/// Which part of all creatures is shown, and the way to the others.
fn creature_pages(rows: &mut Vec<Entry>, page: &CreaturePage, pending: bool) {
    let pages = usize::from(page.total)
        .div_ceil(model::task_board::full::catalogue::SIZE)
        .max(1);
    let (creatures, number) = (
        context_caption("Creatures", "Stworzenia"),
        context_caption("page", "strona"),
    );
    let text = format!(
        "{creatures}: {} · {number} {}/{pages}",
        page.total,
        usize::from(page.page) + 1
    );
    entry(rows, text, None);
    if let Some(before) = page.page.checked_sub(1) {
        let text = context_caption("Previous creatures", "Poprzednie stworzenia");
        choice(rows, text, (!pending).then_some(Kind::Creatures(before)));
    }
    if page.has_next() {
        let text = context_caption("Next creatures", "Następne stworzenia");
        let next = Kind::Creatures(page.page + 1);
        choice(rows, text, (!pending).then_some(next));
    }
}

/// Asks the server for the creatures of the preferred lists: all of them, or those that the
/// player's word names. Each word is asked once, so a refusal is not repeated.
pub(super) fn browse_creatures(
    link: &crate::play::PlayLink,
    panel: &TaskBoardPanel,
    state: &mut State,
) {
    if state.tab != Tab::Preferences || panel.pending || panel.weekly.is_none() {
        return;
    }
    let search = state.search.trim().to_ascii_lowercase();
    if state.creatures_asked.as_ref() == Some(&search) {
        return;
    }
    state.creatures_asked = Some(search.clone());
    if panel
        .creatures
        .as_ref()
        .is_none_or(|page| page.search != search)
    {
        link.task_board_full_request(FullIntent::Creatures(0, search));
    }
}
pub(super) fn summary(panel: &TaskBoardPanel, state: &State, action: &Action) -> String {
    match action {
        Action::Preferred(slot, race) | Action::Unwanted(slot, race) => {
            let (race, cost) = if race.is_empty() {
                (tr!("none").into(), tr!("Clearing costs 10 bounty points."))
            } else {
                (race_name(race), tr!("No assignment cost."))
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
            .and_then(|r| listed(r, state).iter().find(|f| f.race == *race))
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
        Action::ReplaceOldestToken => context_caption(
            "Use today's claim to replace the oldest reroll token? You will still have 10 tokens.",
            "Użyć dzisiejszego żetonu zamiast najstarszego? Nadal będziesz mieć 10 żetonów.",
        )
        .into(),
        Action::Claim => tr!("Claim reward for completing the bounty task?").into(),
        Action::Start(difficulty) => format!(
            "{} {}? {}",
            context_caption(
                "Start the weekly tasks with the difficulty",
                "Rozpocząć zadania tygodniowe na poziomie"
            ),
            tr(model::difficulty_name(*difficulty)),
            context_caption(
                "You cannot change it until the next week.",
                "Nie zmienisz go do następnego tygodnia."
            )
        ),
        Action::Page(_) => String::new(),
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
        Action::ReplaceOldestToken => {
            link.task_board_action_bound(expected, FullIntent::ReplaceOldestBountyToken);
        }
        Action::Unlock => {
            link.task_board_action_bound(expected, FullIntent::UnlockList);
        }
        Action::Start(difficulty) => {
            let waits = expected.weekly.as_ref().is_some_and(|r| !r.weekly.started);
            if waits && !expected.pending {
                link.task_board_full_request(FullIntent::StartWeekly(*difficulty));
            }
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
            .spawn((sheet::named("task_board.search.bar"), ChildOf(head)))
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
        sheet::named("task_board.search.field"),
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
        let text = summary(panel, state, extra);
        layout::question(commands, skins, (head, state), &text, yes);
    }
    if let Some(offer) = state.shop_selection.and_then(|id| {
        let mut shop = panel.weekly.as_ref()?.shop.iter();
        shop.find(|offer| offer.index == id)
    }) {
        let text = lfmt!(
            "Confirm purchase of {} for {} points?",
            model::shop_offer_name(offer),
            grouped(offer.price.into())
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
    state.creatures_asked = None;
    state.category = None;
    state.confirm = false;
    state.choices = None;
    state.dirty = true;
}
