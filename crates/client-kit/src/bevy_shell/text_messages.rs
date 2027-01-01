//! OTClient screen areas over confirmed messages; chat retains its independent history.
use super::{
    game_ui::GameRegions,
    owner::HostOwner,
    ui::{Skins, sheet},
};
use crate::play::{
    PlayView,
    feature_local_text_messages::view::{LookMessage, NoticeKind},
};
use bevy::prelude::*;
use oteryn_session::ServerMessage;
use std::time::Duration;

// Measured in Tibia's own window; the areas not seen there keep pure white.
pub const STATUS: [u8; 3] = [240; 3];
const LOOK: [u8; 3] = [0, 240, 0];
pub const WARNING: [u8; 3] = [248, 96, 96];
const PRIVATE: [u8; 3] = [96, 248, 248];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Loot,
    Top,
    Look,
    Center,
    Bottom,
    Private,
    WorldInfo,
}
impl Area {
    pub const ALL: [Self; 7] = [
        Self::Top,
        Self::Look,
        Self::Center,
        Self::Bottom,
        Self::Private,
        Self::Loot,
        Self::WorldInfo,
    ];
}
#[derive(Component)]
pub struct ScreenArea(pub Area);
#[derive(Component)]
pub struct TrackedDropAlert;
pub struct ScreenMessage {
    pub text: String,
    pub colour: [u8; 3],
    expires: Duration,
    pub kind: Option<NoticeKind>,
}
#[derive(Resource, Default)]
pub struct ScreenMessages {
    slots: [Option<ScreenMessage>; Area::ALL.len()],
    tracked_drop: Option<(String, Duration)>,
    pub generation: Option<u64>,
    dismissals: u64,
    pub last_sequence: Option<u64>,
    namespace: u64,
    chat_cursor: Option<(u64, u64)>,
    last_look: Option<u64>,
    item_notices: [Option<String>; 5],
    deaths: u64,
    /// The last status text was a loot report that the next one goes on with.
    loot_continues: bool,
}

