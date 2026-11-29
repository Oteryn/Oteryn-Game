#[path = "e2e_g27.rs"]
mod e2e_g27;

use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::Stepper;
use oteryn_client_runtime::vip::{VipCommand, VipResponse, vip};
use oteryn_client_ui::vip::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::Duration;

struct Peer {
    added: bool,
}
impl Stepper for Peer {
    fn vip_selected(&self) -> bool {
        true
    }
    async fn vip(&mut self, command: &VipCommand) -> Result<VipResponse, SessionError> {
        let request = vip::decode_request(command.kind, &command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        if matches!(
            request.operation,
            vip::Operation::MainCharacter | vip::Operation::FriendsQuery
        ) {
            let view = if request.operation == vip::Operation::MainCharacter {
                self.added = true;
                ""
            } else {
                assert!(self.added, "Social refresh must follow the write");
                assert_eq!(request.number, 0);
                r#"{"account_friends":[],"main_character":"Alice","next_friend":0}"#
            };
            let payload =
                vip::encode_result(1, 0, 0, 0, view).map_err(|_| SessionError::SessionUnusable)?;
            return Ok(VipResponse {
                status: CommandStatus::Accepted,
                result: vip::decode_result(&payload).map_err(|_| SessionError::SessionUnusable)?,
            });
        }
        if request.operation == vip::Operation::Add {
            assert_eq!(request.text, "Alice");
            self.added = true;
        } else {
            assert_eq!(request.operation, vip::Operation::Query);
        }
        let payload = vip::encode_result(
            1,
            4,
            0,
            0,
            if request.operation == vip::Operation::Add { "" } else if request.number == 1 {
                r#"{"entries":[{"entry":2,"name":"Bob"}],"next_entry":0}"#
            } else if self.added {
                r#"{"entries":[{"entry":1,"name":"Alice","description":"","confirmed":false}],"groups":[],"consents":[],"next_entry":1}"#
            } else { r#"{"entries":[],"groups":[],"consents":[]}"# },
        )
        .map_err(|_| SessionError::SessionUnusable)?;
        Ok(VipResponse {
            status: CommandStatus::Accepted,
            result: vip::decode_result(&payload).map_err(|_| SessionError::SessionUnusable)?,
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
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

#[test]
fn vip_query_uses_the_wire_codec_and_applies_the_server_view()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        let mut panel = oteryn_client_ui::vip::VipPanel {
            selected: true,
            ..Default::default()
        };
        let command =
            oteryn_client_ui::vip::request(&mut panel, Intent::Query(0)).ok_or("command")?;
        let response = Peer { added: true }.vip(&command).await?;
        oteryn_client_ui::vip::apply_result(&mut panel, &response);
        assert!(panel_text(&panel).contains("Alice"));
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    })?
}

#[test]
fn vip_management_projects_named_rows_and_hides_handles() -> Result<(), Box<dyn std::error::Error>>
{
    let view = crate::play::feature_0043_vip::view::management_view(Some(
        r#"{"entries":[{"entry":73,"name":"Alice","description":"Friend","icon":2,"notify":true,"groups":[1],"confirmed":true}],"groups":[{"group":1,"name":"Friends"}],"consents":[{"handle":99,"name":"Bob","accepted":false}],"next_entry":73}"#,
    ))?;
    assert_eq!(view.entries[0].number, 73);
    assert_eq!(view.entries[0].label, "Alice — Friend (confirmed)");
    assert_eq!(view.groups[0].label, "Friends");
    assert_eq!(view.consents[0].label, "Bob (pending)");
    assert_eq!(view.next_entry, 73);
    Ok(())
}

#[test]
fn vip_shell_shortcut_runs_through_the_session_loop()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                use crate::play::{play_channel, run_session};
                use oteryn_input_actions::{
                    ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(Peer { added: false }, incoming, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.vip_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                let event = |repeat, modifiers| NormalizedInputEvent::Key {
                    code: KeyCode::new(25).unwrap_or(KeyCode::KEY_A),
                    state: ButtonState::Pressed,
                    modifiers,
                    repeat,
                };
                assert!(!link.vip_input(&[event(true, Modifiers::one(Modifier::Control))]));
                assert!(!link.vip_input(&[event(false, Modifiers::NONE)]));
                assert!(!link.vip_input(&[event(
                    false,
                    Modifiers::one(Modifier::Control).with(Modifier::Shift)
                )]));
                assert!(link.vip_input(&[event(false, Modifiers::one(Modifier::Control))]));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.vip_panel().pending || link.vip_panel().view.is_none() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.vip_panel().open);
                assert!(!panel_text(&link.vip_panel()).contains("Alice"));
                link.vip_request(Intent::Add("Alice".into()));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.vip_panel().pending
                        || !panel_text(&link.vip_panel()).contains("Alice")
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(panel_text(&link.vip_panel()).contains("Alice"));
                drop(link);
                task.await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "VIP scenario thread panicked")?
}

#[test]
fn vip_refreshes_only_successful_mutations_and_gates_pending_requests()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0043_vip::protocol::refresh_after;
    use oteryn_client_ui::vip::{VipPanel, request};
    let mut panel = VipPanel::default();
    assert!(request(&mut panel, Intent::Add("Alice".into())).is_none());
    panel.selected = true;
    let add = request(&mut panel, Intent::Add("Alice".into())).ok_or("add")?;
    assert!(request(&mut panel, Intent::Query(0)).is_none());
    let mut response = VipResponse {
        status: CommandStatus::Accepted,
        result: vip::ResultView {
            code: 1,
            revision: 1,
            number: 1,
            wait: 0,
            view: String::new(),
        },
    };
    let refresh = refresh_after(&add, &response).ok_or("refresh")?;
    assert_eq!(
        vip::decode_request(refresh.kind, &refresh.payload)
            .map_err(|_| "invalid refresh")?
            .operation,
        vip::Operation::Query
    );
    assert!(refresh_after(&refresh, &response).is_none());
    response.result.code = 4;
    assert!(refresh_after(&add, &response).is_none());
    oteryn_client_ui::vip::apply_result(&mut panel, &response);
    assert!(!panel.pending);
    assert!(panel_text(&panel).contains("VIP list is full"));
    Ok(())
}

#[test]
fn social_main_character_write_publishes_the_shipped_refresh()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{feature_0043_vip::protocol::send_vip, play_channel};

