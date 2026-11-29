// The TLS capture contains every byte the live Session consumed through pickup.
// Gate the pickup response until the production drag submits its actual command.
use super::i18b::ReplayError;
use oteryn_session::test_support::wire::{self, MessageType, item_view};
use oteryn_session::test_support::{ReplayControl, ReplayWire, replay_production_path};
use oteryn_session::{Admission, CharacterId, Session, SessionEvent, read_frame};
use std::io;
use std::path::Path;
use std::time::Duration;

pub(super) struct Capture {
    pub session: Session<ReplayWire>,
    pub published: Vec<SessionEvent>,
    control: ReplayControl,
}

impl Capture {
    pub async fn before_pickup(
        root: &Path,
        character: &[u8],
        drop_boundary: usize,
        timeout: Duration,
    ) -> Result<Self, ReplayError> {
        let server = std::fs::read(root.join("i18b-server.bin"))?;
        let commands = std::fs::read(root.join("i18b-commands.bin"))?;
        if !(0 < drop_boundary && drop_boundary < server.len()) || commands.is_empty() {
            return Err("empty or incomplete I18b wire transcript".into());
        }
        let (mut session, control) = replay_production_path(
            server,
            commands.clone(),
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(character)?,
                admission_material: b"qualification replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: timeout,
            },
            drop_boundary,
        )
        .await?;
        let selection = item_view::ItemMoveSelection {
            equip_drop: session.is_selected(12),
            container_tree: session.is_selected(14),
            world_interaction: session.is_selected(11),
            manual_sort: session.is_selected(510),
        };
        let mut unread = commands.as_slice();
        let mut setup = Vec::new();
        while !unread.is_empty() {
            let frame = read_frame(&mut unread).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            if envelope.message_type() != MessageType::ClientCommand {
                continue;
            }
            let command = envelope.client_command(envelope.connection_generation())?;
            if command.command_type == item_view::COMMAND_TYPE_ITEM_MOVE_INTENT {
                let (intent, count) =
                    item_view::decode_item_move_intent_with_count_for(command.payload, selection)
                        .map_err(|error| format!("captured move: {error:?}"))?;
                if intent.destination == item_view::ItemMoveDestination::MainBackpack {
                    break;
                }
                let result = session
                    .move_item_counted(oteryn_session::item_movement::MoveRequest {
                        source: intent.source,
                        destination: intent.destination,
                        count,
                    })
                    .await?;
                setup.push(result.outcome);
            } else {
                use wire::{browse_field, item_look};
                let capability = match command.command_type {
                    browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT => {
                        browse_field::CAPABILITY_BROWSE_FIELD_V1
                    }
                    kind if Some(kind) == item_look::ITEM_LOOK_COMMAND_ID => {
                        item_look::ITEM_LOOK_CAPABILITY_ID.ok_or("item Look capability")?
                    }
                    kind => return Err(format!("unexpected captured setup command {kind}").into()),
                };
                let result = session
                    .gated_command(capability, command.command_type, command.payload)
                    .await?;
                if result.status != wire::CommandStatus::Accepted {
                    return Err("captured setup query was refused".into());
                }
            }
        }
        if setup
            != [
                item_view::ItemMoveOutcome::NotSupported,
                item_view::ItemMoveOutcome::Moved,
            ]
        {
            return Err("absent captured refusal or physical drop".into());
        }
        session.service_liveness(Duration::from_millis(20)).await?;
        if !control.segment_complete()? {
            return Err("production decoder left unread pre-pickup frames".into());
        }
        let published = session.take_events();
        Ok(Self {
            session,
            published,
            control,
        })
    }

    pub fn allow_pickup(&self) -> io::Result<()> {
        self.control.allow_remaining()
    }

    pub fn verify_complete(&self) -> io::Result<()> {
        self.control.verify_complete()
    }
}
