use super::{
    Outbox, PlayLink,
    mailbox::{
        Mailbox, lock,
        logout::{
            ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
            ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
        },
    },
};
use oteryn_client_runtime::{cyclopedia_map::geometry as atlas, raw_feature::FeatureCommand};
use oteryn_session::{COMMAND_BUSY_REFUSAL, CommandStatus, GatedCommandResult};

#[derive(Debug, Default)]
pub(super) struct State {
    selected: bool,
    pending: bool,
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
    pub fn subarea_initialize(&self, selected: bool) {
        lock(&self.0).subarea = State {
            selected,
            ..State::default()
        };
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn subarea_status(&self) -> (bool, String) {
        let mailbox = lock(&self.mailbox);
        (mailbox.subarea.selected, mailbox.subarea.text.clone())
    }

    /// Request the area at the actor's position when the server handles this lookup.
    pub fn request_subarea(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() {
            return;
        }
        mailbox.register_fifo_exchange(
            &self.commands,
            ExchangeRequest {
                kind: ExchangeKind::Read,
                command: FeatureCommand {
                    capability: oteryn_session::CAPABILITY_SUBAREA_V1,
                    kind: oteryn_session::COMMAND_TYPE_SUBAREA_QUERY,
                    payload: Vec::new(),
                },
                stamp: None,
                recovery: None,
                projection: Box::new(AreaRead {
                    sample: None,
                    name: None,
                    pages: 0,
                }),
            },
        );
    }
}

/// Name pages one lookup may follow: the full area list in full pages.
const MAX_ATLAS_PAGES: u8 = atlas::MAX_AREAS.div_ceil(atlas::AREA_PAGE) as u8;

#[derive(Debug)]
struct AreaRead {
    sample: Option<u64>,
    name: Option<(u32, u32, u16)>,
    pages: u8,
}

impl AreaRead {
    fn next_page(&self, region: u32, area: u32, after: u16) -> Option<ExchangeRequest> {
        let request = atlas::Request {
            area: region,
            floor: atlas::AREA_LIST,
            after,
        };
        Some(ExchangeRequest {
            kind: ExchangeKind::ReadContinuation,
            command: FeatureCommand {
                capability: oteryn_client_runtime::cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1,
                kind: oteryn_client_runtime::cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_QUERY,
                payload: atlas::encode_request(request).ok()?,
            },
            stamp: None,
            recovery: None,
            projection: Box::new(Self {
                sample: self.sample,
                name: Some((region, area, after)),
                pages: self.pages.saturating_add(1),
            }),
        })
    }
}

impl ExchangeProjection for AreaRead {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Subarea)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let panel = &mut mailbox.subarea;
        if !panel.selected || panel.pending {
            return false;
        }
        panel.pending = true;
        if self.name.is_none() {
            panel.sample_current = None;
            panel.text = tr!("Looking up the current subarea…").into();
        }
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.subarea.pending
            && self
                .sample
                .is_none_or(|sample| sample == mailbox.wire.revision())
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn observe_reply_position(&mut self, revision: u64, reply: &ExchangeReply) {
        if self.name.is_none()
            && self.sample.is_none()
            && matches!(reply, ExchangeReply::Feature(reply) if reply.status == CommandStatus::Accepted)
        {
            self.sample = Some(revision);
        }
    }

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        _: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            mailbox.subarea.text =
                tr!("The server refused the area lookup in this session.").into();
            return ExchangeReduction::Applied;
        };
        if self.sample.is_some() {
            mailbox.subarea.sample_current = Some(true);
        }
        let (text, child) = if let Some((region, area, after)) = self.name {
            let unnamed = lfmt!("Subarea {} (region {})", area, region);
            match atlas_name(&reply, region, area, after) {
                Ok(Ok(name)) => (name, None),
                Ok(Err(next)) => {
                    let child = (self.pages < MAX_ATLAS_PAGES)
                        .then(|| self.next_page(region, area, next))
                        .flatten();
                    (
                        format!("{unnamed} · {}", tr!("The atlas page limit was exceeded.")),
                        child,
                    )
                }
                Err(feedback) => (format!("{unnamed} · {feedback}"), None),
            }
        } else {
            match area_result(&reply) {
                Err(text) => (text.into(), None),
                Ok((region, area)) if !mailbox.properties.cyclopedia_map.selected => (
                    format!(
                        "{} · {}",
                        lfmt!("Subarea {} (region {})", area, region),
                        tr!("The World does not offer atlas names.")
                    ),
                    None,
                ),
                Ok((region, area)) => (
                    lfmt!("Subarea {} (region {})", area, region),
                    self.next_page(region, area, 0),
                ),
            }
        };
        if let Some(child) = child {
            // The fallback is useful if a position or scope barrier suppresses this child.
            mailbox.subarea.text = text;
            ExchangeReduction::Continue(child.into())
        } else {
            mailbox.subarea.text = text;
            ExchangeReduction::Applied
        }
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        if matches!(
            outcome,
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
        ) {
            return;
        }
        mailbox.subarea.pending = false;
        if let ExchangeOutcome::Released(reason) = outcome {
            mailbox.subarea.text = match reason {
                Release::QueueClosed => {
                    tr!("The session ended before the subarea could be queried.").into()
                }
                Release::Unavailable => {
                    if let Some((region, area, _)) = self.name {
                        format!(
                            "{} · {}",
                            lfmt!("Subarea {} (region {})", area, region),
                            tr!("The World does not offer atlas names.")
                        )
                    } else {
                        tr!("The server refused the area lookup in this session.").into()
                    }
                }
                _ => String::new(),
            };
        }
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

