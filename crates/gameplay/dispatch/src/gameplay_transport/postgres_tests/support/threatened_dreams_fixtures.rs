use super::classic_quests_fixtures::{install, progress, talk};

use super::fixture::Harness;

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};

use oteryn_gameplay_quests::quest::threatened_dreams as quest;

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

const MAELYRRA: &str = "oteryn:npc.maelyrra";

const AURITA: &str = "oteryn:npc.aurita";

const FAIRY: &str = "oteryn:npc.dancing_fairy";

const IKASSIS: &str = "oteryn:npc.ikassis";

const NIGHTMARE: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/nightmare_intruders";

const COUPLE: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission03_1";

const COUPLE_PROGRESS: &str =
    "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission03/unlikely_couple";

const START: &str = "oteryn:quest-transition/threatened-dreams/maelyrra-start";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    reconnect: bool,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use oteryn_protocol_oteryn::zones_nologout::{CAPABILITY_ZONES_NOLOGOUT_V1, ServerMessage};

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[16, CAPABILITY_ZONES_NOLOGOUT_V1],
    ).ok_or("quest notice capabilities")?;
    assert!(owner.server_messages_joined(*admitted));

    let [maelyrra, aurita, fairy, ikassis] =
        install(owner, admitted, [MAELYRRA, AURITA, FAIRY, IKASSIS]).await?;
    talk(owner, admitted, maelyrra, 2200, "hi").await?;
    talk(owner, admitted, maelyrra, 2201, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, NIGHTMARE).await?,
        0,
        "no confirmation before the source offer"
    );
    let offered = talk(owner, admitted, maelyrra, 2202, "mission").await?;
    assert_eq!(
        offered.as_slice(),
        quest::reply(MAELYRRA, 63).ok_or("source mission reply")?
    );

    // The former Maelyrra offer must not survive a different NPC conversation.
    talk(owner, admitted, aurita, 2203, "hi").await?;
    talk(owner, admitted, aurita, 2204, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 0);
    talk(owner, admitted, maelyrra, 2205, "hi").await?;
    talk(owner, admitted, maelyrra, 2206, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, NIGHTMARE).await?, 0);
    talk(owner, admitted, maelyrra, 2207, "mission").await?;

    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let mut stale = fence.item_fence();
    stale.character_lease_generation += 1;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let refused = owner
        .npc_talk(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 2208,
                item_fence: Some(stale),
            },
            NpcTalkIntent {
                npc_actor: maelyrra,
                text: "yes".into(),
            },
        )
        .await;
    // Maelyrra's "yes" also selects the item-gated barrier reward, so the shared
    // reward read sees the stale fence first and answers it as stale.
    assert_eq!(refused.disposition, NpcIntentDisposition::Stale);
    assert!(!refused.unknown);
    assert_eq!(progress(owner, admitted, authority, NIGHTMARE).await?, 0);

    // Lose the acknowledgement after the actual SQL commit. The exact original
    // request/reply remain pending and must reconcile through this adapter.
    let original = if reconnect { admitted.continuity.next_command_id } else { 2209 };
    owner
        .states
        .npc_conversations
        .fixture_interrupt_threatened_commit(admitted.game_session_id, original)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let current = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: original,
        item_fence: Some(current.item_fence()),
    };
    let command_stream = if reconnect {
        use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
        let ingress = &owner.states.command_ingress;
        ingress.admit(admitted.game_session_id);
        let mut stream = SessionCommandStream::open(Some(ingress), admitted).ok_or("original stream")?;
        assert!(matches!(
            stream.begin(original, admitted.continuity.connection_generation,
                admitted.continuity.server_sequence, false)
                .map_err(super::fixture::debug)?,
            CommandAction::Execute
        ));
        Some(stream)
    } else {
        None
    };
    let lost = owner
        .npc_talk(
            actor,
            command,
            NpcTalkIntent {
                npc_actor: maelyrra,
                text: "yes".into(),
            },
        )
        .await;
    drop(command_stream);
    assert!(lost.unknown, "the fault discards only the acknowledgement");
    assert!(lost.conversation.is_none());
    assert!(owner.take_server_notice(*admitted).is_none());
    assert_eq!(progress(owner, admitted, authority, NIGHTMARE).await?, 1);
    assert_eq!(
        progress(owner, admitted, authority, quest::QUESTLINE).await?,
        2
    );
    for (track, expected) in [
        (
            "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/kroazur_access",
            1,
        ),
        (
            "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/enfeebled_count",
            0,
        ),
        (
            "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/frazzlemaws_count",
            0,
        ),
        (
            "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission02_1",
            1,
        ),
    ] {
        assert_eq!(progress(owner, admitted, authority, track).await?, expected);
    }
    if reconnect {
        let resumed = resume_interleaved(owner, *admitted, original).await?;
        assert_eq!(
            owner.take_server_notice(resumed).map(|notice| notice.message),
            Some(ServerMessage::Advance("Your questlog has been updated.".into()))
        );
        assert!(owner.take_server_notice(resumed).is_none());
        eprintln!("POSTGRES_CASE_COMPLETED threatened_dreams_reconnect");
        return Ok(());
    }
    let wrong = UseCommand {
        command_id: 2210,
        ..command
    };
    assert!(
        owner.resume_npc_bank(actor, wrong).await.is_none(),
        "another command cannot take this receipt"
    );
    let replay = owner
        .resume_npc_bank(actor, command)
        .await
        .ok_or("retained Threatened reply")?;
    assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
    assert!(!replay.unknown);
    assert!(!replay.inventory_changed);
    assert_eq!(
        replay
            .conversation
            .ok_or("source replay speech")?
            .lines
            .as_slice(),
        quest::reply(MAELYRRA, 86).ok_or("source accepted speech")?
    );
    assert!(owner.resume_npc_bank(actor, command).await.is_none());
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(START)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        receipts, 1,
        "all six writes share one occurrence, including replay"
    );

    // Incomplete kills are a source refusal, never a fabricated success flag.
    talk(owner, admitted, maelyrra, 2211, "mission").await?;
    let incomplete = talk(owner, admitted, maelyrra, 2212, "yes").await?;
    assert_eq!(
        incomplete.as_slice(),
        quest::reply(MAELYRRA, 105).ok_or("source refusal")?
    );
    assert_eq!(progress(owner, admitted, authority, NIGHTMARE).await?, 1);

    // Two real NPCs write two distinct source tracks; a repeated spell is read-only.
    talk(owner, admitted, aurita, 2213, "hi").await?;
    talk(owner, admitted, aurita, 2214, "mission").await?;
    talk(owner, admitted, aurita, 2215, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 1);
    assert_eq!(
        progress(owner, admitted, authority, COUPLE_PROGRESS).await?,
        1
    );
    talk(owner, admitted, fairy, 2216, "hi").await?;
    let spell = talk(owner, admitted, fairy, 2217, "spell").await?;
    assert_eq!(
        spell.as_slice(),
        quest::reply(FAIRY, 58).ok_or("source spell")?
    );
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 1);
    assert_eq!(
        progress(owner, admitted, authority, COUPLE_PROGRESS).await?,
        2
    );
    let repeat = talk(owner, admitted, fairy, 2218, "spell").await?;
    assert_eq!(
        repeat.as_slice(),
        quest::reply(FAIRY, 66).ok_or("repeat spell")?
    );

    // The inventory-dependent Ikassis branch is not reachable merely by saying yes.
    talk(owner, admitted, ikassis, 2219, "hi").await?;
    let silence = talk(owner, admitted, ikassis, 2220, "yes").await?;
    assert!(silence.is_empty());
    assert_eq!(
        progress(owner, admitted, authority, quest::ANIMALS).await?,
        0
    );
    let total:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key LIKE 'oteryn:quest-transition/threatened-dreams/%'")
        .fetch_one(&h.pool).await?;
    assert_eq!(
        total, 3,
        "start, Aurita and Dancing Fairy only; no static, stale or duplicate receipt"
    );
    Ok(())
}