    let (link, _incoming, outbox) = play_channel();
    let mut panel = oteryn_client_ui::vip::VipPanel {
        selected: true,
        ..Default::default()
    };
    let command = oteryn_client_ui::vip::request(&mut panel, Intent::MainCharacter)
        .ok_or("main-character command")?;
    let mut peer = Peer { added: false };
    oteryn_client_runtime::ClientRuntime::new()?
        .block_on(send_vip(&mut peer, &outbox, &command))??;
    let panel = link.vip_panel();
    let view: serde_json::Value = serde_json::from_str(
        panel
            .account_view
            .as_deref()
            .ok_or("missing refreshed view")?,
    )?;
    assert_eq!(view["main_character"], "Alice");
    Ok(())
}

#[test]
fn vip_window_closes_when_the_play_link_is_dropped() {
    let (link, _incoming, _outbox) = crate::play::play_channel();
    let shared = std::sync::Arc::clone(&link.mailbox);
    crate::play::mailbox::lock(&shared).vip.open = true;
    drop(link);
    assert!(!crate::play::mailbox::lock(&shared).vip.open);
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn bevy_vip_fixture(
        &self,
        raw: &str,
        revision: u64,
        presence: oteryn_session::VipPresenceBatch,
    ) {
        self.vip_initialize(true);
        self.vip_result(&oteryn_client_runtime::vip::VipResponse {
            status: oteryn_session::CommandStatus::Accepted,
            result: oteryn_client_runtime::vip::vip::ResultView {
                code: 1,
                revision,
                number: 0,
                wait: 0,
                view: raw.to_owned(),
            },
        });
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.vip_presence.selected = true;
        mailbox.vip_presence.presence = presence;
    }
}

#[cfg(bevy_shell)]
#[test]
fn shared_vip_visibility_uses_the_canonical_shortcut_and_close_preserves_pending_data()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    let raw = r#"{"entries":[],"groups":[]}"#;
    outbox.bevy_vip_fixture(raw, 7, oteryn_session::VipPresenceBatch::default());
    assert!(!link.vip_is_open());
    assert!(link.vip_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(25)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false
    }]));
    assert!(link.vip_is_open());
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Vip(_)
    ));
    assert!(link.vip_panel().pending);
    link.vip_close();
    assert!(!link.vip_is_open());
    let panel = link.vip_panel();
    assert!(panel.pending);
    assert_eq!(panel.revision, 7);
    assert_eq!(panel.view.as_deref(), Some(raw));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn bevy_vip_refusal_fixture(&self, code: u8) {
        let revision = crate::play::mailbox::lock(&self.0).vip.revision;
        self.vip_result(&oteryn_client_runtime::vip::VipResponse {
            status: oteryn_session::CommandStatus::Rejected,
            result: oteryn_client_runtime::vip::vip::ResultView {
                code,
                revision,
                number: 0,
                wait: 0,
                view: String::new(),
            },
        });
    }
}

#[test]
fn vip_filter_fetches_remaining_names_without_switching_the_displayed_page()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                use crate::play::{play_channel, run_session};
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(Peer { added: true }, incoming, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.vip_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.chat_lists_open(None);
                let form = crate::play::FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|f| f.title(&link) == "Communication lists")
                    .ok_or("form")?;
                let toggle = link
                    .feature_form_view(form)
                    .buttons
                    .iter()
                    .position(|label| *label == "Allow VIP speakers")
                    .ok_or("VIP switch")?;
                link.feature_form_submit(form, toggle, vec![]);
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link
                        .chat_panel()
                        .console
                        .communication
                        .vip_names
                        .contains("bob")
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(
                    link.vip_panel()
                        .view
                        .as_deref()
                        .is_some_and(|view| view.contains("Alice") && !view.contains("Bob"))
                );
                drop(link);
                task.await?;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "VIP filter thread failed")?
}

#[tokio::test]
async fn rv3404_vip_membership_and_page_are_published_together() -> Result<(), SessionError> {
    let (link, _, outbox) = crate::play::play_channel();
    crate::play::mailbox::lock(&outbox.0)
        .chat
        .console
        .communication
        .allow_vips = true;
    let query = VipCommand::new(&vip::Request {
        operation: vip::Operation::Query,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .ok_or(SessionError::SessionUnusable)?;
    crate::play::feature_0043_vip::protocol::send_vip(&mut Peer { added: true }, &outbox, &query)
        .await?;
    assert!(
        link.chat_panel()
            .console
            .communication
            .vip_names
            .contains("bob")
    );
    assert!(
        link.vip_panel()
            .view
            .as_ref()
            .is_some_and(|page| page.contains("Alice"))
    );
    Ok(())
}