fn area_result(reply: &GatedCommandResult) -> Result<(u32, u32), &'static str> {
    if let Some(text) = refusal(reply) {
        return Err(text);
    }
    decode_area(&reply.payload)
        .ok_or(tr!("The server returned an invalid subarea reply."))?
        .ok_or(tr!("You are outside the mapped subareas."))
}

pub(super) fn decode_area(payload: &[u8]) -> Option<Option<(u32, u32)>> {
    match payload {
        [0, 0, 0, 0, 0, 0, 0, 0, 0] => Some(None),
        [1, a, b, c, d, e, f, g, h] => {
            let region = u32::from_le_bytes([*a, *b, *c, *d]);
            let subarea = u32::from_le_bytes([*e, *f, *g, *h]);
            (region != 0 && subarea != 0 && region != subarea).then_some(Some((region, subarea)))
        }
        _ => None,
    }
}

fn atlas_name(
    reply: &GatedCommandResult,
    region: u32,
    area: u32,
    after: u16,
) -> Result<Result<String, u16>, &'static str> {
    if let Some(text) = refusal(reply) {
        return Err(text);
    }
    let Ok(atlas::Reply::Areas(page)) = atlas::decode_reply(&reply.payload) else {
        return Err(tr!("The server returned an invalid atlas reply."));
    };
    if page.parent != region || page.after != after {
        return Err(tr!("The server returned a different atlas page."));
    }
    if let Some(area) = page.areas.into_iter().find(|entry| entry.id == area) {
        return Ok(Ok(area.name));
    }
    page.next
        .map(Err)
        .ok_or(tr!("The atlas has no name for this subarea."))
}

#[cfg(any(test, feature = "test-support"))]
mod paging_properties {
    use super::*;

    #[test]
    fn subarea_bounds_strictly_advancing_atlas_pages() -> Result<(), Box<dyn std::error::Error>> {
        let (link, _commands, _outbox) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        for width in [1_u16, 2, 3] {
            let mut read: Box<dyn ExchangeProjection> = Box::new(AreaRead {
                sample: Some(0),
                name: Some((1, u32::MAX, 0)),
                pages: 1,
            });
            let mut stopped = false;
            for page in 0..64 {
                let after = page * width;
                let payload = atlas::encode_reply(&atlas::Reply::Areas(atlas::AreaPage {
                    parent: 1,
                    after,
                    next: Some(after + width),
                    areas: (0..width)
                        .map(|index| atlas::Area {
                            id: u32::from(after + index) + 2,
                            parent: 1,
                            name: "area".into(),
                        })
                        .collect(),
                }))
                .map_err(|error| format!("{error:?}"))?;
                let reply = ExchangeReply::Feature(GatedCommandResult {
                    command_id: u64::from(page) + 1,
                    status: CommandStatus::Accepted,
                    server_sequence: u64::from(page) + 1,
                    payload,
                });
                match read.reduce(&mut mailbox, reply, false) {
                    ExchangeReduction::Continue(child) => {
                        read = child.projection;
                    }
                    _ => {
                        stopped = true;
                        break;
                    }
                }
            }
            assert!(stopped, "atlas did not stop within 64 pages, width={width}");
        }
        Ok(())
    }
}
