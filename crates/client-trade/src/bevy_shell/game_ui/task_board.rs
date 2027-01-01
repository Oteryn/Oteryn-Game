//! Task Board presentation over the retained session owner.
pub mod delivery_market;
pub mod extras;
mod help;
pub mod layout;
pub mod pictures;
pub mod weekly_results;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    dialog::{Controls, clear_frame, hold},
    modal::ModalGuard,
    parts::{LocalPicture, Picture, picture},
    shared::grouped,
    species::race_name,
    window_focus::{DefaultButton, KeepFocus},
};
use crate::bevy_shell::{gameplay_dialogs::popup::context_caption, ui::sheet};
use bevy::{prelude::*, ui_widgets::Activate};
use layout::{Card, Line, Place};
use oteryn_client_ui::localization::tr;
use oteryn_client_ui::task_board::{
    self as model, FullIntent, TaskBoardPanel, WeeklyDeliveryConfirmation,
};
use oteryn_client_ui_bevy as source;
use pictures::Mark;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Bounty,
    Weekly,
    Shop,
    Preferences,
    Soulseals,
}
/// The one list of choices that hangs open under its button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Choices {
    Category,
    Difficulty,
}
#[derive(Clone)]
pub enum Kind {
    Close,
    Extra(extras::Action),
    ConfirmExtra(extras::Action),
    Tab(Tab),
    Refresh,
    OpenBounty,
    Elite(bool),
    Select(u8),
    Claim,
    ClaimDailyBountyToken,
    Difficulty(u8),
    Reroll,
    ConfirmReroll,
    Cancel,
    Deliver(u8),
    ConfirmDeliver,
    /// Another page of the creatures that the searched word names.
    Creatures(u16),
    Store,
    Open(Choices),
    Category(Option<u8>),
    /// The creature list whose choices are shown.
    List(u8),
    Buy(u16),
    ConfirmShop(u16),
    UpgradeTalisman(u8),
}
pub struct Entry {
    /// What the row reads; a card is known by it and shows its own parts.
    pub text: String,
    pub action: Option<Kind>,
    /// Drawn as a button also while it has nothing to do.
    pub button: bool,
    place: Place,
    /// Beside a row that is not a card.
    mark: Option<Mark>,
    /// What the row explains while the pointer rests on it.
    pub hover: String,
    /// The delivered item, named by its number until the server has told its name.
    pub delivery_market: Option<u32>,
}
fn entry(rows: &mut Vec<Entry>, text: impl Into<String>, action: Option<Kind>) {
    place(rows, Place::Line, text, action);
}
pub fn place(rows: &mut Vec<Entry>, place: Place, text: impl Into<String>, action: Option<Kind>) {
    rows.push(Entry {
        text: text.into(),
        button: action.is_some(),
        action,
        place,
        mark: None,
        hover: String::new(),
        delivery_market: None,
    });
}
/// Puts a small picture beside the row added last.
fn mark(rows: &mut [Entry], mark: Mark) {
    if let Some(row) = rows.last_mut() {
        row.mark = Some(mark);
    }
}
/// Explains the row added last while the pointer rests on it.
fn hover(rows: &mut [Entry], text: impl Into<String>) {
    if let Some(row) = rows.last_mut() {
        row.hover = text.into();
    }
}
fn completed(panel: &TaskBoardPanel) -> bool {
    panel.weekly.as_ref().is_some_and(|r| {
        let b = &r.bounty;
        b.selected != 0
            && b.active
                .as_ref()
                .or_else(|| b.offers.get(usize::from(b.selected.saturating_sub(1))))
                .is_some_and(|a| b.current >= a.required)
    })
}
/// The server generates bounty offers only on OpenBounty (task_board_full.rs),
/// so a board with no offers and no active task needs it.
pub fn unopened(b: &model::task_board::full::Bounty) -> bool {
    b.selected == 0 && b.offers.is_empty() && b.active.is_none()
}
include!("task_board/entries.rs");
/// A difficulty above the level of the character waits and says which level it needs.
fn weekly_levels(rows: &mut [Entry], level: Option<u32>) {
    for row in rows {
        let Some(Kind::Extra(extras::Action::Start(difficulty))) = &row.action else {
            continue;
        };
        let needed = model::WEEKLY_LEVELS.get(usize::from(*difficulty));
        if let (Some(needed), Some(level)) = (needed, level)
            && level < *needed
        {
            row.hover = help::needed_level(*needed);
            row.action = None;
        }
    }
}
pub fn intent(panel: &TaskBoardPanel, confirm: &mut bool, kind: &Kind) -> Option<FullIntent> {
    if !panel.open || !panel.selected || panel.pending {
        return None;
    }
    let r = panel.weekly.as_ref();
    match kind {
        Kind::Refresh => Some(FullIntent::Refresh),
        Kind::OpenBounty if r.is_some_and(|r| unopened(&r.bounty)) => Some(FullIntent::OpenBounty),
        Kind::Select(slot)
            if r.is_some_and(|r| {
                r.bounty.selected == 0 && usize::from(*slot) < r.bounty.offers.len()
            }) =>
        {
            Some(FullIntent::SelectBounty(*slot))
        }
        Kind::Claim if completed(panel) => Some(FullIntent::ClaimBounty),
        Kind::Difficulty(value) if usize::from(*value) < model::DIFFICULTIES.len() => {
            Some(FullIntent::BountyDifficulty(*value))
        }
        Kind::Reroll if r.is_some_and(|r| r.bounty.rerolls > 0) => {
            *confirm = true;
            None
        }
        Kind::ConfirmReroll if *confirm && r.is_some_and(|r| r.bounty.rerolls > 0) => {
            *confirm = false;
            Some(FullIntent::Reroll)
        }
        Kind::Cancel => {
            *confirm = false;
            None
        }
        Kind::Buy(index)
            if r.is_some_and(|r| r.shop.iter().any(|o| o.index == *index && !o.bought)) =>
        {
            Some(FullIntent::BuyShop(*index))
        }
        Kind::UpgradeTalisman(path)
            if r.is_some_and(|r| {
                r.talisman
                    .get(usize::from(*path))
                    .is_some_and(|t| t.level < model::talisman::MAX_LEVEL)
            }) =>
        {
            Some(FullIntent::UpgradeTalisman(*path))
        }
        _ => None,
    }
}
#[derive(Component)]
pub struct Root;
#[derive(Component)]
pub struct SearchField(pub Tab);
#[derive(Component)]
pub struct Action {
    pub generation: u64,
    pub revision: u64,
    pub kind: Kind,
}
#[derive(Resource, Default)]
pub struct State {
    pub tab: Tab,
    pub confirm: bool,
    pub search: String,
    pub category: Option<u8>,
    pub choices: Option<Choices>,
    pub list: u8,
    pub names: std::collections::BTreeMap<u32, String>,
    /// The level of the character, which the Weekly difficulties ask for.
    pub level: Option<u32>,
    /// The fights of all pages read so far, in the order of the server.
    pub fights: Vec<model::task_board::soulpit::Fight>,
    /// The last page of fights has been read.
    pub fights_end: bool,
    /// The fight that is entered as soon as the server has given a new permit for it.
    pub enter: Option<u16>,
    /// The word that the creatures were last asked for.
    pub creatures_asked: Option<String>,
    pub fight_cursor: u16,
    pub restart_fights: bool,
    pub shop_selection: Option<u16>,
    pub delivery: Option<WeeklyDeliveryConfirmation>,
    pub extra: Option<extras::Action>,
    pub seen: Option<TaskBoardPanel>,
    /// What the pages show of `seen`.
    pub drawn: Option<TaskBoardPanel>,
    /// The window in the overlay; it stays while its content is drawn again.
    pub frame: Option<Entity>,
    /// The row of the answer with what it says, and the texts that the page says itself.
    pub answer: Option<(Entity, Vec<&'static str>)>,
    pub texts: Vec<String>,
    pub generation: u64,
    pub revision: u64,
    pub dirty: bool,
}
impl State {
    /// Answers an open question with No.
    fn refuse(&mut self) -> bool {
        self.enter = None;
        let open = std::mem::take(&mut self.confirm)
            | self.shop_selection.take().is_some()
            | self.delivery.take().is_some()
            | self.extra.take().is_some();
        self.dirty |= open;
        open
    }
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<super::market::shortcut::ShortcutFocus>()
        .add_systems(
            Update,
            (
                keyboard,
                extras::search,
                project,
                wait,
                weekly_results::project,
            )
                .chain(),
        );
}
/// The panel as the pages show it. A question on its way changes nothing on a board that is
/// already there: the row of the answer says it and `wait` stops the buttons.
fn displayed(panel: &TaskBoardPanel, before: Option<&TaskBoardPanel>) -> TaskBoardPanel {
    let mut shown = panel.clone();
    shown.status = model::TaskBoardStatus::Idle;
    shown.weekly_market_feedback = None;
    shown.weekly_checked = false;
    shown.weekly_results_open = false;
    shown.weekly_results_seen = None;
    shown.quiet = false;
    shown.fights.received_at = None;
    shown.fights.selected = None;
    if shown.weekly.is_some() {
        shown.pending = false;
    }
    if let Some(reply) = &mut shown.fights.reply {
        reply.authorization = None;
        if before.is_some_and(|before| before.fights.pending.is_none()) {
            shown.fights.pending = None;
        }
    }
    shown
}
/// The same board apart from the kills and what they earned, which an open question outlives.
fn same_tasks(before: Option<&TaskBoardPanel>, after: Option<&TaskBoardPanel>) -> bool {
    let still = |panel: &TaskBoardPanel| {
        let mut panel = panel.clone();
        if let Some(reply) = &mut panel.weekly {
            reply.bounty.current = 0;
            reply.weekly.kill_experience = 0;
            for task in &mut reply.weekly.kills {
                task.current = 0;
            }
        }
        panel
    };
    before.map(still) == after.map(still)
}
/// The buttons that ask the server wait for its last answer.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Action>) {
    use extras::Action::{Fight, Page};
    let Some(panel) = &state.seen else {
        return;
    };
    hold(&mut commands, &controls, |action| match &action.kind {
        Kind::Close
        | Kind::Cancel
        | Kind::Tab(_)
        | Kind::Store
        | Kind::Open(_)
        | Kind::Category(_)
        | Kind::List(_) => false,
        Kind::Extra(Fight(_) | Page(_)) | Kind::ConfirmExtra(Fight(_)) => {
            panel.pending || panel.fights.pending.is_some()
        }
        _ => panel.pending,
    });
}
/// Says the server's answer in its row, which keeps its place. What the page says itself is not
/// repeated.
fn say(commands: &mut Commands, skins: &Skins, state: &mut State) {
    let Some(panel) = &state.seen else {
        return;
    };
    let market = panel
        .weekly_market_feedback
        .filter(|_| state.tab == Tab::Weekly);
    let said: Vec<&'static str> = panel
        .feedback()
        .filter(|feedback| !state.texts.iter().any(|text| text == feedback))
        .into_iter()
        .chain(market)
        .collect();
    let Some((row, shown)) = &state.answer else {
        return;
    };
    let row = *row;
    if *shown == said {
        return;
    }
    commands.entity(row).despawn_children();
    for text in &said {
        widget(commands, skins, row, state, text, None);
    }
    state.answer = Some((row, said));
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    roots: Query<Entity, With<Root>>,
    edits: Query<(&SearchField, &bevy::text::EditableText)>,
) {
    let generation_changed = state.generation != owner.generation();
    let panel = owner
        .play
        .as_ref()
        .map(|p| p.link.task_board_panel())
        .filter(|panel| panel.open);
    let names = owner
        .play
        .as_ref()
        .filter(|_| {
            panel
                .as_ref()
                .is_some_and(|panel| panel.daily_bounty_selected)
        })
        .zip(panel.as_ref().and_then(|panel| panel.weekly.as_ref()))
        .map(|(play, reply)| {
            let items: Vec<_> = reply
                .weekly
                .deliveries
                .iter()
                .map(|task| task.item)
                .collect();
            play.link.item_names(&items)
        })
        .unwrap_or_default();
    if state.names != names {
        state.names = names;
        state.dirty = true;
    }
    let level = owner
        .play
        .as_ref()
        .and_then(|play| play.link.spellbook_actor_level());
    if state.level != level {
        state.level = level;
        state.dirty |= state.tab == Tab::Weekly;
    }
    if !generation_changed && let (Some(panel), Some(play)) = (&panel, &owner.play) {
        extras::follow_fights(&play.link, panel, &mut state);
        extras::browse_creatures(&play.link, panel, &mut state);
    }
    let before = state.drawn.as_ref().filter(|_| !generation_changed);
    let drawn = panel.as_ref().map(|panel| displayed(panel, before));
    if state.drawn == drawn && !generation_changed && !state.dirty {
        if state.seen != panel {
            if state.tab == Tab::Soulseals
                && let (Some(panel), Some(play)) = (&panel, &owner.play)
            {
                extras::next_matching_page(&play.link, panel, &mut state);
            }
            // The controls act on what the server said last.
            state.seen = panel;
            say(&mut commands, &skins, &mut state);
        }
        return;
    }
    let draft = edits
        .single()
        .ok()
        .filter(|(field, _)| field.0 == state.tab && owner.generation() == state.generation)
        .map(|(_, edit)| edit.value().to_string());
    if generation_changed || panel.is_none() || state.frame.is_none() {
        for root in &roots {
            commands.entity(root).despawn();
        }
        state.frame = None;
    }
    if generation_changed || panel.is_none() {
        *state = State {
            names: std::mem::take(&mut state.names),
            level,
            ..default()
        };
    }
    if state.seen.is_none() && panel.as_ref().is_some_and(|p| p.open_weekly) {
        state.tab = Tab::Weekly;
    }
    let sealed = |panel: &Option<TaskBoardPanel>| panel.as_ref().is_some_and(|p| p.soulseals_open);
    if sealed(&panel) && !sealed(&state.seen) {
        state.tab = Tab::Soulseals;
    }
    if !same_tasks(state.drawn.as_ref(), drawn.as_ref()) {
        state.shop_selection = None;
        state.delivery = None;
        state.extra = None;
    }
    if state.tab == Tab::Soulseals
        && let (Some(panel), Some(play)) = (&panel, &owner.play)
    {
        extras::next_matching_page(&play.link, panel, &mut state);
    }
    state.generation = owner.generation();
    state.revision = state.revision.wrapping_add(1);
    state.dirty = false;
    state.seen = panel;
    state.drawn = drawn;
    let Some(panel) = &state.drawn else {
        return;
    };
    let frame = if let Some(frame) = state.frame {
        clear_frame(&mut commands, frame);
        frame
    } else {
        layout::window(&mut commands, &skins)
    };
    let panes = layout::panes(&mut commands, &skins, frame, state.tab);
    layout::tabs(&mut commands, &skins, panes.tabs, &state);
    extras::questions(&mut commands, &skins, panes.head, &state, panel);
    extras::search_controls(
        &mut commands,
        &skins,
        panes.head,
        &state,
        draft.as_deref().unwrap_or(&state.search),
    );
    let rows = if matches!(state.tab, Tab::Preferences | Tab::Soulseals) {
        extras::filtered(panel, state.tab, &state)
    } else {
        let mut rows = entries(panel, state.tab, state.confirm);
        weekly_levels(&mut rows, state.level);
        rows.retain(|row| {
            state.choices == Some(Choices::Difficulty)
                || !matches!(row.action, Some(Kind::Difficulty(_)))
        });
        rows
    };
    let texts = rows
        .iter()
        .filter(|row| row.action.is_none())
        .map(|row| row.text.clone())
        .collect();
    layout::rows(&mut commands, &skins, panes.page, &state, panel, rows);
    // The row lies in the gap above the footer, so that no answer resizes the page.
    let answer = commands
        .spawn((
            Answer,
            ChildOf(panes.footer),
            sheet::named("task_board.answer"),
            Pickable::IGNORE,
        ))
        .id();
    layout::footer(&mut commands, &skins, panes.footer, &state, panel);
    state.frame = Some(frame);
    state.answer = Some((answer, Vec::new()));
    state.texts = texts;
    say(&mut commands, &skins, &mut state);
}
/// The row of the server's answer above the buttons of the footer.
#[derive(Component)]
pub struct Answer;
fn widget(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    text: &str,
    kind: Option<Kind>,
) -> Entity {
    let entity = if let Some(kind) = kind {
        let answers = matches!(
            kind,
            Kind::ConfirmExtra(_)
                | Kind::ConfirmReroll
                | Kind::ConfirmDeliver
                | Kind::ConfirmShop(_)
        );
        let button = commands
            .spawn((
                source::button_width(skins.buttons.clone(), Val::Auto),
                Action {
                    generation: state.generation,
                    revision: state.revision,
                    kind,
                },
            ))
            .try_insert(sheet::named("task_board.button"))
            .observe(activate)
            .id();
        let caption = commands
            .spawn(source::button_caption(text, skins.font.clone()))
            .id();
        commands.entity(button).add_child(caption);
        if answers {
            commands.entity(button).try_insert(DefaultButton);
        }
        button
    } else {
        commands
            .spawn(source::text(text, source::font(skins.font.clone(), false)))
            .try_insert((TextLayout::default(), sheet::named("task_board.text")))
            .id()
    };
    commands.entity(parent).add_child(entity);
    entity
}

