//! Task Board presentation over the retained session owner.
#[cfg(test)]
mod batch23_preferences;
#[cfg(test)]
mod batch28_daily_token;
#[cfg(test)]
mod batch34_results;
mod delivery_market;
mod extras;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::delivery_market::click_delivery_market_fixture;
mod weekly_results;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
    parts::{LocalPicture, Picture, picture},
    window_focus::{DefaultButton, KeepFocus},
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::task_board::{
    self as model, FullIntent, TaskBoardPanel, WeeklyDeliveryConfirmation,
};
use oteryn_client_ui_bevy as source;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Bounty,
    Weekly,
    Shop,
    Talisman,
    Preferences,
    Soulseals,
}
/// The one list of choices that hangs open under its button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choices {
    Category,
    Difficulty,
}
#[derive(Clone)]
enum Kind {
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
    Start(u8),
    Store,
    Open(Choices),
    Category(Option<u8>),
    /// The creature list whose choices are shown.
    List(u8),
    Buy(u16),
    ConfirmShop(u16),
    UpgradeTalisman(u8),
}
struct Entry {
    text: String,
    action: Option<Kind>,
    /// The delivered item, named by its number until the server has told its name.
    delivery_market: Option<u32>,
}
fn entry(rows: &mut Vec<Entry>, text: impl Into<String>, action: Option<Kind>) {
    rows.push(Entry {
        text: text.into(),
        action,
        delivery_market: None,
    });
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
fn unopened(b: &model::task_board::full::Bounty) -> bool {
    b.selected == 0 && b.offers.is_empty() && b.active.is_none()
}
include!("task_board/entries.rs");
fn intent(panel: &TaskBoardPanel, confirm: &mut bool, kind: &Kind) -> Option<FullIntent> {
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
        Kind::Start(value) if r.is_some_and(|r| !r.weekly.started) => {
            Some(FullIntent::StartWeekly(*value))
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
struct Root;
#[derive(Component)]
struct SearchField(Tab);
#[derive(Component)]
struct Action {
    generation: u64,
    revision: u64,
    kind: Kind,
}
#[derive(Resource, Default)]
struct State {
    tab: Tab,
    confirm: bool,
    search: String,
    category: Option<u8>,
    choices: Option<Choices>,
    list: u8,
    names: std::collections::BTreeMap<u32, String>,
    fight_cursor: u16,
    restart_fights: bool,
    shop_selection: Option<u16>,
    delivery: Option<WeeklyDeliveryConfirmation>,
    extra: Option<extras::Action>,
    seen: Option<TaskBoardPanel>,
    generation: u64,
    revision: u64,
    dirty: bool,
}
impl State {
    /// Answers an open question with No.
    fn refuse(&mut self) -> bool {
        let open = std::mem::take(&mut self.confirm)
            | self.shop_selection.take().is_some()
            | self.delivery.take().is_some()
            | self.extra.take().is_some();
        self.dirty |= open;
        open
    }
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<super::market::shortcut::ShortcutFocus>()
        .add_systems(
            Update,
            (keyboard, extras::search, project, weekly_results::project).chain(),
        );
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
    if state.seen == panel && !generation_changed && !state.dirty {
        return;
    }
    let draft = edits
        .single()
        .ok()
        .filter(|(field, _)| field.0 == state.tab && owner.generation() == state.generation)
        .map(|(_, edit)| edit.value().to_string());
    for root in &roots {
        commands.entity(root).despawn();
    }
    if generation_changed || panel.is_none() {
        *state = State {
            names: std::mem::take(&mut state.names),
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
    if state.seen != panel {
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
    let Some(panel) = &state.seen else {
        return;
    };
    let root = commands
        .spawn((
            Root,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("task_board"),
            GlobalZIndex(159),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let frame = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            bevy::input_focus::tab_navigation::TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(1000.),
                max_width: percent(96.),
                max_height: percent(92.),
                padding: UiRect {
                    top: px(25.),
                    bottom: px(10.),
                    left: px(10.),
                    right: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("task_board", 0),
        ))
        .id();
    commands.entity(root).add_child(frame);
    source::dialog_caption(&mut commands, frame, "Task Board", skins.font.clone());
    for (name, tab) in [
        ("Bounty Tasks", Tab::Bounty),
        ("Weekly", Tab::Weekly),
        ("Shop", Tab::Shop),
        ("Bounty Talisman", Tab::Talisman),
        ("Preferred / unwanted", Tab::Preferences),
        ("Soulseals", Tab::Soulseals),
    ] {
        let file = match tab {
            Tab::Bounty => Some("images/taskboard/icon-bountytasks.png"),
            Tab::Weekly => Some("images/taskboard/icon-weeklytasks.png"),
            Tab::Shop => Some("images/taskboard/icon-huntingtaskshop.png"),
            Tab::Talisman | Tab::Preferences | Tab::Soulseals => None,
        };
        let entity = widget(
            &mut commands,
            &skins,
            frame,
            &state,
            name,
            Some(Kind::Tab(tab)),
        );
        if let Some(file) = file {
            let icon = Picture::Local(LocalPicture::whole(file, 32, 32), Box::default());
            let icon = picture(&mut commands, &skins, entity, &icon, 32.);
            commands.entity(entity).insert_children(0, &[icon]);
        }
    }
    if let Some(extra) = &state.extra {
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            &extras::summary(panel, extra),
            None,
        );
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            "Confirm",
            Some(Kind::ConfirmExtra(extra.clone())),
        );
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            "Cancel",
            Some(Kind::Cancel),
        );
    }
    extras::shop_confirmation(&mut commands, &skins, frame, &state, panel);
    extras::delivery_confirmation(&mut commands, &skins, frame, &state);
    widget(
        &mut commands,
        &skins,
        frame,
        &state,
        "Task Store offers",
        Some(Kind::Store),
    );
    extras::search_controls(
        &mut commands,
        &skins,
        frame,
        &state,
        draft.as_deref().unwrap_or(&state.search),
    );
    let rows = if matches!(state.tab, Tab::Preferences | Tab::Soulseals) {
        extras::filtered(panel, state.tab, &state.search, state.category, state.list)
    } else {
        let mut rows = entries(panel, state.tab, state.confirm);
        rows.retain(|row| {
            state.choices == Some(Choices::Difficulty)
                || !matches!(row.action, Some(Kind::Difficulty(_)))
        });
        rows
    };
    let feedback = panel.feedback().filter(|feedback| {
        !rows
            .iter()
            .any(|row| row.action.is_none() && row.text == *feedback)
    });
    for mut row in rows {
        if let Some(id) = row.delivery_market
            && let Some(name) = state.names.get(&id)
        {
            row.text = row.text.replacen(&format!("Item {id}"), name, 1);
        }
        let entity = widget(
            &mut commands,
            &skins,
            frame,
            &state,
            &row.text,
            row.action.filter(|_| panel.selected && !panel.pending),
        );
        delivery_market::attach(&mut commands, entity, &state, row.delivery_market, panel);
    }
    if let Some(feedback) = feedback {
        widget(&mut commands, &skins, frame, &state, feedback, None);
    }
    if state.tab == Tab::Weekly
        && let Some(feedback) = panel.weekly_market_feedback
    {
        widget(&mut commands, &skins, frame, &state, feedback, None);
    }
    widget(
        &mut commands,
        &skins,
        frame,
        &state,
        "Refresh",
        (!panel.pending && panel.selected).then_some(Kind::Refresh),
    );
    widget(
        &mut commands,
        &skins,
        frame,
        &state,
        "Close",
        Some(Kind::Close),
    );
}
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
                source::button(skins.buttons.clone(), 580.),
                Action {
                    generation: state.generation,
                    revision: state.revision,
                    kind,
                },
            ))
            .try_insert(Node {
                width: percent(100.),
                min_height: px(24.),
                height: Val::Auto,
                flex_shrink: 0.,
                padding: px(3.).all(),
                ..default()
            })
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
            .id()
    };
    commands.entity(parent).add_child(entity);
    entity
}

fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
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
    if !matches!(action.kind, Kind::ConfirmShop(_)) {
        state.shop_selection = None;
    }
    if !matches!(action.kind, Kind::ConfirmDeliver) {
        state.delivery = None;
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
            extras::restart_filter(&play.link, &panel, &mut state);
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
        Kind::Extra(ref extra) => {
            state.extra = Some(extra.clone());
            state.dirty = true;
        }
        Kind::ConfirmExtra(ref extra) if state.extra.as_ref() == Some(extra) => {
            if let extras::Action::Page(after) = extra
                && panel.fights.pending.is_none()
            {
                state.fight_cursor = *after;
            }
            extras::send(&play.link, &panel, extra);
            state.extra = None;
            state.dirty = true;
        }
        Kind::Refresh if state.tab == Tab::Soulseals => {
            state.fight_cursor = 0;
            play.link.soulseal_catalogue_request(0);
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

fn keyboard(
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
            && !owner.modal_active()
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
