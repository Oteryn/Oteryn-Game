use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::wheel_allocation::{Intent, gems, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn wheel_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }

    pub fn wheel_input(&self, events: &[NormalizedInputEvent]) -> bool {
        use oteryn_input_actions::{ButtonState, Modifier, Modifiers};
        let presets = events.iter().any(|event| matches!(event, NormalizedInputEvent::Key {
            code, state: ButtonState::Pressed, modifiers, repeat: false
        } if code.get() == 26 && *modifiers == Modifiers::one(Modifier::Control).with(Modifier::Shift)));
        // The shared frontend draws presets inside the Wheel panel, so a closed
        // panel takes the full open path, which also opens the presets.
        if presets && !(self.uses_shared_frontend() && !lock(&self.mailbox).wheel.open) {
            self.wheel_presets_open();
            return true;
        }
        if !presets && !oteryn_client_ui::wheel_allocation::open_key(events) {
            return false;
        }
        self.open_wheel();
        true
    }

    pub fn open_wheel(&self) {
        {
            let mut mailbox = lock(&self.mailbox);
            mailbox.open_panel_read(
                crate::play::activity_scope::PanelRead::Wheel,
                &self.commands,
                |mailbox, commands| {
                    enqueue(mailbox, commands, Intent::Refresh);
                },
            );
            if mailbox.shared_frontend {
                mailbox.wheel.diagram.last = None;
            }
        }
        if self.uses_shared_frontend() {
            self.wheel_presets_open();
        }
    }
}

/// The prepared bytes, including occurrence, remain in the panel until the outcome settles.
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    gems::reshape_after_refresh(&mut mailbox.wheel, None);
    if mailbox.wheel.pending.is_some() {
        return;
    }
    let refresh_reshape = intent == Intent::Reshape
        && mailbox
            .wheel
            .reshape_needs_refresh(std::time::Instant::now());
    let intent = if refresh_reshape {
        Intent::Refresh
    } else {
        intent
    };
    let occurrence = if matches!(intent, Intent::Refresh | Intent::Retry) && !refresh_reshape {
        [0; 16]
    } else if let Some(id) = occurrence() {
        id
    } else {
        mailbox.wheel.feedback = Some(tr!("A request identity could not be created; try again"));
        return;
    };
    if matches!(
        intent,
        Intent::Reveal | Intent::Dismantle | Intent::Reshape | Intent::GradeUp
    ) {
        gems::stage(&mut mailbox.wheel, intent, occurrence);
        return;
    }
    if let Some(command) = request(&mut mailbox.wheel, intent, occurrence) {
        if commands.send(PlayCommand::Wheel(command)).is_err() {
            mailbox.wheel.pending = None;
            mailbox.wheel.feedback = Some(tr!("The session has ended"));
        } else if refresh_reshape {
            mailbox.wheel.feedback = Some(oteryn_client_ui::wheel_allocation::RESHAPE_REFRESH_HINT);
            gems::reshape_after_refresh(&mut mailbox.wheel, Some(occurrence));
        }
    }
}

#[cfg(any(bevy_shell, test, feature = "test-support"))]
pub(in crate::play) fn due_gift_status(
    panel: &mut oteryn_client_ui::wheel_allocation::WheelPanel,
    now: std::time::Instant,
) -> Option<oteryn_client_ui::wheel_allocation::WheelCommand> {
    if !panel.open
        || panel.gems.review.is_some()
        || panel.gems.pending.is_some()
        || panel.diagram.pending.is_some()
        || panel.retry.is_some()
        || !panel.gift_status_refresh_at.is_some_and(|due| now >= due)
    {
        return None;
    }
    let feedback = panel.feedback;
    let command = oteryn_client_ui::wheel_allocation::gift_status_query(panel)?;
    panel.feedback = feedback;
    Some(command)
}

fn occurrence() -> Option<[u8; 16]> {
    let mut id = [0; 16];
    oteryn_platform_client::native_login::secure_random(&mut id).ok()?;
    let milliseconds = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis(),
    )
    .ok()?;
    if milliseconds >= 1_u64 << 48 {
        return None;
    }
    id[..6].copy_from_slice(&milliseconds.to_be_bytes()[2..]);
    id[6] = 0x70 | (id[6] & 0x0f);
    id[8] = 0x80 | (id[8] & 0x3f);
    Some(id)
}

#[path = "gem_presentation.rs"]
pub(in crate::play) mod gem_presentation;

#[cfg(bevy_shell)]
#[path = "shared.rs"]
pub mod shared;

#[cfg(bevy_shell)]
#[path = "player.rs"]
pub mod player;

#[path = "wheel_presentation.rs"]
pub(in crate::play) mod wheel_presentation;
