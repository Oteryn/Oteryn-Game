//! Transient destination selection over the retained, ordered container-transfer owner.
use super::*;
use crate::play::feature_0602_managed_container_move::protocol::Status;
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::ScrollArea};
use oteryn_client_ui_bevy as source;
use oteryn_session::container_tree::{ContainerPage, ContainerView};
#[derive(Resource, Default)]
pub(super) struct Picker {
    next: u64,
    pending: Option<Selection>,
    loading: Option<Transfer>,
}
struct Transfer {
    generation: u64,
    logout_generation: u64,
    source: ContainerView,
    destination: ContainerView,
    move_nested: bool,
    entries: Vec<ItemEntry>,
    total: Option<u16>,
}
struct Selection {
    id: u64,
    generation: u64,
    logout_generation: u64,
    source: ContainerView,
    destinations: Vec<ContainerView>,
    /// One button caption per destination: its window title.
    captions: Vec<String>,
    move_nested: bool,
    managed_available: bool,
    managed: bool,
}
#[derive(Component)]
struct Open {
    generation: u64,
    source: ContainerView,
}
#[derive(Component)]
struct Choice {
    id: u64,
    destination: Destination,
}
#[derive(Clone, Copy)]
enum Destination {
    Open(usize),
    Managed,
    Confirm,
    Cancel,
}
#[derive(Component)]
struct Root;
pub(super) fn install(app: &mut App) {
    app.init_resource::<Picker>()
        .add_systems(Update, finish_loading.before(super::view::project))
        .add_systems(
            Update,
            (escape, project).chain().after(super::view::project),
        );
}
// container.qml uses a configuration action in the sidebar header. No item-name/art inference.
pub(super) fn header(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    source: &ContainerView,
) {
    if source.browse.is_some() || source.entries.is_empty() {
        return;
    }
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 80.),
            Name::new("inventory.bulk.open"),
            Open {
                generation,
                source: source.clone(),
            },
        ))
        .observe(open)
        .id();
    let caption = commands
        .spawn(source::button_caption("Move contents…", skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}
fn allowed(owner: &HostOwner) -> bool {
    owner.phase == crate::bevy_shell::owner::Phase::Playing
        && !owner.modal_active()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
}
fn open(
    event: On<Activate>,
    buttons: Query<&Open>,
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
    mut picker: ResMut<Picker>,
    guard: ModalGuard,
) {
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
    {
        begin(&owner, &ui, &mut picker, button.generation, &button.source);
    }
}
/// Asks where the contents of this container go.
pub(super) fn begin(
    owner: &HostOwner,
    ui: &InventoryUi,
    picker: &mut Picker,
    generation: u64,
    source: &ContainerView,
) {
    if !allowed(owner)
        || ui.menu.is_some()
        || ui.prompt.is_some()
        || ui.dragged.is_some()
        || picker.loading.is_some()
    {
        return;
    }
    if generation != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.container_panel();
    let movement = play.link.item_movement();
    if panel.pending
        || panel.bulk.pending
        || movement.pending
        || movement.dragged.is_some()
        || movement.prompt.is_some()
    {
        return;
    }
    let Some(views) = &panel.views else {
        return;
    };
    if !views.views.iter().any(|view| view == source) {
        return;
    }
    let move_nested = ui
        .windows
        .get(&source.view_id)
        .is_none_or(|window| window.move_nested);
    // A container cannot move into itself, so what lies below a moved container is no target.
    let moved_below = |view: &ContainerView| {
        let mut handle = view.container_handle;
        let mut parent = view.parent_handle;
        for _ in 0..=views.views.len() {
            if source.entries.iter().any(|item| {
                item.handle == handle
                    && (move_nested
                        || play.view.scene().container_flag(item.appearance_id) == Some(false))
            }) || (move_nested && parent == Some(source.container_handle))
            {
                return true;
            }
            let Some(next) = parent else {
                return false;
            };
            handle = next;
            parent = views
                .views
                .iter()
                .find(|view| view.container_handle == next)
                .and_then(|view| view.parent_handle);
        }
        false
    };
    let destinations = views
        .views
        .iter()
        .filter(|view| {
            view.browse.is_none()
                && view.container_handle != source.container_handle
                && !moved_below(view)
        })
        .cloned()
        .collect::<Vec<_>>();
    let managed_available = play.link.managed_move_available();
    if destinations.is_empty() && !managed_available {
        return;
    }
    let Some(id) = picker.next.checked_add(1) else {
        return;
    };
    picker.next = id;
    picker.pending = Some(Selection {
        id,
        generation: owner.generation(),
        logout_generation: play.link.logout_generation(),
        source: source.clone(),
        captions: captions(&destinations, &panel, ui),
        destinations,
        move_nested,
        managed_available,
        managed: false,
    });
}
/// Window titles with the fill count; a repeated title also carries its window number.
fn captions(
    destinations: &[ContainerView],
    panel: &oteryn_client_ui::container_tree::ContainerPanel,
    ui: &InventoryUi,
) -> Vec<String> {
    let names: Vec<_> = destinations
        .iter()
        .map(|view| {
            ui.windows
                .get(&view.view_id)
                .and_then(|window| window.name.clone())
                .unwrap_or_else(|| format!("Container #{}", view.view_id + 1))
        })
        .collect();
    destinations
        .iter()
        .zip(&names)
        .map(|(view, name)| {
            let total = panel
                .page(view)
                .map_or(view.entries.len(), |page| usize::from(page.total));
            let number = if names.iter().filter(|other| *other == name).count() > 1 {
                format!(" #{}", view.view_id + 1)
            } else {
                String::new()
            };
            format!("{name}{number} ({total}/{})", view.capacity)
        })
        .collect()
}
fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    owner: NonSend<HostOwner>,
    mut picker: ResMut<Picker>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) || !allowed(&owner) {
        return;
    }
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if picker.pending.as_ref().is_none_or(|selection| {
        selection.id != choice.id
            || selection.generation != owner.generation()
            || owner
                .play
                .as_ref()
                .is_none_or(|play| selection.logout_generation != play.link.logout_generation())
    }) {
        return;
    }
    if matches!(
        choice.destination,
        Destination::Managed | Destination::Confirm
    ) {
        let (Some(selection), Some(play)) = (&mut picker.pending, &owner.play) else {
            return;
        };
        let confirm = matches!(choice.destination, Destination::Confirm);
        if (confirm && selection.managed)
            || (!confirm && selection.managed_available && !selection.managed)
        {
            if play.link.managed_move(
                selection.id,
                selection.source.container_handle,
                selection.move_nested,
                confirm,
            ) {
                selection.managed = true;
            } else {
                picker.pending = None;
            }
        }
        return;
    }
    let Some(selection) = picker.pending.take() else {
        return;
    };
    if let Destination::Open(index) = choice.destination
        && !selection.managed
        && let Some(destination) = selection.destinations.get(index)
        && let Some(play) = &owner.play
    {
        let panel = play.link.container_panel();
        if panel.has_all_contents(&selection.source) {
            move_contents(play, &selection.source, destination, selection.move_nested);
        } else if play.link.container_load_contents_page(&selection.source, 0) {
            picker.loading = Some(Transfer {
                generation: selection.generation,
                logout_generation: selection.logout_generation,
                source: selection.source,
                destination: destination.clone(),
                move_nested: selection.move_nested,
                entries: Vec::new(),
                total: None,
            });
        } else {
            play.link.container_contents_refused();
        }
    }
}
fn move_contents(
    play: &crate::bevy_shell::owner::ActivePlay,
    source: &ContainerView,
    destination: &ContainerView,
    move_nested: bool,
) -> bool {
    if move_nested {
        play.link.container_move_all_bound(source, destination)
    } else {
        play.link
            .container_move_filtered_bound(source, destination, |item| {
                play.view.scene().container_flag(item.appearance_id) == Some(false)
            })
    }
}
fn finish_loading(owner: NonSend<HostOwner>, mut picker: ResMut<Picker>) {
    let Some(transfer) = &picker.loading else {
        return;
    };
    let Some(play) = owner.play.as_ref().filter(|play| {
        transfer.generation == owner.generation()
            && transfer.logout_generation == play.link.logout_generation()
            && allowed(&owner)
    }) else {
        picker.loading = None;
        return;
    };
    let panel = play.link.container_panel();
    if panel.pending || panel.contents_retry_pending(transfer.source.view_id) {
        return;
    }
    let Some(mut transfer) = picker.loading.take() else {
        return;
    };
    if panel.feedback.is_some() {
        return;
    }
    let page = panel.views.as_ref().and_then(|views| {
        let source = views.views.iter().find(|view| {
            view.view_id == transfer.source.view_id
                && view.container_handle == transfer.source.container_handle
                && view.browse.is_none()
        })?;
        Some((source, panel.contents_page(source)?))
    });
    let Some((source, page)) = page else {
        play.link.container_contents_refused();
        return;
    };
    let ContainerPage {
        offset,
        total,
        page_size,
    } = page;
    if usize::from(offset) != transfer.entries.len()
        || transfer.total.is_some_and(|previous| previous != total)
        || total > u16::from(source.capacity)
        || source.entries.len()
            != usize::from((total.saturating_sub(offset)).min(u16::from(page_size)))
        || source.entries.iter().any(|entry| {
            transfer
                .entries
                .iter()
                .any(|seen| seen.handle == entry.handle)
        })
    {
        play.link.container_contents_refused();
        return;
    }
    transfer.entries.extend_from_slice(&source.entries);
    let next = offset + u16::from(page_size);
    if next < total && play.link.container_load_contents_page(source, next) {
        transfer.total = Some(total);
        picker.loading = Some(transfer);
        return;
    }
    if transfer.entries.len() != usize::from(total)
        || !play.link.container_move_loaded_bound(
            source,
            &transfer.destination,
            page,
            &transfer.entries,
            |item| {
                transfer.move_nested
                    || play.view.scene().container_flag(item.appearance_id) == Some(false)
            },
        )
    {
        play.link.container_contents_refused();
    }
}
fn escape(
    keys: Res<ButtonInput<KeyCode>>,
    roots: Query<Entity, With<Root>>,
    guard: ModalGuard,
    mut picker: ResMut<Picker>,
) {
    if keys.just_pressed(KeyCode::Escape) && roots.iter().any(|entity| guard.allows(entity)) {
        picker.pending = None;
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut picker: ResMut<Picker>,
    roots: Query<Entity, With<Root>>,
    mut previous: Local<Option<(u64, Option<Status>)>>,
) {
    if picker.pending.as_ref().is_some_and(|selection| {
        selection.generation != owner.generation()
            || !allowed(&owner)
            || owner
                .play
                .as_ref()
                .is_none_or(|play| selection.logout_generation != play.link.logout_generation())
    }) {
        picker.pending = None;
    }
    let status = picker
        .pending
        .as_ref()
        .filter(|selection| selection.managed)
        .and_then(|selection| owner.play.as_ref()?.link.managed_move_status(selection.id));
    let id = picker
        .pending
        .as_ref()
        .map(|selection| (selection.id, status));
    if *previous == id {
        return;
    }
    *previous = id;
    for root in &roots {
        commands.entity(root).despawn();
    }
    let Some(selection) = &picker.pending else {
        return;
    };
    let overlay = commands
        .spawn((
            Root,
            super::super::GameModal,
            GlobalZIndex(150),
            Node {
                width: percent(100.),
                height: percent(100.),
                position_type: PositionType::Absolute,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.4)),
        ))
        .id();
    let panel = commands
        .spawn((
            ScrollArea,
            TabGroup {
                order: 4,
                modal: true,
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(280.),
                max_width: percent(95.),
                max_height: percent(95.),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(px(10.), px(24.)),
                row_gap: px(4.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    if selection.managed {
        let (caption, close) = match status {
            Some(Status::Previewing) => ("Requesting move preview…".into(), "Cancel"),
            Some(Status::Preview { stacks, .. }) => {
                let caption = if selection.move_nested {
                    format!(
                        "Move {stacks} stacks to managed destinations? Includes nested contents."
                    )
                } else {
                    format!("Move {stacks} stacks to managed destinations?")
                };
                button(
                    &mut commands,
                    &skins,
                    panel,
                    selection.id,
                    Destination::Confirm,
                    "Confirm move",
                );
                (caption, "Cancel")
            }
            Some(Status::Confirming) => ("Moving contents…".into(), "Close"),
            Some(Status::Moved(stacks)) => (format!("Moved {stacks} stacks."), "Close"),
            Some(Status::Uncertain) => (
                tr!(
                    "Check both locations before moving the item again. It may already have moved."
                )
                .into(),
                "Close",
            ),
            Some(Status::Refused) | None => ("Sorry, not possible.".into(), "Close"),
        };
        let label = commands
            .spawn((
                Text::new(caption),
                TextFont {
                    font: skins.font.clone().into(),
                    font_size: FontSize::Px(13.),
                    ..default()
                },
            ))
            .id();
        commands.entity(panel).insert_children(0, &[label]);
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Destination::Cancel,
            close,
        );
        return;
    }
    source::dialog_caption(&mut commands, panel, "Move contents to", skins.font.clone());
    if selection.managed_available {
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Destination::Managed,
            "Managed destinations",
        );
    }
    for (index, caption) in selection.captions.iter().enumerate() {
        button(
            &mut commands,
            &skins,
            panel,
            selection.id,
            Destination::Open(index),
            caption,
        );
    }
    button(
        &mut commands,
        &skins,
        panel,
        selection.id,
        Destination::Cancel,
        "Cancel",
    );
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    id: u64,
    destination: Destination,
    caption: &str,
) {
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 240.),
            Choice { id, destination },
        ))
        .observe(choose)
        .id();
    if matches!(destination, Destination::Open(_)) {
        commands
            .entity(button)
            .try_insert(Name::new("inventory.bulk.destination"));
    }
    let caption = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}

