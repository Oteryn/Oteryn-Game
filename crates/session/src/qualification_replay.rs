//! Opt-in wire capture and respawn replay for the C20d qualification journey.
use super::*;
use std::{cell::RefCell, io::Cursor};

const MAX_CAPTURE_BYTES: usize = 32 * 1024 * 1024;

tokio::task_local! {
    static INBOUND: RefCell<Option<Vec<u8>>>;
    static COMMANDS: RefCell<Option<Vec<u8>>>;
}

/// Run a qualification journey with a bounded inbound frame recorder on this task.
pub async fn capture_inbound<T>(journey: impl Future<Output = T>) -> T {
    INBOUND
        .scope(
            RefCell::new(Some(Vec::new())),
            COMMANDS.scope(RefCell::new(Some(Vec::new())), journey),
        )
        .await
}

pub(super) fn record(prefix: [u8; 4], body: &[u8]) {
    let _ = INBOUND.try_with(|slot| append(slot, prefix, body));
}

pub(super) fn record_outbound_command(prefix: [u8; 4], body: &[u8]) {
    let _ = COMMANDS.try_with(|slot| {
        if decode_wire_envelope(body)
            .is_ok_and(|frame| frame.message_type() == MessageType::ClientCommand)
        {
            append(slot, prefix, body);
        }
    });
}

fn append(slot: &RefCell<Option<Vec<u8>>>, prefix: [u8; 4], body: &[u8]) {
    let mut slot = slot.borrow_mut();
    if let Some(bytes) = slot.as_mut() {
        if bytes.len() + prefix.len() + body.len() > MAX_CAPTURE_BYTES {
            *slot = None;
        } else {
            bytes.extend_from_slice(&prefix);
            bytes.extend_from_slice(body);
        }
    }
}

/// Stop recording post-admission client commands. Bootstrap material is never retained.
pub fn finish_commands() -> Option<Vec<u8>> {
    COMMANDS
        .try_with(|slot| slot.borrow_mut().take())
        .ok()
        .flatten()
}

/// Stop the recorder. An overflow invalidates the whole transcript.
pub fn finish_capture() -> Option<Vec<u8>> {
    INBOUND
        .try_with(|slot| slot.borrow_mut().take())
        .ok()
        .flatten()
}

/// Terminal hit established independently from the committed death and server HP record.
#[derive(Clone, Copy)]
pub struct TerminalHit {
    pub attacker: world_spatial_entities::EntityRef,
    pub damage: u32,
    pub server_sequence: u64,
    pub restore_sequence: u64,
}

/// Re-admit from the original wire baseline and validate the complete sequence through respawn.
/// Use the native state-delta handler for each post-admission frame.
pub async fn replay_respawn(
    capture: Vec<u8>,
    admission: Admission<'_>,
    live_session: GameSessionId,
    final_sequence: u64,
    temple: world_spatial::ActorPosition,
    max_health: u32,
    verified_death_cell: Option<world_spatial::ActorPosition>,
    terminal_hit: Option<TerminalHit>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if capture.is_empty() || capture.len() > MAX_CAPTURE_BYTES {
        return Err("invalid C20d capture length".into());
    }
    let mut session = Session::admit(
        tokio::io::join(Cursor::new(capture), tokio::io::sink()),
        admission,
    )
    .await?;
    verify_respawn(
        &mut session,
        live_session,
        final_sequence,
        temple,
        max_health,
        verified_death_cell,
        terminal_hit,
    )
    .await
}

