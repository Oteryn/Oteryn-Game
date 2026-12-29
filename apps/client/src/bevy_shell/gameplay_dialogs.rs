//! Generation-bound Bevy presentation for existing logout and world-context owners.
use super::{
    game_ui::{item_details, party, rule_violation},
    owner::{HostOwner, Phase},
};
use bevy::{
    input_focus::{FocusCause, InputFocus, tab_navigation::TabGroup},
    prelude::*,
    ui_widgets::Activate,
};
use oteryn_client_ui::world_interaction::menu::{Menu, Target};
use oteryn_client_ui_bevy as source;
use oteryn_renderer::TileCoord;

#[derive(Default)]
pub(super) struct Dialogs {
    next: u64,
    pending: Option<Request>,
}
struct Request {
    id: u64,
    generation: u64,
    content: Content,
    rotation: Option<(
        TileCoord,
        oteryn_session::world_context::world_object::UseTarget,
    )>,
    extras: StateEntries,
}
struct AttackChoice {
    position: oteryn_session::ActorPosition,
    target: oteryn_session::EntityRef,
    attacking: bool,
    from_row: bool,
}

enum Content {
    Logout,
    StalledLogout(std::time::Instant),
    /// chsw (capability 512): the Change Channel window, its confirmation and its errors.
    ChannelSwitch,
    Context {
        menu: Option<Box<Menu>>,
        party: Option<Box<party::Target>>,
        inspection: Option<(TileCoord, oteryn_session::EntityRef)>,
        report: Option<Box<rule_violation::Target>>,
        trade: Option<(TileCoord, oteryn_session::EntityRef)>,
        browse: Option<(TileCoord, i16)>,
        marker: Option<Box<viewport_marker::Target>>,
        npc: Option<(TileCoord, oteryn_session::EntityRef)>,
        /// The name of the clicked player other than the own character.
        player: Option<String>,
        /// The clicked opponent and the attack state displayed when the menu opened.
        attack: Option<Box<AttackChoice>>,
        follow: Option<Box<oteryn_session::EntityRef>>,
    },
}
#[derive(Clone, Copy, Component)]
enum Choice {
    ForceLogout,
    Cancel,
    Logout,
    SwitchRow([u8; 16]),
    SwitchConfirm,
    SwitchBack,
    Context(usize),
    Inspect,
    Invite,
    Party,
    Report,
    Trade,
    Browse,
    MarkTile,
    Talk,
    NpcTrade,
    Rotate,
    RotateItem,
    Wrap,
    Attack,
    Follow,
    Message,
    Vip,
    Ignore,
    CopyName,
    StopFollow,
    JoinParty,
    RevokeInvitation,
    PassLeadership,
    InviteChat,
    ExcludeChat,
    Customise,
    Mount,
    LeaveParty,
    SharedExperience,
}
impl Dialogs {
    pub fn active(&self) -> bool {
        self.pending.is_some()
    }
    /// A logout question or the offer to end a stalled logout is open.
    pub fn logout_open(&self) -> bool {
        self.pending.as_ref().is_some_and(|request| {
            matches!(request.content, Content::Logout | Content::StalledLogout(_))
        })
    }
    pub fn clear(&mut self) {
        self.pending = None;
    }
    /// The player name of the pending context menu `id`.
    fn context_player_name(&self, id: u64) -> Option<String> {
        let request = self.pending.as_ref().filter(|request| request.id == id)?;
        if let Some(name) = &request.extras.npc_name {
            return Some(name.clone());
        }
        match request {
            Request {
                content:
                    Content::Context {
                        player: Some(name), ..
                    },
                ..
            } => Some(name.clone()),
            _ => None,
        }
    }
    fn open(&mut self, generation: u64, content: Content) {
        let Some(id) = self.next.checked_add(1) else {
            self.clear();
            return;
        };
        self.next = id;
        self.pending = Some(Request {
            id,
            generation,
            content,
            rotation: None,
            extras: StateEntries::default(),
        });
    }
}
impl HostOwner {
    pub(super) fn request_logout_confirmation(&mut self) {
        self.request_logout_confirmation_at(std::time::Instant::now());
    }
    fn request_logout_confirmation_at(&mut self, now: std::time::Instant) {
        if self.phase == Phase::Playing
            && let Some(play) = &self.play
        {
            let content = play
                .link
                .stalled_logout(now)
                .map_or(Content::Logout, Content::StalledLogout);
            self.dialogs.open(self.generation(), content);
        }
    }
    pub(super) fn request_channel_switch(&mut self) {
        if let Some(play) = &self.play {
            play.link.channel_switch_open();
            self.dialogs.open(self.generation(), Content::ChannelSwitch);
        }
    }
    /// Cancels the open channel dialog; `false` when another dialog or none is open.
    pub(super) fn cancel_channel_switch(&mut self) -> bool {
        let Some(id) = self
            .dialogs
            .pending
            .as_ref()
            .filter(|request| matches!(request.content, Content::ChannelSwitch))
            .map(|request| request.id)
        else {
            return false;
        };
        self.choose_dialog(id, Choice::Cancel);
        true
    }
    /// Gate the house furniture actions offered for the clicked object or item.
    fn furniture(&self, menu: Option<&Menu>) -> (bool, bool) {
        let Some(play) = self.play.as_ref().filter(|_| {
            menu.is_some_and(|menu| matches!(menu.target, Target::Item(_) | Target::Object(_)))
        }) else {
            return (false, false);
        };
        let rotation = play.link.house_rotation_panel();
        let wrap = play.link.house_furniture_panel();
        (
            rotation.selected && !rotation.pending,
            wrap.selected && !wrap.pending,
        )
    }
    fn choose_dialog(&mut self, id: u64, choice: Choice) -> bool {
        if self
            .dialogs
            .pending
            .as_ref()
            .is_none_or(|request| request.id != id)
        {
            return false;
        }
        let Some(request) = self.dialogs.pending.take() else {
            return false;
        };
        self.pointer_context_closed();
        if request.generation != self.generation()
            || self.phase != Phase::Playing
            || self.play.is_none()
        {
            return false;
        }
        if matches!(request.content, Content::ChannelSwitch) {
            return self.choose_channel_switch(request, choice);
        }
        match (request.content, choice) {
            (
                Content::Context {
                    marker: Some(target),
                    ..
                },
                Choice::MarkTile,
            ) => target.open_editor(self),
            (
                Content::Context {
                    inspection: Some((tile, entity)),
                    ..
                },
                Choice::Inspect,
            ) => item_details::inspect_player(self, tile, entity),
            (
                Content::Context {
                    trade: Some((tile, target)),
                    ..
                },
                Choice::Trade,
            ) => {
                if self.modal_active() {
                    return false;
                }
                self.play.as_ref().is_some_and(|play| {
                    !play.view.gameplay_input_blocked(&play.link)
                        && play.view.player_trade_context_target(tile) == Some(target)
                        && play.link.player_trade_choose_partner(target)
                })
            }
            (
                Content::Context {
                    browse: Some((tile, floor)),
                    ..
                },
                Choice::Browse,
            ) => {
                // OTClient sends the request at once; the reply opens the window.
                if self.modal_active() {
                    return false;
                }
                self.play.as_ref().is_some_and(|play| {
                    if play.view.gameplay_input_blocked(&play.link)
                        || floor != play.view.satellite_player().2
                    {
                        return false;
                    }
                    let mut panel = play.link.browse_field_panel();
                    (panel.x, panel.y, panel.floor) = (tile.x, tile.y, floor);
                    let Some(command) = oteryn_client_ui::browse_field::open(&mut panel) else {
                        return false;
                    };
                    play.link.browse_field_request(command.payload);
                    true
                })
            }
            (
                Content::Context {
                    npc: Some((tile, entity)),
                    ..
                },
                Choice::Talk | Choice::NpcTrade,
            ) => npc::talk(self, tile, entity, matches!(choice, Choice::NpcTrade)),
            (_, Choice::Cancel | Choice::CopyName) => true,
            (
                Content::Context {
                    attack: Some(attack),
                    ..
                },
                Choice::Attack,
            ) => self.play.as_ref().is_some_and(|play| {
                let AttackChoice {
                    position,
                    target,
                    attacking,
                    from_row,
                } = *attack;
                let tile = TileCoord::new(position.x, position.y);
                if play.view.gameplay_input_blocked(&play.link)
                    || (!from_row
                        && play.view.world_context_target(tile) != Some(Target::Creature(target)))
                    || play.view.row_attack_target(target, &play.link)
                        != Some((position, attacking))
                {
                    return false;
                }
                #[cfg(test)]
                tests::publish_after_attack_validation();
                play.link
                    .request_positioned_combat(target, attacking, Some(position))
            }),
            (
                Content::Context {
                    follow: Some(target),
                    ..
                },
                Choice::Follow,
            ) => {
                if self.modal_active() {
                    return false;
                }
                self.play
                    .as_mut()
                    .is_some_and(|play| play.view.follow_context(&play.link, *target))
            }
            (
                Content::Context {
                    player: Some(name), ..
                },
                Choice::Message | Choice::Vip | Choice::Ignore,
            ) => self.play.as_ref().is_some_and(|play| {
                if play.view.gameplay_input_blocked(&play.link) {
                    return false;
                }
                match choice {
                    Choice::Message => play.link.chat_open_conversation(&name),
                    Choice::Vip => {
                        play.link
                            .vip_request(oteryn_client_ui::vip::Intent::Add(name));
                        true
                    }
                    _ => {
                        play.link.chat_communication(
                            Some(oteryn_client_ui::chat::CommunicationList::Ignore),
                            &name,
                            true,
                        );
                        true
                    }
                }
            }),
            (Content::StalledLogout(sent), Choice::ForceLogout)
                if self
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.force_disconnect(sent)) =>
            {
                if let Some(end) = self
                    .play
                    .as_mut()
                    .and_then(|play| play.view.tick(&play.link).err())
                {
                    self.finish_play(end);
                }
                true
            }
            (Content::Logout, Choice::Logout) => self.play.as_mut().is_some_and(|play| {
                play.view.logout(&play.link);
                true
            }),
            (
                Content::Context {
                    menu: Some(menu), ..
                },
                Choice::Context(index),
            ) => self.play.as_ref().is_some_and(|play| {
                menu.entries.get(index).is_some_and(|(_, action)| {
                    play.view.world_context_choose(&play.link, &menu, *action)
                })
            }),
            (
                Content::Context {
                    party: Some(target),
                    ..
                },
                Choice::Invite,
            ) => party::invite(self, &target),
            (Content::Context { party: Some(_), .. }, Choice::Party) => {
                if self.modal_active() {
                    return false;
                }
                self.play.as_ref().is_some_and(|play| {
                    if play.view.gameplay_input_blocked(&play.link) {
                        return false;
                    }
                    play.link.open_party();
                    true
                })
            }
            (
                Content::Context {
                    report: Some(target),
                    ..
                },
                Choice::Report,
            ) => rule_violation::open(self, &target),
            (Content::Context { .. }, Choice::RotateItem) => {
                if self.modal_active() {
                    return false;
                }
                self.play.as_ref().is_some_and(|play| {
                    !play.view.gameplay_input_blocked(&play.link)
                        && request.rotation.as_ref().is_some_and(|(tile, target)| {
                            play.view.world_rotate_target(*tile).as_ref() == Some(target)
                                && play.link.item_rotate(target)
                        })
                })
            }
            (Content::Context { menu, .. }, Choice::Rotate | Choice::Wrap) => {
                let (rotate, wrap) = self.furniture(menu.as_deref());
                if self.modal_active() {
                    return false;
                }
                self.play.as_ref().is_some_and(|play| {
                    if play.view.gameplay_input_blocked(&play.link) {
                        return false;
                    }
                    match choice {
                        Choice::Rotate if rotate => {
                            let Some(menu) = menu else {
                                return false;
                            };
                            if !menu.tile.is_some_and(|tile| {
                                play.view
                                    .world_context(tile, &play.link)
                                    .is_some_and(|current| {
                                        current.target == menu.target
                                            && current.binding == menu.binding
                                    })
                            }) {
                                return false;
                            }
                            match &menu.target {
                                Target::Object(target) => {
                                    return play.link.rotate_house_context(target);
                                }
                                Target::Item(handle) if play.link.item_rotate_available() => {
                                    use oteryn_session::world_context::world_object::UseTarget;
                                    return play.link.item_rotate(&UseTarget::Item(*handle));
                                }
                                _ => play.link.house_rotation_open(),
                            }
                        }
                        Choice::Wrap if wrap => {
                            play.link
                                .open_house_furniture(menu.as_ref().map(|menu| &menu.target));
                        }
                        _ => return false,
                    }
                    true
                })
            }
            (
                Content::Context { .. },
                Choice::StopFollow
                | Choice::JoinParty
                | Choice::RevokeInvitation
                | Choice::PassLeadership
                | Choice::InviteChat
                | Choice::ExcludeChat
                | Choice::Customise
                | Choice::Mount
                | Choice::LeaveParty
                | Choice::SharedExperience,
            ) => request.extras.choose(self, choice),
            _ => false,
        }
    }
}
#[derive(Component)]
struct Overlay;
#[derive(Component)]
pub(super) struct Reply {
    id: u64,
    choice: Choice,
}
impl Reply {
    pub(super) fn confirms_logout(&self) -> bool {
        matches!(self.choice, Choice::Logout)
    }
}
#[derive(Resource)]
struct Skin {
    buttons: source::ButtonImages,
    frame: Handle<Image>,
    font: Handle<Font>,
    checked: Handle<Image>,
    unchecked: Handle<Image>,
}

