//! Strict transport reader for E01's server-to-client recordings.
use super::{EntityRef, item_view, logout, npc_service, npc_shop, wire};
use std::collections::BTreeMap;
use wire::world_spatial_entities::{self as spatial, EntityFields, EntityKind};
use wire::{
    CommandResultView, CommandStatus, Direction, MessageType, ServerAcceptedFields, StateDeltaView,
    WireEnvelopeView,
};

pub(super) type ReplayResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(super) fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

pub(super) struct Tape<'a> {
    pub(super) accepted: ServerAcceptedFields,
    pub(super) inventory: Vec<u8>,
    pub(super) closed_conversation: Vec<u8>,
    pub(super) closed_window: Vec<u8>,
    pub(super) commands: Vec<Exchange<'a>>,
    entities: spatial::WorldSpatialEntitiesSnapshot,
}

pub(super) struct Exchange<'a> {
    pub(super) result: CommandResultView<'a>,
    deltas: Vec<StateDeltaView<'a>>,
}

impl<'a> Exchange<'a> {
    pub(super) fn delta(&self, domain: u32) -> ReplayResult<&'a [u8]> {
        let mut found = self.deltas.iter().filter(|delta| delta.domain_id == domain);
        let delta = found.next().ok_or_else(|| {
            format!(
                "command {} has no domain {domain} delta",
                self.result.command_id
            )
        })?;
        if delta.delta_type != 1 || found.next().is_some() {
            return Err(format!(
                "command {} has unexpected domain {domain} deltas",
                self.result.command_id
            )
            .into());
        }
        Ok(delta.payload)
    }

    pub(super) fn has_delta(&self, domain: u32) -> bool {
        self.deltas.iter().any(|delta| delta.domain_id == domain)
    }

    pub(super) fn npc_ok(&self) -> ReplayResult {
        assert_eq!(
            npc_service::decode_npc_intent_result(self.result.payload).map_err(debug)?,
            npc_service::NpcIntentDisposition::Ok,
            "NPC command {}",
            self.result.command_id,
        );
        Ok(())
    }

    pub(super) fn logout(&self) -> ReplayResult {
        assert_eq!(
            logout::decode_logout_result(self.result.payload).map_err(debug)?,
            logout::LogoutResult::Accepted
        );
        Ok(())
    }
}

impl<'a> Tape<'a> {
    pub(super) fn read(mut bytes: &'a [u8]) -> ReplayResult<Self> {
        let accepted = frame(&mut bytes)?;
        accepted.validate(Direction::ServerToClient, false)?;
        let accepted =
            wire::decode_server_accepted(payload(&accepted, MessageType::ServerAccepted)?)?;
        let capabilities = [
            npc_service::CAPABILITY_NPC_SERVICE_V1,
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            logout::CAPABILITY_LOGOUT_V1,
            npc_shop::CAPABILITY_NPC_SHOP_V1,
            wire::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
        ];
        if accepted.selected_capabilities != capabilities
            || accepted.next_command_id != 1
            || accepted.current_server_sequence != 0
        {
            return Err("E01 requires fresh, unreplayed admission".into());
        }

        let mut next = || -> ReplayResult<WireEnvelopeView<'a>> {
            let envelope = frame(&mut bytes)?;
            envelope.validate(Direction::ServerToClient, true)?;
            if envelope.connection_generation() != accepted.connection_generation {
                return Err("E01 frame from a different connection generation".into());
            }
            Ok(envelope)
        };
        let begin = wire::decode_snapshot_begin(payload(&next()?, MessageType::SnapshotBegin)?)?;
        if begin.target_server_sequence != 0 || begin.chunk_count == 0 {
            return Err("E01 admission snapshot is not a fresh baseline".into());
        }
        let mut body = Vec::new();
        for expected in 0..begin.chunk_count {
            let envelope = next()?;
            let payload = payload(&envelope, MessageType::SnapshotChunk)?;
            let (index, data) = wire::decode_snapshot_chunk_framing(payload)?;
            if index != expected || wire::decode_snapshot_id(payload)? != begin.snapshot_id {
                return Err("E01 snapshot chunk mismatch".into());
            }
            body.extend_from_slice(data);
        }
        if wire::decode_snapshot_id(payload(&next()?, MessageType::SnapshotCommit)?)?
            != begin.snapshot_id
            || u64::try_from(body.len())? != begin.total_encoded_bytes
        {
            return Err("E01 snapshot commit mismatch".into());
        }
        let domains = wire::decode_snapshot_body(&body)?;
        let mut revisions: BTreeMap<_, _> =
            domains.iter().map(|d| (d.domain_id, d.revision)).collect();
        let snapshot = |id| {
            domains
                .iter()
                .find(|domain| domain.domain_id == id)
                .map(|domain| domain.payload)
                .ok_or("missing E01 admission domain")
        };
        let inventory = snapshot(item_view::STATE_DOMAIN_CHARACTER_INVENTORY)?.to_vec();
        let closed_conversation = snapshot(npc_service::STATE_DOMAIN_NPC_CONVERSATION)?.to_vec();
        let closed_window = snapshot(npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW)?.to_vec();
        let (entities, _) = spatial::decode_world_spatial_entities_snapshot_with_fields(
            snapshot(wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY)?,
            EntityFields::selected(&accepted.selected_capabilities),
        )
        .map_err(debug)?;