pub fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if action.generation != owner.generation() || action.revision != state.revision {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.task_board_panel();
    if !panel.open || state.seen.as_ref() != Some(&panel) {
        return;
    }
    // One question at a time: another button answers the open one with No, so Enter always
    // belongs to the question that the player sees.
    if !matches!(
        action.kind,
        Kind::ConfirmShop(_) | Kind::ConfirmDeliver | Kind::ConfirmReroll | Kind::ConfirmExtra(_)
    ) {
        state.refuse();
    }
    match action.kind {
        Kind::Deliver(slot) if state.tab == Tab::Weekly => {
            state.delivery = WeeklyDeliveryConfirmation::open(&panel, slot);
            state.dirty = true;
        }
        Kind::ConfirmDeliver => {
            if let Some(intent) = state
                .delivery
                .take()
                .and_then(|chosen| chosen.confirm(&panel))
            {
                play.link.task_board_full_request(intent);
            }
            state.dirty = true;
        }
        Kind::Store => {
            play.link.task_board_store(&panel);
        }
        Kind::Creatures(page) if state.tab == Tab::Preferences && !panel.pending => {
            if let Some(shown) = &panel.creatures {
                let search = shown.search.clone();
                play.link
                    .task_board_full_request(FullIntent::Creatures(page, search));
            }
        }
        Kind::Open(choices) => {
            state.choices = (state.choices != Some(choices)).then_some(choices);
            state.dirty = true;
        }
        Kind::List(slot) => {
            state.extra = None;
            state.list = slot;
            state.dirty = true;
        }
        Kind::Claim => {
            state.extra = completed(&panel).then_some(extras::Action::Claim);
            state.dirty = true;
        }
        Kind::Category(category) => {
            state.choices = None;
            state.category = category;
            state.dirty = true;
        }
        Kind::Buy(index) => {
            if state.tab == Tab::Shop
                && panel.selected
                && !panel.pending
                && panel.weekly.as_ref().is_some_and(|r| {
                    r.shop
                        .iter()
                        .any(|o| o.index == index && !o.bought && r.points >= u64::from(o.price))
                })
            {
                state.shop_selection = Some(index);
            }
            state.dirty = true;
        }
        Kind::Elite(enabled) if state.tab == Tab::Bounty && can_toggle_elite(&panel) => {
            play.link
                .task_board_action_bound(&panel, FullIntent::Elite(enabled));
        }
        Kind::ClaimDailyBountyToken if state.tab == Tab::Bounty => {
            play.link
                .task_board_action_bound(&panel, FullIntent::ClaimDailyBountyToken);
        }
        Kind::ConfirmShop(index) => {
            if state.shop_selection.take() == Some(index)
                && let Some(buy) = intent(&panel, &mut state.confirm, &Kind::Buy(index))
            {
                play.link.task_board_action_bound(&panel, buy);
            }
            state.dirty = true;
        }
        Kind::Close => {
            play.link.task_board_set_open(false);
            state.confirm = false;
        }
        Kind::Tab(tab) => extras::select_tab(&play.link, &mut state, tab),
        Kind::Extra(ref extra) if extra.is_free() => {
            if let extras::Action::Page(after) = extra
                && panel.fights.pending.is_none()
            {
                state.fight_cursor = *after;
            }
            extras::send(&play.link, &panel, extra);
            state.dirty = true;
        }
        Kind::Extra(ref extra) => {
            state.extra = Some(extra.clone());
            state.dirty = true;
        }
        Kind::ConfirmExtra(ref extra) if state.extra.as_ref() == Some(extra) => {
            if let extras::Action::Fight(race) = extra {
                extras::enter(&play.link, &panel, &mut state, *race);
            } else {
                extras::send(&play.link, &panel, extra);
            }
            state.extra = None;
            state.dirty = true;
        }
        Kind::Refresh if state.tab == Tab::Soulseals => {
            extras::reload_fights(&play.link, &panel, &mut state);
        }
        _ => {
            state.extra = None;
            state.choices = None;
            if let Some(intent) = intent(&panel, &mut state.confirm, &action.kind) {
                play.link.task_board_full_request(intent);
            }
            state.dirty = true;
        }
    }
}

pub fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    roots: Query<Entity, With<Root>>,
    results: Query<(Entity, &weekly_results::Dialog)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    for event in events.read() {
        if event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
            && event.key_code == KeyCode::Escape
            && !owner.input_locked()
        {
            if let Ok((root, dialog)) = results.single()
                && guard.allows(root)
            {
                dialog.dismiss(&owner);
            } else if roots.iter().any(|root| guard.allows(root))
                && !state.refuse()
                && let Some(play) = &owner.play
            {
                play.link.task_board_set_open(false);
            }
        }
    }
}
