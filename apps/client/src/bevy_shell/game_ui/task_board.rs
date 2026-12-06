//! Task Board presentation over the retained session owner.
mod delivery_market;
mod extras;
#[cfg(test)]
mod tests;
mod weekly_results;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::task_board::{self as model, FullIntent, TaskBoardPanel};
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
    Start(u8),
    Search,
    Store,
    Category,
    Buy(u16),
    ConfirmShop(u16),
    BuyTalisman,
    ConfirmTalisman,
    UpgradeTalisman(u8),
}
/// The server's accepted talisman price (`task_board_full::TALISMAN_PURCHASE_GOLD`); the
/// request never carries it, so the player confirms this amount before the purchase is sent.
const TALISMAN_PURCHASE_GOLD: u64 = 5_000;
struct Entry {
    text: String,
    action: Option<Kind>,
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
#[derive(Default)]
struct DailyClaim {
    previous_claim_at: Option<u64>,
    claimed: bool,
}

impl DailyClaim {
    fn observe(&mut self, panel: &TaskBoardPanel) {
        let Some(reply) = panel
            .weekly
            .as_ref()
            .filter(|_| panel.daily_bounty_selected)
        else {
            return;
        };
        const DAILY_CLAIM_COOLDOWN: u8 = 5;
        self.claimed |= reply.refusal == DAILY_CLAIM_COOLDOWN;
        let claim_at = reply.bounty.daily_reroll_at;
        if claim_at != 0 {
            // World reset retires the admitted session before publishing a new epoch.
            // Within one session, an advancing timestamp confirms that the reply
            // moved from the committed day's start to the next scheduled reset.
            let previous = self.previous_claim_at.replace(claim_at);
            self.claimed |= previous.is_some_and(|at| at < claim_at);
        }
    }

    fn blocker(&self, panel: &TaskBoardPanel) -> Option<&'static str> {
        if !panel.daily_bounty_selected {
            return None;
        }
        if panel
            .weekly
            .as_ref()
            .is_some_and(|reply| reply.bounty.rerolls >= model::REROLL_TOKEN_CAP)
        {
            return Some("Daily token claim unavailable: reroll token limit reached");
        }
        self.claimed
            .then_some("The daily reroll token is unavailable until the World resets")
    }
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
        Kind::Deliver(slot)
            if r.is_some_and(|r| {
                r.weekly
                    .deliveries
                    .get(usize::from(*slot))
                    .is_some_and(|t| !t.delivered && t.current >= t.required)
            }) =>
        {
            Some(FullIntent::Deliver(*slot))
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
    buy_talisman: bool,
    search: String,
    category: Option<u8>,
    fight_cursor: u16,
    restart_fights: bool,
    shop_selection: Option<u16>,
    extra: Option<extras::Action>,
    seen: Option<TaskBoardPanel>,
    daily_claim: DailyClaim,
    generation: u64,
    revision: u64,
    dirty: bool,
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<super::market::shortcut::ShortcutFocus>()
        .add_systems(Update, (keyboard, project, weekly_results::project).chain());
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
    if generation_changed || owner.play.is_none() {
        state.daily_claim = DailyClaim::default();
    }
    let panel = owner.play.as_ref().map(|p| p.link.task_board_panel());
    if let Some(panel) = &panel {
        state.daily_claim.observe(panel);
    }
    let panel = panel.filter(|p| p.open);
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
            daily_claim: std::mem::take(&mut state.daily_claim),
            ..default()
        };
    }
    if state.seen.is_none() && panel.as_ref().is_some_and(|p| p.open_weekly) {
        state.tab = Tab::Weekly;
    }
    if state.seen != panel {
        state.shop_selection = None;
        state.extra = None;
    }
    // A talisman confirmation survives a board update; it closes once no purchase is possible.
    if !panel
        .as_ref()
        .is_some_and(|panel| panel.selected && panel.weekly.is_some())
    {
        state.buy_talisman = false;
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
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(650.),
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
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            name,
            Some(Kind::Tab(tab)),
        );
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
    if state.buy_talisman && state.tab == Tab::Talisman {
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            &format!("Buy a Bounty Talisman for {TALISMAN_PURCHASE_GOLD} gold?"),
            None,
        );
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            &format!("Confirm purchase ({TALISMAN_PURCHASE_GOLD} gold)"),
            Some(Kind::ConfirmTalisman),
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
        extras::filtered(panel, state.tab, &state.search, state.category)
    } else {
        entries(panel, state.tab, state.confirm)
    };
    let daily_claim_blocker = state.daily_claim.blocker(panel);
    for mut row in rows {
        if matches!(row.action, Some(Kind::ClaimDailyBountyToken))
            && let Some(reason) = daily_claim_blocker
        {
            row.text = reason.into();
            row.action = None;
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
    if let Some(feedback) = panel.feedback {
        widget(&mut commands, &skins, frame, &state, feedback, None);
    }
    if state.tab == Tab::Weekly
        && let Some(feedback) = panel.weekly_market_feedback
    {
        widget(&mut commands, &skins, frame, &state, feedback, None);
    }
    if panel.pending {
        widget(
            &mut commands,
            &skins,
            frame,
            &state,
            "Waiting for the server",
            None,
        );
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
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 580.),
                Action {
                    generation: state.generation,
                    revision: state.revision,
                    kind,
                },
            ))
            .insert(Node {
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
    fields: Query<&bevy::text::EditableText, With<SearchField>>,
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
    match action.kind {
        Kind::Store => {
            play.link.task_board_store(&panel);
        }
        Kind::Search => {
            if let Ok(field) = fields.single() {
                state.search = field.value().to_string();
                extras::restart_filter(&play.link, &panel, &mut state);
                state.dirty = true;
            }
        }
        Kind::Category => {
            if let Ok(field) = fields.single() {
                state.search = field.value().to_string();
            }
            state.category = match state.category {
                None => Some(0),
                Some(n) if n < 5 => Some(n + 1),
                _ => None,
            };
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
        Kind::ClaimDailyBountyToken
            if state.tab == Tab::Bounty && state.daily_claim.blocker(&panel).is_none() =>
        {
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
            if let extras::Action::Page(after) = extra {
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
        Kind::BuyTalisman if panel.selected && !panel.pending && panel.weekly.is_some() => {
            state.extra = None;
            state.buy_talisman = true;
            state.dirty = true;
        }
        Kind::ConfirmTalisman => {
            // While the board waits for the server the confirmation stays open for a retry.
            if state.buy_talisman && panel.selected && !panel.pending && panel.weekly.is_some() {
                play.link.task_board_full_request(FullIntent::BuyTalisman);
                state.buy_talisman = false;
            }
            state.dirty = true;
        }
        _ => {
            state.extra = None;
            state.buy_talisman = false;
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
                && let Some(play) = &owner.play
            {
                play.link.task_board_set_open(false);
            }
        }
    }
}
