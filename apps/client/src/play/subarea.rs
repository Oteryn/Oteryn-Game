#[cfg(bevy_shell)]
use super::PlayLink;
use super::mailbox::lock;
use super::{Outbox, Stepper};
use oteryn_client_runtime::{cyclopedia_map::geometry as atlas, raw_feature::FeatureCommand};
use oteryn_session::{COMMAND_BUSY_REFUSAL, CommandStatus, GatedCommandResult, SessionError};

#[derive(Debug, Default)]
pub(super) struct State {
    selected: bool,
    pending: bool,
    // None until an accepted area reply, Some(false) if it outlived its position.
    sample_current: Option<bool>,
    text: String,
}

impl State {
    pub(super) fn position_changed(&mut self) {
        if self.sample_current == Some(true) {
            self.sample_current = Some(false);
            if !self.pending {
                self.text.clear();
            }
        }
    }
}

impl Outbox {
    pub(crate) fn subarea_initialize(&self, selected: bool) {
        lock(&self.0).subarea = State {
            selected,
            ..State::default()
        };
    }

    pub(super) fn subarea_sampled(&self) {
        lock(&self.0).subarea.sample_current = Some(true);
    }

    pub(crate) fn subarea_result(&self, text: String) {
        let mut mailbox = lock(&self.0);
        if mailbox.subarea.selected && mailbox.subarea.pending {
            mailbox.subarea.pending = false;
            mailbox.subarea.text = if mailbox.subarea.sample_current == Some(false) {
                String::new()
            } else {
                text
            };
        }
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn subarea_status(&self) -> (bool, String) {
        let mailbox = lock(&self.mailbox);
        (mailbox.subarea.selected, mailbox.subarea.text.clone())
    }

    pub(crate) fn request_subarea(&self) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.subarea.selected
            || mailbox.subarea.pending
            || mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
        {
            return;
        }

        let command = FeatureCommand {
            capability: oteryn_session::CAPABILITY_SUBAREA_V1,
            kind: oteryn_session::COMMAND_TYPE_SUBAREA_QUERY,
            payload: Vec::new(),
        };
        let sent = self
            .commands
            .send(crate::combat_input::PlayCommand::Feature(command))
            .is_ok();
        mailbox.subarea.pending = sent;
        mailbox.subarea.sample_current = None;
        mailbox.subarea.text = if sent {
            tr!("Looking up the current subarea…")
        } else {
            tr!("The session ended before the subarea could be queried.")
        }
        .into();
    }
}

fn refusal(reply: &GatedCommandResult) -> Option<&'static str> {
    match reply.status {
        CommandStatus::Accepted => None,
        CommandStatus::Rejected if reply.payload == COMMAND_BUSY_REFUSAL => {
            Some(tr!("The server is busy. Try the area lookup again."))
        }
        CommandStatus::Rejected => Some(tr!("The server refused the area lookup in this session.")),
        CommandStatus::DuplicateReplay => Some(tr!(
            "The server replayed an earlier area lookup. Try again for the current area."
        )),
        CommandStatus::DuplicateOutcomeExpired => Some(tr!(
            "The earlier area lookup expired. Try again for the current area."
        )),
    }
}

pub(super) async fn describe<T: Stepper>(
    session: &mut T,
    reply: &GatedCommandResult,
) -> Result<String, SessionError> {
    if let Some(text) = refusal(reply) {
        return Ok(text.into());
    }
    let (region, subarea) = match reply.payload.as_slice() {
        [0, 0, 0, 0, 0, 0, 0, 0, 0] => {
            return Ok(tr!("You are outside the mapped subareas.").into());
        }
        [1, a, b, c, d, e, f, g, h] => (
            u32::from_le_bytes([*a, *b, *c, *d]),
            u32::from_le_bytes([*e, *f, *g, *h]),
        ),
        _ => return Ok(tr!("The server returned an invalid subarea reply.").into()),
    };
    if region == 0 || subarea == 0 || region == subarea {
        return Ok(tr!("The server returned an invalid subarea reply.").into());
    }
    resolve_name(session, region, subarea).await
}

async fn resolve_name<T: Stepper>(
    session: &mut T,
    region: u32,
    subarea: u32,
) -> Result<String, SessionError> {
    let unnamed = lfmt!("Subarea {} (region {})", subarea, region);
    let capability = oteryn_client_runtime::cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1;
    if !session.feature_selected(capability) {
        return Ok(format!(
            "{} · {}",
            unnamed,
            tr!("The World does not offer atlas names.")
        ));
    }

    let mut after = 0;
    loop {
        let request = atlas::Request {
            area: region,
            floor: atlas::AREA_LIST,
            after,
        };
        let Ok(payload) = atlas::encode_request(request) else {
            return Ok(format!(
                "{} · {}",
                unnamed,
                tr!("The atlas page limit was exceeded.")
            ));
        };
        let reply = session
            .feature(&FeatureCommand {
                capability,
                kind: oteryn_client_runtime::cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_QUERY,
                payload,
            })
            .await?;
        if let Some(text) = refusal(&reply) {
            return Ok(format!("{} · {text}", unnamed));
        }
        let Ok(atlas::Reply::Areas(page)) = atlas::decode_reply(&reply.payload) else {
            return Ok(format!(
                "{} · {}",
                unnamed,
                tr!("The server returned an invalid atlas reply.")
            ));
        };
        if page.parent != region || page.after != after {
            return Ok(format!(
                "{} · {}",
                unnamed,
                tr!("The server returned a different atlas page.")
            ));
        }
        if let Some(area) = page.areas.into_iter().find(|area| area.id == subarea) {
            return Ok(area.name);
        }
        let Some(next) = page.next else {
            return Ok(format!(
                "{} · {}",
                unnamed,
                tr!("The atlas has no name for this subarea.")
            ));
        };
        after = next;
    }
}