        let mut sequence = begin.target_server_sequence;
        let mut commands: Vec<Exchange<'a>> = Vec::new();
        while !bytes.is_empty() {
            let envelope = frame(&mut bytes)?;
            envelope.validate(Direction::ServerToClient, true)?;
            if envelope.connection_generation() != accepted.connection_generation {
                return Err("E01 frame from a different connection generation".into());
            }
            if envelope.message_type() == MessageType::LivenessProbe {
                wire::decode_liveness_probe(envelope.payload())?;
                continue;
            }
            sequence += 1;
            if envelope.server_sequence() != sequence {
                return Err("E01 non-contiguous server sequence".into());
            }
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = wire::decode_command_result(envelope.payload())?;
                    if result.command_id != u64::try_from(commands.len())? + 1
                        || result.status != CommandStatus::Accepted
                        || result.error_code != 0
                    {
                        return Err(format!("E01 missing or refused command: {result:?}").into());
                    }
                    commands.push(Exchange {
                        result,
                        deltas: Vec::new(),
                    });
                }
                MessageType::StateDelta => {
                    let delta = wire::decode_state_delta(envelope.payload())?;
                    let at = revisions
                        .get_mut(&delta.domain_id)
                        .ok_or("E01 delta without baseline")?;
                    if *at != delta.base_revision {
                        return Err("E01 discontinuous domain revision".into());
                    }
                    *at = delta.new_revision;
                    if let Some(exchange) = commands.last_mut() {
                        exchange.deltas.push(delta);
                    } else if delta.domain_id
                        != wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                    {
                        return Err("E01 state change before the first command".into());
                    }
                }
                _ => {
                    return Err(
                        format!("E01 unexpected frame {:?}", envelope.message_type()).into(),
                    );
                }
            }
        }
        Ok(Self {
            accepted,
            inventory,
            closed_conversation,
            closed_window,
            commands,
            entities,
        })
    }

    pub(super) fn npc(&self, name: &str) -> ReplayResult<EntityRef> {
        let mut matching = self.entities.entities.iter().filter(|entity| {
            entity.kind == EntityKind::Npc
                && entity
                    .display_name
                    .as_ref()
                    .is_some_and(|value| value.as_str().is_ok_and(|value| value == name))
        });
        let found = matching
            .next()
            .ok_or_else(|| format!("E01 missing admitted NPC {name}"))?;
        assert!(matching.next().is_none(), "E01 duplicate NPC name {name}");
        Ok(found.entity)
    }
}

fn frame<'a>(bytes: &mut &'a [u8]) -> ReplayResult<WireEnvelopeView<'a>> {
    let (length, tail) = bytes
        .split_at_checked(4)
        .ok_or("missing E01 frame length")?;
    let length = usize::try_from(u32::from_be_bytes(length.try_into()?))?;
    let (body, remaining) = tail
        .split_at_checked(length)
        .ok_or("truncated E01 server frame")?;
    *bytes = remaining;
    Ok(wire::decode_wire_envelope(body)?)
}

fn payload<'a>(frame: &WireEnvelopeView<'a>, expected: MessageType) -> ReplayResult<&'a [u8]> {
    if frame.message_type() != expected {
        return Err(format!("E01 expected {expected:?}, got {:?}", frame.message_type()).into());
    }
    Ok(frame.payload())
}
