use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::{local, native_journal_description_and_resume, wire};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::quest::{
    make_believe::{CULT_INITIATE, QUEST, THALASSARA},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    self as protocol, ClientCommandValue, MessageType, world_object,
    world_spatial::{self, StepDirection, StepDisposition},
};

pub(super) const NAME: &str = "make-believe-recifar-disguise";
const STORY: &str = "oteryn:quest-progress/make-believe/story";
const CUSTODIAN: &str = "oteryn:creature.moonsilver_custodian";
const INITIATE: Position = at(34108, 32589, -7);
const WRONG_CORPSE: Position = at(34107, 32589, -7);
const CORPSE_APPROACH: Position = at(34107, 32590, -7);
pub(super) const START: Position = at(34108, 32621, -7);
const DIG_SITE: Position = at(34093, 32372, -8);

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, START, &[INITIATE, DIG_SITE])
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    super::shards_research_fixtures::enable_native_views(owner, admitted)?;
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, owner.character, 300)
        .await?;
    let hash = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(QUEST))
        .ok_or("saved Make Believe pin")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(STORY.into(), 3), (THALASSARA.into(), 3)],
        119,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&hash))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let actor = admitted.runtime_actor.ok_or("Recifar player")?;
    step_to_gate(owner, admitted).await?;
    assert_eq!(stage(owner, admitted).await?, 3);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(START),
        "the native portal must refuse a player without the robe"
    );
    super::classic_quests_fixtures::travel(owner, admitted, CORPSE_APPROACH).await?;
    let (wrong, right) = {
        let mut runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin().clone();
        let wrong = runtime
            .realize_native_qualification_spawn(pin.clone(), CUSTODIAN, local(WRONG_CORPSE))
            .map_err(debug)?
            .actor;
        let right = runtime
            .realize_native_qualification_spawn(pin, CULT_INITIATE, local(INITIATE))
            .map_err(debug)?
            .actor;
        (wrong, right)
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, wrong, 9010, CUSTODIAN,
    )
    .await?;
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner,
        admitted,
        right,
        9011,
        CULT_INITIATE,
    )
    .await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .iter()
            .filter(|corpse| corpse.item.production_key == "oteryn:item.tibia.i54568")
            .count(),
        2
    );

    assert_eq!(
        corpse_use(owner, admitted, wrong.corpse_identity()).await?,
        world_object::UseDisposition::Rejected
    );
    assert_eq!(
        stage(owner, admitted).await?,
        3,
        "the corpse appearance alone can never earn entry"
    );
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Recifar USE clock")?;
    assert_eq!(
        corpse_use(owner, admitted, right.corpse_identity()).await?,
        world_object::UseDisposition::Committed
    );
    assert_eq!(stage(owner, admitted).await?, 4);
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let conditions = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("Recifar player conditions")?
            .owned_conditions();
        assert!(
            crate::durability::reward_claim_mint::QuestActorConditionProof::wears_cult_look(
                conditions,
                owner.owner_now().get()
            )
        );
    }
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Infiltrate the Cult",
        false,
    )
    .await?;
    assert!(journal.contains("wearing the cult robes"), "{journal}");
    super::classic_quests_fixtures::travel(owner, admitted, START).await?;
    assert_eq!(step_to_gate(owner, admitted).await?, StepDisposition::Moved);
    assert_eq!(stage(owner, admitted).await?, 5);
    {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(DIG_SITE)
        );
        let states = owner.states.spell_states.lock().await;
        let conditions = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("dig site player conditions")?
            .owned_conditions();
        assert!(
            !crate::durability::reward_claim_mint::QuestActorConditionProof::wears_cult_look(
                conditions,
                owner.owner_now().get()
            )
        );
    }
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_character_quest_receipts
         WHERE transition_key IN ($1,$2) ORDER BY original_character_revision",
    )
    .bind(oteryn_gameplay_quests::quest::make_believe::CULT_CORPSE_USE)
    .bind(oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        receipts,
        [
            oteryn_gameplay_quests::quest::make_believe::CULT_CORPSE_USE,
            oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL
        ]
    );
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Infiltrate the Cult",
        true,
    )
    .await?;
    assert!(
        journal.contains("gong and the three coloured mechanisms"),
        "{journal}"
    );
    Ok(())
}

async fn stage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<i64> {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Recifar quest fence")?;
    let copy = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    copy.tracks()
        .get(THALASSARA)
        .copied()
        .ok_or_else(|| "Pocaro's saved clearance is missing".into())
}

async fn step_to_gate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<StepDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Recifar STEP clock")?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        world_spatial::encode_step_intent(StepDirection::West),
    )
    .await?;
    world_spatial::decode_step_result(&reply).map_err(debug)
}

async fn corpse_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    identity: [u8; 16],
) -> TestResult<world_object::UseDisposition> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let current = *admitted;
    let play = async move {
        use protocol::world_spatial_entities::{
            EntityDetail, EntityFields, decode_world_spatial_entities_snapshot_with_fields,
        };
        use tokio::io::AsyncWriteExt;
        let capabilities = current.continuity.selected_capabilities.as_slice();
        let mut selected = None;
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = protocol::decode_wire_envelope(&raw).map_err(debug)?;
            match frame.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) =
                        protocol::decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                    for domain in domains.into_iter().filter(|d| {
                        d.domain_id == world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                    }) {
                        let (snapshot, _) = decode_world_spatial_entities_snapshot_with_fields(
                            domain.payload,
                            EntityFields::selected(capabilities),
                        )
                        .map_err(debug)?;
                        selected = selected.or_else(|| {
                            snapshot.entities.iter().find_map(|payload| {
                                if payload.entity.identity != identity {
                                    return None;
                                }
                                match payload.detail {
                                    EntityDetail::Object { item_handle, .. }
                                    | EntityDetail::ObjectWithAppearance { item_handle, .. } => {
                                        item_handle
                                    }
                                    _ => None,
                                }
                            })
                        });
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let payload =
            world_object::encode_use_item_intent(selected.ok_or("native spatial corpse handle")?);
        let command = protocol::encode_client_command(
            current.continuity.connection_generation,
            &ClientCommandValue {
                command_id: current.continuity.next_command_id,
                command_type: world_object::COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &command).await?;
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = protocol::decode_wire_envelope(&raw).map_err(debug)?;
            if frame.message_type() == MessageType::CommandResult {
                let result = protocol::decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(result.command_id, current.continuity.next_command_id);
                client.shutdown().await?;
                return world_object::decode_use_result(result.payload).map_err(debug);
            }
        }
    };
    let (end, result) = tokio::join!(
        serve_admitted(&mut server, current, owner, IDLE_LIVENESS),
        play,
    );
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("Recifar use connection ended: {end:?}").into());
    };
    *admitted = next;
    result
}