// Lua's #text counts UTF-8 bytes. This fork uses 50 ms/byte with a four-second minimum.
pub fn visible_time(text: &str) -> Duration {
    Duration::from_millis(
        u64::try_from(text.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(50)
            .max(4000),
    )
}
impl ScreenMessages {
    pub fn show(&mut self, area: Area, text: &str, colour: [u8; 3], now: Duration) {
        self.slots[area as usize] = Some(ScreenMessage {
            text: text.into(),
            kind: None,
            colour,
            expires: now.saturating_add(visible_time(text)),
        });
    }
    pub fn visible(&self, area: Area, now: Duration) -> Option<&ScreenMessage> {
        self.slots[area as usize]
            .as_ref()
            .filter(|message| now < message.expires)
    }
    pub fn observe(&mut self, view: &PlayView, now: Duration) {
        let namespace = view.screen_message_controls().3;
        if self.namespace != namespace {
            self.namespace = namespace;
            self.last_sequence = None;
            self.slots = default();
            self.tracked_drop = None;
            self.loot_continues = false;
        }
        for message in view.server_messages() {
            if self
                .last_sequence
                .is_some_and(|last| message.server_sequence <= last)
            {
                continue;
            }
            self.last_sequence = Some(message.server_sequence);
            use std::borrow::Cow;
            let (area, text, colour) = match &message.value {
                ServerMessage::StatusText(text) => {
                    use crate::play::feature_local_text_messages::view as loot;
                    let further = std::mem::take(&mut self.loot_continues);
                    if let Some(report) = loot::localized_loot(text) {
                        self.loot_continues = loot::loot_continues(text);
                        (Area::Loot, Cow::Owned(report), [255; 3])
                    } else if further {
                        self.loot_continues = loot::loot_continues(text);
                        let items = loot::localized_loot_items(text);
                        let start = self.slots[Area::Loot as usize].as_ref();
                        let report =
                            start.map_or(items.clone(), |start| format!("{} {items}", start.text));
                        (Area::Loot, Cow::Owned(report), [255; 3])
                    } else {
                        (Area::Bottom, Cow::Borrowed(text.as_str()), STATUS)
                    }
                }
                ServerMessage::Warning(text) => {
                    (Area::Center, Cow::Borrowed(text.as_str()), WARNING)
                }
                ServerMessage::Advance(text) => (Area::Top, Cow::Borrowed(text.as_str()), [255; 3]),
                ServerMessage::BossDefeated(creature) => (
                    Area::Top,
                    Cow::Owned(oteryn_client_ui::boss_defeated::defeat_text(creature)),
                    [255; 3],
                ),
                ServerMessage::PartyLoot(_) | ServerMessage::LeaderMonsterKilled { .. } => continue,
            };
            self.show(area, &text, colour, now);
        }
    }
    /// The reference says it in the centre line unless a message is there (`displayDeadMessage`).
    fn observe_death(&mut self, view: &PlayView, now: Duration) {
        let deaths = view.death_sequence();
        if deaths > self.deaths && self.visible(Area::Top, now).is_none() {
            self.show(Area::Top, tr!("You are dead."), [255; 3], now);
        }
        self.deaths = deaths;
    }
    pub fn observe_look(&mut self, message: &LookMessage, now: Duration) {
        if self.last_look != Some(message.receipt) {
            self.show(Area::Look, &message.text, LOOK, now);
            self.last_look = Some(message.receipt);
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<ScreenMessages>()
        .add_systems(Startup, setup.after(super::game_ui::setup))
        .add_systems(
            Update,
            (
                bind_alert_dismissals.before(super::input::RouteInput),
                (project, loot::project, hide_empty, outline::follow).chain(),
            ),
        );
}
#[cfg(any(test, feature = "test-support"))]
pub fn install_test_presenter(app: &mut App) {
    app.init_resource::<ScreenMessages>()
        .add_systems(Update, project);
}

// Attach the view's counter once when the connection is presented to the shell.
pub fn bind_alert_dismissals(owner: NonSend<HostOwner>, mut generation: Local<Option<u64>>) {
    let Some(play) = &owner.play else {
        *generation = None;
        return;
    };
    let current = Some(owner.generation());
    if *generation != current {
        play.view.bind_tracked_drop_dismissals(&play.link);
        *generation = current;
    }
}

/// `textmessage.otui`: one column in the middle of the map holds the look, loot, event and
/// warning lines; a private message stands between it and the top, the status line at the bottom.
pub fn setup(mut commands: Commands, skins: Res<Skins>, regions: Res<GameRegions>) {
    let mut line = |name: &'static str, node: Node| {
        commands
            .spawn((
                oteryn_client_ui_bevy::text(
                    "",
                    oteryn_client_ui_bevy::font(skins.font.clone(), false),
                ),
                sheet::styled(
                    name,
                    Node {
                        max_width: percent(100.),
                        display: Display::None,
                        flex_shrink: 0.,
                        ..node
                    },
                ),
            ))
            .insert((
                TextLayout::justify(Justify::Center),
                bevy::text::LineHeight::Px(super::text_outline::LINE_PX),
            ))
            .id()
    };
    let areas = Area::ALL.map(|area| {
        let (name, node) = match area {
            Area::Private => ("text_messages.private", Node::default()),
            Area::WorldInfo => (
                "text_messages.world",
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(10.),
                    width: percent(80.),
                    top: percent(6.),
                    ..default()
                },
            ),
            Area::Bottom => (
                "text_messages.status",
                Node {
                    position_type: PositionType::Absolute,
                    margin: UiRect::horizontal(auto()),
                    ..default()
                },
            ),
            Area::Look | Area::Loot | Area::Top | Area::Center => {
                ("text_messages.line", Node::default())
            }
        };
        (area, line(name, node))
    });
    let tracked_drop = line("text_messages.drop", Node::default());
    for (area, entity) in areas {
        commands.entity(entity).insert(ScreenArea(area));
    }
    commands
        .entity(tracked_drop)
        .insert((TrackedDropAlert, sheet::text_color("text_messages.drop")));
    let mut column = |flex_grow: f32| {
        commands
            .spawn((
                Pickable::IGNORE,
                sheet::styled(
                    "text_messages.column",
                    Node {
                        width: percent(100.),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        flex_basis: if flex_grow > 0. { px(0.) } else { auto() },
                        flex_grow,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ))
            .id()
    };
    let (above, centre, below) = (column(1.), column(0.), column(1.));
    let place = |wanted: Area| {
        areas
            .iter()
            .filter(move |(area, _)| *area == wanted)
            .map(|(_, entity)| *entity)
    };
    let screen = commands
        .spawn((
            Pickable::IGNORE,
            GlobalZIndex(30),
            sheet::styled(
                "text_messages.screen",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(regions.world).add_child(screen);
    let lines: Vec<_> = areas
        .iter()
        .map(|(_, line)| *line)
        .chain([tracked_drop])
        .collect();
    let copies = outline::copies(&mut commands, &skins, &lines);
    commands
        .entity(screen)
        .add_children(&copies)
        .add_children(&[above, centre, below]);
    for entity in place(Area::Private) {
        commands.entity(above).add_children(&[entity, tracked_drop]);
    }
    for area in [Area::Look, Area::Loot, Area::Top, Area::Center] {
        for entity in place(area) {
            commands.entity(centre).add_child(entity);
        }
    }
    for area in [Area::WorldInfo, Area::Bottom] {
        for entity in place(area) {
            commands.entity(screen).add_child(entity);
        }
    }
}

/// A line over the map.
pub type Line = Or<(With<ScreenArea>, With<TrackedDropAlert>)>;

/// An empty line takes no room, so the other lines of its column stay in the middle.
fn hide_empty(mut lines: Query<(&Text, &mut Node), Line>) {
    for (text, mut node) in &mut lines {
        let display = if text.0.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
}

pub fn project(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut state: ResMut<ScreenMessages>,
    mut texts: Query<(&ScreenArea, &mut Text, &mut TextColor), Without<TrackedDropAlert>>,
    mut drop_alerts: Query<&mut Text, With<TrackedDropAlert>>,
) {
    let now = time.elapsed();
    let (banners, popups) = if let Some(play) = &owner.play {
        let generation = Some(owner.generation());
        let (banners, popups, dismissals, _) = play.view.screen_message_controls();
        if state.generation != generation {
            *state = ScreenMessages {
                generation,
                ..default()
            };
        }
        state.observe(&play.view, now);
        state.observe_death(&play.view, now);
        let (reset, notices) = play.link.take_screen_notices(&mut state.chat_cursor);
        if reset
            && state.slots[Area::Private as usize]
                .as_ref()
                .is_some_and(|slot| slot.kind == Some(NoticeKind::Private))
        {
            state.slots[Area::Private as usize] = None;
        }
        for notice in notices {
            if !notice.kind.visible(&owner.settings.preferences) {
                continue;
            }
            let (area, colour) = match notice.kind {
                NoticeKind::Private => (Area::Private, PRIVATE),
                NoticeKind::WorldInfo => (Area::WorldInfo, [255; 3]),
                _ => (Area::Bottom, STATUS),
            };
            state.show(area, &notice.text, colour, now);
            if let Some(slot) = &mut state.slots[area as usize] {
                slot.kind = Some(notice.kind);
            }
        }
        if let Some(message) = play.link.look_message() {
            state.observe_look(&message, now);
        }
        let item_notices = play.link.item_notices();
        for (now_told, told) in item_notices.iter().zip(state.item_notices.clone()) {
            if let Some(text) = now_told
                .as_ref()
                .filter(|text| Some(*text) != told.as_ref())
            {
                state.show(Area::Bottom, text, STATUS, now);
            }
        }
        state.item_notices = item_notices;
        if state.dismissals != dismissals {
            state.slots = default();
            state.tracked_drop = None;
            state.dismissals = dismissals;
        }
        if owner.settings.preferences.game_window.messages
            && state
                .tracked_drop
                .as_ref()
                .is_none_or(|(_, expires)| now >= *expires)
            && let Some(text) = play.link.take_tracked_drop_alert()
        {
            let expires = now.saturating_add(visible_time(&text));
            state.tracked_drop = Some((text, expires));
        }
        let feedback = play.view.take_minimap_feedback();
        if !feedback.is_empty() {
            state.show(Area::Bottom, &feedback, STATUS, now);
        }
        if banners && owner.settings.preferences.game_window.messages {
            if let Some(receipts) = play.link.take_live_receipt_results() {
                state.show(Area::Bottom, &receipts, STATUS, now);
            }
        } else if owner.settings.preferences.panel_visible("chat") {
            play.link.present_receipt_results_in_chat();
        }
        (banners, popups)
    } else {
        *state = ScreenMessages::default();
        (false, false)
    };
    let alert = state
        .tracked_drop
        .as_ref()
        .filter(|(_, expires)| now < *expires && owner.settings.preferences.game_window.messages)
        .map_or("", |(text, _)| text.as_str());
    for mut text in &mut drop_alerts {
        if text.0 != alert {
            text.0 = alert.into();
        }
    }
    for (area, mut text, mut colour) in &mut texts {
        let enabled = match area.0 {
            Area::Loot => continue,
            Area::Top | Area::Bottom | Area::WorldInfo => banners,
            Area::Center => popups,
            Area::Look => true,
            Area::Private => owner.settings.preferences.game_window.private_messages,
        };
        let message = state.visible(area.0, now).filter(|message| {
            enabled
                && owner.settings.preferences.game_window.messages
                && message
                    .kind
                    .is_none_or(|kind| kind.visible(&owner.settings.preferences))
        });
        let value = message.map_or("", |message| message.text.as_str());
        if text.0 != value {
            text.0 = value.into();
        }
        if let Some(message) = message {
            let [r, g, b] = message.colour;
            colour.0 = Color::srgb_u8(r, g, b);
        }
    }
}

pub mod loot;
pub mod outline;