/// Apply the captured terminal publication through the admitted Session's native handlers.
pub async fn verify_respawn<S: SessionStream>(
    session: &mut Session<S>,
    live_session: GameSessionId,
    final_sequence: u64,
    temple: world_spatial::ActorPosition,
    max_health: u32,
    verified_death_cell: Option<world_spatial::ActorPosition>,
    terminal_hit: Option<TerminalHit>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if session.join_snapshot().game_session_id != live_session
        || session.world_spatial.actor_position == temple
        || !session
            .actor_vitals
            .is_some_and(|vitals| vitals.max_health == max_health)
    {
        return Err("C20d replay baseline does not match the live session".into());
    }
    let mut lethal = false;
    let mut returned = false;
    let mut exact_terminal_fact = false;
    let mut exact_restore = false;
    let mut exact_attacker_visible = terminal_hit.is_some_and(|hit| {
        session
            .world_entities()
            .and_then(|world| world.get(&hit.attacker))
            .is_some_and(visible_spider)
    });
    let mut first = [0];
    while session.stream.read(&mut first).await? != 0 {
        let frame = framing::read_frame_after(&mut session.stream, first[0]).await?;
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(Direction::ServerToClient, true)?;
        session.check_generation(&envelope)?;
        match envelope.message_type() {
            MessageType::LivenessProbe => {
                session.answer_probe(envelope.payload()).await?;
            }
            MessageType::SnapshotBegin => {
                let before = session.world_spatial.actor_position;
                session.replace_snapshot(envelope.payload()).await?;
                returned |= (lethal || terminal_hit.is_some())
                    && before != temple
                    && verified_death_cell.is_none_or(|cell| before == cell)
                    && session.world_spatial.actor_position == temple;
            }
            MessageType::CommandResult => {
                return Err("unclaimed command result in C20d respawn replay".into());
            }
            MessageType::StateDelta => {
                let sequence = session.next_sequence(&envelope)?;
                let before = session.world_spatial.actor_position;
                match session.apply_state_delta(sequence, envelope.payload())? {
                    SessionEvent::WorldSpatialEntities(delta) => {
                        exact_attacker_visible |= terminal_hit.is_some_and(|hit| {
                            delta
                                .value
                                .enter
                                .iter()
                                .chain(&delta.value.update)
                                .any(|entity| {
                                    entity.entity == hit.attacker && visible_spider(entity)
                                })
                        });
                    }
                    SessionEvent::ActorVitals(delta) => {
                        exact_restore |= terminal_hit.is_some_and(|hit| {
                            sequence == hit.restore_sequence
                                && delta.value.health == max_health
                                && delta.value.max_health == max_health
                        });
                        lethal |= delta.value.health == 0
                            && before != temple
                            && verified_death_cell.is_none_or(|cell| before == cell);
                    }
                    SessionEvent::AnalyserAttributedFacts(delta) => {
                        use analyser_transport::{AnalyserDamageSource, AnalyserFact};
                        if let Some(hit) =
                            terminal_hit.filter(|hit| sequence == hit.server_sequence)
                        {
                            let final_damage =
                                delta.value.iter().rev().find(|fact| {
                                    matches!(fact.fact, AnalyserFact::DamageInput { .. })
                                });
                            exact_terminal_fact = final_damage.is_some_and(|fact| {
                                fact.attacker == Some(hit.attacker)
                                    && matches!(fact.fact, AnalyserFact::DamageInput {
                                        source: AnalyserDamageSource::Creature(_),
                                        value,
                                        ..
                                    } if value.get() == hit.damage)
                            });
                        }
                    }
                    _ => {}
                }
                returned |= (lethal || terminal_hit.is_some())
                    && before != temple
                    && verified_death_cell.is_none_or(|cell| before == cell)
                    && session.world_spatial.actor_position == temple;
            }
            other => return Err(format!("unexpected frame in C20d replay: {other:?}").into()),
        }
    }
    if !returned
        || (terminal_hit.is_some()
            && (!exact_terminal_fact || !exact_attacker_visible || !exact_restore))
        || session.last_server_sequence != final_sequence
        || session.world_spatial.actor_position != temple
        || !session
            .actor_vitals
            .is_some_and(|v| v.health == max_health && v.max_health == max_health)
    {
        return Err("C20d replay did not reproduce the live respawn".into());
    }
    Ok(())
}

fn visible_spider(entity: &world_spatial_entities::WorldSpatialEntity) -> bool {
    entity.kind == world_spatial_entities::EntityKind::Creature
        && entity
            .display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            == Some("Poison Spider")
}
