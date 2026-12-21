use super::super::holder_turn::complete_after_holder_turn;
use super::*;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::npc_command::npc_bank_talk;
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
    let now = owner.owner_now();
    let greeting = talk(1, "hi", now).await;
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    assert!(!greeting.unknown);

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
    Ok(())
}