#[cfg(test)]
#[test]
fn managed_move_previews_and_confirms_without_an_open_destination() -> tests::TestResult {
    tests::managed_move_test(oteryn_session::CommandStatus::Accepted, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        combat_input::{CombatCommand, CombatReport},
        play::{Stepper, play_channel, run_session},
    };
    use oteryn_client_runtime::raw_feature::FeatureCommand;
    use oteryn_protocol_oteryn::container_batch as wire;
    use oteryn_session::{
        CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
        StepOutcome, container_tree::ContainerViews,
    };
    use std::time::Duration;
    use tokio::sync::mpsc;

    pub(super) type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;
    const TIMEOUT: Duration = Duration::from_secs(3);

    struct Peer {
        views: ContainerViews,
        ready: Option<tokio::sync::oneshot::Sender<()>>,
        requests: mpsc::UnboundedSender<FeatureCommand>,
        confirm_status: CommandStatus,
    }

    impl Stepper for Peer {
        fn feature_selected(&self, capability: u32) -> bool {
            matches!(
                capability,
                4 | 14 | 98 | wire::CAPABILITY_MANAGED_CONTAINER_MOVE_V1
            )
        }

        fn container_views(&self) -> Option<ContainerViews> {
            Some(self.views.clone())
        }

        async fn feature_exchange(
            &mut self,
            command: &FeatureCommand,
            _: Option<
                crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp,
            >,
            progress: &oteryn_session::ExchangeProgress,
        ) -> Result<GatedCommandResult, SessionError> {
            let reply = self.feature(command).await?;
            crate::play::fixture_feature_exchange(command, progress, reply)
        }
        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> Result<GatedCommandResult, SessionError> {
            let (command_id, status, reply) = match wire::Request::decode(&command.payload) {
                Some(wire::Request::Preview { .. }) => {
                    (7, CommandStatus::Accepted, wire::Reply::Preview(3))
                }
                Some(wire::Request::Confirm { .. }) => (
                    8,
                    self.confirm_status,
                    wire::Reply::Committed(
                        if self.confirm_status == CommandStatus::DuplicateReplay {
                            2
                        } else {
                            3
                        },
                    ),
                ),
                None => return Err(SessionError::SessionUnusable),
            };
            self.requests
                .send(command.clone())
                .map_err(|_| SessionError::SessionUnusable)?;
            Ok(GatedCommandResult {
                command_id,
                server_sequence: command_id,
                status,
                payload: reply
                    .encode()
                    .ok_or(SessionError::SessionUnusable)?
                    .to_vec(),
            })
        }

        async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
            if let Some(ready) = self.ready.take() {
                let _ = ready.send(());
            }
            tokio::time::sleep(duration).await;
            Ok(())
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            Vec::new()
        }

        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Ok(None)
        }
    }

    fn activate(app: &mut App, label: &str) -> TestResult {
        let entity = app
            .world_mut()
            .query::<(Entity, &Children)>()
            .iter(app.world())
            .find_map(|(entity, children)| {
                children
                    .iter()
                    .any(|child| {
                        app.world()
                            .get::<Text>(child)
                            .is_some_and(|text| text.0 == label)
                    })
                    .then_some(entity)
            })
            .ok_or_else(|| format!("missing button {label}"))?;
        app.world_mut().trigger(Activate { entity });
        Ok(())
    }

    #[test]
    fn rem01c_managed_duplicate_replay_displays_committed_stacks() -> TestResult {
        managed_move_test(CommandStatus::DuplicateReplay, false)
    }

    #[test]
    fn s6fu1_committed_managed_move_remains_presentable_after_picker_close() -> TestResult {
        managed_move_test(CommandStatus::Accepted, true)
    }

    pub(super) fn managed_move_test(
        confirm_status: CommandStatus,
        close_picker: bool,
    ) -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .start_paused(true)
                    .build()?
                    .block_on(managed_move(confirm_status, close_picker))
            })?
            .join()
            .map_err(|_| "managed move test panicked")?
    }

    async fn managed_move(confirm_status: CommandStatus, close_picker: bool) -> TestResult {
        let view = ContainerView {
            view_id: 0,
            container_handle: 10.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries: vec![super::super::tests::entry(11, 3).map_err(|error| error.to_string())?],
            browse: None,
        };
        let (link, commands, outbox) = play_channel();
        let (ready, initialized) = tokio::sync::oneshot::channel();
        let (requests, mut received) = mpsc::unbounded_channel();
        let peer = Peer {
            views: ContainerViews {
                views: vec![view.clone()],
            },
            ready: Some(ready),
            requests,
            confirm_status,
        };
        let task = tokio::spawn(run_session(peer, commands, outbox));
        tokio::time::timeout(TIMEOUT, initialized).await??;
        let host = super::super::tests::host(link).map_err(|error| error.to_string())?;
        let generation = host.generation();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InventoryUi>()
            .insert_non_send(host)
            .add_systems(
                Startup,
                (
                    crate::bevy_shell::ui::setup,
                    move |mut commands: Commands, skins: Res<Skins>| {
                        let parent = commands.spawn(Node::default()).id();
                        header(&mut commands, &skins, parent, generation, &view);
                    },
                )
                    .chain(),
            )
            .add_systems(Update, project)
            .init_resource::<Picker>();
        app.update();
        activate(&mut app, "Move contents…")?;
        app.update();
        activate(&mut app, "Managed destinations")?;
        let preview = tokio::time::timeout(TIMEOUT, received.recv())
            .await?
            .ok_or("preview")?;
        assert_eq!(
            preview.capability,
            wire::CAPABILITY_MANAGED_CONTAINER_MOVE_V1
        );
        assert_eq!(preview.kind, wire::COMMAND_TYPE_MANAGED_CONTAINER_MOVE);
        assert_eq!(
            wire::Request::decode(&preview.payload),
            Some(wire::Request::Preview {
                source: 10.try_into()?,
                recursive: true,
            })
        );
        tokio::time::timeout(TIMEOUT, async {
            loop {
                app.update();
                if activate(&mut app, "Confirm move").is_ok() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let confirm = tokio::time::timeout(TIMEOUT, received.recv())
            .await?
            .ok_or("confirmation")?;
        assert_eq!(confirm.kind, wire::COMMAND_TYPE_MANAGED_CONTAINER_MOVE);
        assert_eq!(
            wire::Request::decode(&confirm.payload),
            Some(wire::Request::Confirm {
                preview: std::num::NonZeroU64::new(7).ok_or("preview ID")?,
            })
        );
        if confirm_status == CommandStatus::DuplicateReplay {
            app.update();
            let world = app.world_mut();
            assert!(
                world
                    .query::<&Text>()
                    .iter(world)
                    .any(|text| text.0 == "Moved 2 stacks.")
            );
        }
        if close_picker {
            tokio::time::timeout(TIMEOUT, async {
                loop {
                    app.update();
                    let world = app.world_mut();
                    if world
                        .query::<&Text>()
                        .iter(world)
                        .any(|text| text.0 == "Moved 3 stacks.")
                    {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await?;
            activate(&mut app, "Close")?;
            app.update();
            assert!(app.world().resource::<Picker>().pending.is_none());
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                let owner = &mut *owner;
                owner.settings.preferences.game_window.messages = false;
                let link = &owner.play.as_ref().ok_or("play")?.link;
                link.chat_open_entry(&oteryn_client_ui::chat::ChannelEntry::Local(
                    oteryn_client_ui::chat::ChannelTab::ServerLog,
                ));
                assert!(
                    owner
                        .settings
                        .run_utility(link, crate::play::UtilityAction::ToggleServerMessages)
                );
            }
            crate::bevy_shell::text_messages::install_test_presenter(&mut app);
            app.update();
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                let owner = &mut *owner;
                let link = &owner.play.as_ref().ok_or("play")?.link;
                assert!(link.terminal_outcomes().contains("Moved 3. 0 remaining."));
                assert!(
                    owner
                        .settings
                        .run_utility(link, crate::play::UtilityAction::ToggleServerMessages)
                );
            }
            app.update();
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            let rows = crate::bevy_shell::game_ui::fixture_transcript_text(&link.chat_panel());
            assert_eq!(rows.matches("Moved 3. 0 remaining.").count(), 1, "{rows}");
            assert!(!link.terminal_outcomes().contains("Moved 3. 0 remaining."));
        }
        task.abort();
        Ok(())
    }
}
