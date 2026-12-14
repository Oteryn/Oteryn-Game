use oteryn_client::combat_input::{CombatCommand, CombatReport};
use oteryn_client::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::mail::Intent;
use oteryn_protocol_oteryn::mail::{self, MailIntent};
use oteryn_session::{
    AppliedDelta, CommandStatus, GatedCommandResult, LogoutResult, SessionError, SessionEvent,
    StepDirection, StepOutcome,
};

type Error = Box<dyn std::error::Error + Send + Sync>;

// Domain 14 wire fixture. View 0 is the Inbox (handle 10), containing stamped
// parcel 7. View 1 is that parcel, with parent 10 and one label (handle 8).
const INBOX_AND_PARCEL: &[u8] = &[
    0x0a, 0x0d, 0x10, 10, 0x20, 20, 0x2a, 7, 0x08, 7, 0x10, 0xb0, 0x1b, 0x18, 1, 0x0a, 0x11, 0x08,
    1, 0x10, 7, 0x18, 10, 0x20, 10, 0x2a, 7, 0x08, 8, 0x10, 0xb3, 0x1b, 0x18, 1,
];

#[test]
fn inbox_view_displays_the_stamped_parcel_and_its_label() -> Result<(), Error> {
    let views = oteryn_session::container_tree::decode_container_views(INBOX_AND_PARCEL)
        .map_err(|error| format!("{error:?}"))?;
    let (link, _commands, outbox) = play_channel();
    outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: views,
    })]);
    let mut panel = link.container_panel();
    let [parcel] = panel.rows() else {
        return Err("expected one parcel in the recipient's Inbox".into());
    };
    assert_eq!(
        (
            parcel.handle.get(),
            parcel.item_definition_ref.get(),
            parcel.count.get()
        ),
        (7, 3504, 1)
    );
    assert!(panel.activate(1));
    let view = panel.current().ok_or("parcel view")?;
    assert_eq!(
        (
            view.container_handle.get(),
            view.parent_handle.map(|handle| handle.get())
        ),
        (7, Some(10))
    );
    let [label] = panel.rows() else {
        return Err("expected one label in the delivered parcel".into());
    };
    assert_eq!(
        (
            label.handle.get(),
            label.item_definition_ref.get(),
            label.count.get()
        ),
        (8, 3507, 1)
    );
    Ok(())
}

struct MailReply(Option<Vec<u8>>);

impl Stepper for MailReply {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == u32::from(mail::CAPABILITY_MAIL_V1)
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        assert_eq!(command.capability, u32::from(mail::CAPABILITY_MAIL_V1));
        assert_eq!(command.kind, u32::from(mail::COMMAND_TYPE_MAIL));
        assert_eq!(
            mail::decode_intent(&command.payload),
            Ok(MailIntent::Post {
                item_handle: 7,
                mailbox_handle: 9
            })
        );
        Ok(GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: self.0.take().ok_or(SessionError::SessionUnusable)?,
        })
    }

    async fn serve(&mut self, _duration: std::time::Duration) -> Result<(), SessionError> {
        tokio::task::yield_now().await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

#[test]
fn inbox_full_reply_explains_why_posting_failed_and_preserves_the_form() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()?
                .block_on(async {
                    let (link, commands, outbox) = play_channel();
                    // MAIL Post's wire outcome byte for RecipientInboxFull.
                    let session =
                        tokio::spawn(run_session(MailReply(Some(vec![7])), commands, outbox));
                    let result = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                        while !link.mail_panel().selected {
                            tokio::task::yield_now().await;
                        }
                        link.mail_open();
                        link.mail_edit(0, "7".into());
                        link.mail_edit(1, "9".into());
                        link.mail_edit(2, "Inbox Reader".into());
                        let fields = link.mail_panel().fields;
                        link.mail_request(Intent::Post);
                        while link.mail_panel().pending {
                            tokio::task::yield_now().await;
                        }
                        let panel = link.mail_panel();
                        assert!(panel.open);
                        assert_eq!(panel.feedback, "The recipient inbox is full");
                        assert_eq!(panel.fields, fields);
                        assert!(
                            oteryn_client_ui::mail::panel_text(&panel).contains(&panel.feedback)
                        );
                    })
                    .await;
                    drop(link);
                    tokio::time::timeout(std::time::Duration::from_secs(3), session).await??;
                    result?;
                    Ok(())
                })
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