#[derive(Component)]
pub(super) struct PremiumLootControl;

fn project_quick_loot_premium(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut refresh: Local<Option<(u64, std::time::Duration)>>,
    mut controls: Query<&mut Node, With<PremiumLootControl>>,
) {
    let Some(play) = &owner.play else {
        *refresh = None;
        return;
    };
    if controls.is_empty() {
        *refresh = None;
        return;
    }
    let (selected, premium) = play.link.quick_loot_premium();
    let now = time.elapsed();
    if selected
        && premium.is_none()
        && refresh.is_none_or(|(generation, last)| {
            generation != owner.generation()
                || now.saturating_sub(last) >= std::time::Duration::from_secs(10)
        })
    {
        play.link.premium_overview_refresh();
        *refresh = Some((owner.generation(), now));
    }
    let display = if !selected || premium == Some(true) {
        Display::Flex
    } else {
        Display::None
    };
    for mut control in &mut controls {
        if control.display != display {
            control.display = display;
        }
    }
}

fn refresh_house_auction(owner: NonSend<HostOwner>) {
    if let Some(play) = &owner.play {
        play.link.refresh_house_auction_after_bid();
    }
}

const DIALOG_LAYER: i32 = 160;

pub(super) fn install(app: &mut App) {
    app.add_message::<bevy::window::WindowResized>()
        .add_systems(Startup, setup)
        .add_systems(PostUpdate, close_context_on_resize)
        .add_systems(Update, (escape.after(super::input::route), project).chain())
        .add_systems(
            PostUpdate,
            (
                project_quick_loot_premium.before(bevy::ui::UiSystems::Prepare),
                refresh_house_auction,
            ),
        )
        .init_resource::<scale::ModuleScale>()
        .add_systems(Update, (art::project, popup::layout, scale::zoom))
        .add_systems(
            PostUpdate,
            scale::apply
                .after(oteryn_client_ui_bevy::TypographyApplied)
                .before(bevy::ui::UiSystems::Prepare),
        );
}
fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    assets: Res<AssetServer>,
    fallback: Option<Res<crate::bevy_shell::BuiltInFont>>,
) {
    commands.insert_resource(Skin {
        buttons: crate::bevy_shell::ui::classic_buttons(&mut images),
        frame: assets.load("images/skin/classic/dialog-frame-borderimage.png"),
        font: crate::bevy_shell::ui_font(&assets, fallback.is_some()),
        checked: assets.load("images/skin/classic/checkbox-checked.png"),
        unchecked: assets.load("images/skin/classic/checkbox-unchecked.png"),
    });
    commands.spawn((
        Overlay,
        super::game_ui::GameModal,
        GlobalZIndex(DIALOG_LAYER),
        Node {
            width: percent(100.),
            height: percent(100.),
            position_type: PositionType::Absolute,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            display: Display::None,
            ..default()
        },
        BackgroundColor(Color::srgba(0., 0., 0., 0.45)),
    ));
}
/// OTClient closes an open popup menu when the window is resized.
fn close_context_on_resize(
    mut resized: MessageReader<bevy::window::WindowResized>,
    mut owner: NonSendMut<HostOwner>,
) {
    if resized.read().count() > 0
        && owner
            .dialogs
            .pending
            .as_ref()
            .is_some_and(|request| matches!(request.content, Content::Context { .. }))
    {
        owner.dialogs.clear();
        owner.pointer_context_closed();
    }
}
fn escape(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    mut owner: NonSendMut<HostOwner>,
    modal: super::game_ui::modal::ModalGuard,
    overlays: Query<Entity, With<Overlay>>,
) {
    if !overlays.iter().any(|entity| modal.allows(entity)) {
        keys.clear();
        return;
    }
    if owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active())
    {
        keys.clear();
        return;
    }
    if keys.read().any(|key| {
        key.key_code == KeyCode::Escape
            && key.state == bevy::input::ButtonState::Pressed
            && !key.repeat
    }) && !owner.cancel_channel_switch()
    {
        owner.dialogs.clear();
        owner.pointer_context_closed();
    }
}
fn activate(
    event: On<Activate>,
    replies: Query<&Reply>,
    mut owner: NonSendMut<HostOwner>,
    modal: super::game_ui::modal::ModalGuard,
    clipboard: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    if !modal.allows(event.entity) {
        return;
    }
    if let Ok(reply) = replies.get(event.entity) {
        if matches!(reply.choice, Choice::CopyName)
            && let Some(mut clipboard) = clipboard
            && let Some(name) = owner.dialogs.context_player_name(reply.id)
        {
            let _ = clipboard.set_text(name);
        }
        owner.choose_dialog(reply.id, reply.choice);
    }
}

pub(super) mod art;
mod channel_switch;
mod context;
mod npc;
pub(super) mod popup;
mod projection;
pub(super) mod scale;
mod state_entries;
#[cfg(test)]
mod state_entries_tests;
mod viewport_marker;
use projection::project;
use state_entries::StateEntries;

#[cfg(test)]
mod batch11_furniture;
#[cfg(test)]
mod furniture_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod party_tests;

#[cfg(test)]
mod pointer_tests;

#[cfg(test)]
#[path = "gameplay_dialogs/audit_lane02.rs"]
mod audit_lane02;

#[cfg(test)]
mod lane01_end_tests;
