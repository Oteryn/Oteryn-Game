use super::super::holder_turn::complete_after_holder_turn;
use super::*;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::npc_command::npc_bank_talk;
use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
use oteryn_simulation_determinism::SemanticTimeMicros;

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    npc: EntityRef,
    revision: u64,
) -> TestResult {
    let talk = |command_id, text: &str, received_at| {
        npc_bank_talk(
            owner,
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: admitted.item_fence,
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            },
            received_at,
        )
    };
    // The command stream reserves the greeting as it does for a socket. A command that runs
    // for the first time has no receipt, and a word that moves no value reads nothing.
    let mut stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted)
        .ok_or("command stream")?;
    let reserved = stream
        .begin(
            1,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        )
        .map_err(debug)?;
    assert!(matches!(reserved, CommandAction::Execute));
    let now = owner.owner_now();
    let (greeting, passes) = crate::durability::observe_passes(talk(1, "hi", now)).await;
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    assert!(!greeting.unknown);
    assert_eq!(
        passes, 0,
        "a word without value waited for the durability holder"
    );

    let trade = talk(
        2,
        "trade",
        SemanticTimeMicros::from_micros(now.get() + 1_000_000),
    );
    let reply = complete_after_holder_turn(owner.root, trade).await?;
    assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
    assert!(!reply.unknown);
    let window = reply.window.ok_or("ordinary trade must open a window")?;
    assert_eq!(window.open, Some((npc, revision)));
    assert!(!window.offers.is_empty());

    // The control: a command that this stream did not reserve proves its receipts first.
    let later = SemanticTimeMicros::from_micros(now.get() + 3_000_000);
    let (repeated, passes) = crate::durability::observe_passes(talk(3, "hi", later)).await;
    assert!(!repeated.unknown);
    assert!(passes > 0, "an unreserved command skipped its receipts");
    Ok(())
}