async fn resume_interleaved(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    original: u64,
) -> TestResult<AdmittedSession> {
    use crate::gameplay_transport::connection::{ControlLossResult, ResumeAttempt};
    use super::fixture::debug;
    owner.server_messages_left(admitted);
    assert_eq!(
        owner.lose_control(admitted, std::time::Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = super::house_transfer_fixtures::RecoverySource::token(2)?;
    use crate::gameplay_transport::npc_command::LOST_QUEST_NPC_READ_BARRIER;
    let barrier = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let attempt = ResumeAttempt {
        game_session_id: admitted.game_session_id,
        recovery_material: token.as_bytes(),
        transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[2; 16])
            .map_err(debug)?,
        last_applied_server_sequence: admitted.continuity.server_sequence,
        supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
    };
    let receipt_pending = crate::foundation::CommandRef::new(
        admitted.game_session_id, crate::foundation::CommandId::new(original).map_err(debug)?,
    );
    let race = async {
        barrier.0.notified().await;
        let old = {
            let _runtime = owner.runtime.lock().await;
            let mut lost = owner.states.lost.lock().map_err(|_| "lost session")?;
            let current = lost.get_mut(&admitted.game_session_id).ok_or("lost actor")?;
            let old = *current;
            current.item_fence = None;
            old
        };
        barrier.1.notify_one();
        barrier.0.notified().await;
        assert!(owner.states.command_ingress.reconcilable(receipt_pending));
        assert!(owner.take_server_notice(admitted).is_none());
        {
            let _runtime = owner.runtime.lock().await;
            owner.states.lost.lock().map_err(|_| "lost session")?
                .insert(admitted.game_session_id, old);
        }
        barrier.1.notify_one();
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let resumed = tokio::time::timeout(std::time::Duration::from_secs(12), async {
        let recovery = LOST_QUEST_NPC_READ_BARRIER.scope(barrier.clone(), owner.resume(attempt));
        let mut recovery = std::pin::pin!(recovery);
        tokio::select! {
            biased;
            interleaving = race => {
                interleaving?;
                recovery.await.map_err(debug)
            }
            early = recovery.as_mut() =>
                Err(format!("resume returned before recovery re-proof: {early:?}").into()),
        }
    }).await??;
    assert_eq!(resumed.continuity.connection_generation, 2);
    assert_eq!(resumed.continuity.next_command_id, original + 1);
    assert!(owner.server_messages_joined(resumed));
    Ok(resumed)
}

pub(super) async fn exercise_other_reconnect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    family: &str,
) -> TestResult {
    use super::fixture::debug;
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities, npc_command::DROP_QUEST_NPC_ACK,
        session_ingress::{CommandAction, SessionCommandStream},
    };
    use oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1;

    let (npc_key, offer, answer, transition) = match family {
        "catalogue" => (
            "oteryn:npc.tereban", "mission", "yes",
            "oteryn:quest-npc/a_father_s_burden_quest/tereban_functions/mission-accept",
        ),
        "liquid-black" => (
            "oteryn:npc.scrutinon", "quirefang", "visitor",
            oteryn_gameplay_quests::quest::liquid_black::START,
        ),
        _ => return Err("unknown recovery fixture".into()),
    };
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(), &[16, CAPABILITY_ZONES_NOLOGOUT_V1],
    ).ok_or("quest notice capabilities")?;
    assert!(owner.server_messages_joined(*admitted));
    let [npc] = install(owner, admitted, [npc_key]).await?;
    talk(owner, admitted, npc, 2200, "hi").await?;
    owner.reload_quest_copy(admitted.game_session_id).await;
    let offered = talk(owner, admitted, npc, 2201, offer).await?;
    if family == "liquid-black" {
        use oteryn_gameplay_quests::quest::liquid_black::{Reply, reply};
        assert_eq!(offered, reply(Reply::ScrutinonQuirefang).ok_or("Scrutinon offer")?);
    }
    owner.clock_origin = owner.clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let current = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "fence")?.ok_or("fence")?;
    let original = admitted.continuity.next_command_id;
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(original).map_err(debug)?);
    let ingress = &owner.states.command_ingress;
    ingress.admit(admitted.game_session_id);
    let mut stream = SessionCommandStream::open(Some(ingress), admitted).ok_or("original stream")?;
    assert!(matches!(
        stream.begin(original, admitted.continuity.connection_generation,
            admitted.continuity.server_sequence, false).map_err(debug)?,
        CommandAction::Execute
    ));
    let lost = DROP_QUEST_NPC_ACK.scope(reference, owner.npc_talk(
        admitted.runtime_actor.ok_or("actor")?,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: original,
            item_fence: Some(current.item_fence()),
        },
        NpcTalkIntent { npc_actor: npc, text: answer.into() },
    )).await;
    drop(stream);
    assert!(lost.unknown, "{family} expected lost acknowledgement, got {:?}", lost.disposition);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1")
        .bind(transition).fetch_one(&h.pool).await?;
    assert_eq!(receipts, 1);
    let _resumed = resume_interleaved(owner, *admitted, original).await?;
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1")
        .bind(transition).fetch_one(&h.pool).await?;
    assert_eq!(receipts, 1);
    eprintln!("POSTGRES_CASE_COMPLETED quest_npc_reconnect family={family}");
    Ok(())
}
