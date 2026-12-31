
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
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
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
                wire::Reply::Committed(if self.confirm_status == CommandStatus::DuplicateReplay {
                    2
                } else {
                    3
                }),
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

pub(super) fn managed_move_test(confirm_status: CommandStatus, close_picker: bool) -> TestResult {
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
                    let button = commands
                        .spawn(source::button(skins.buttons.clone(), 80.))
                        .id();
                    let caption = commands
                        .spawn(source::button_caption("Move contents…", skins.font.clone()))
                        .id();
                    commands.entity(button).add_child(caption);
                    entry(&mut commands, button, generation, &view);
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
