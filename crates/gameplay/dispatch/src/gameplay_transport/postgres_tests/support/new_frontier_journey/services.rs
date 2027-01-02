use super::super::qengine_rewards_fixtures::talk_outcome;
use super::*;

pub(super) async fn check(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    npc: EntityRef,
    index: usize,
    opened: bool,
) -> TestResult {
    let (name, _, approach) = CONTACTS[index];
    travel_to(owner, a, approach).await?;
    let start = 140000 + 100 * u64::try_from(index)? + if opened { 50 } else { 0 };
    for attempt in [0, 10] {
        let id = start + attempt;
        let greeting = talk_outcome(owner, a, npc, id, "hi").await?;
        if name == "murim" && !opened {
            assert_eq!(greeting.disposition, NpcIntentDisposition::Rejected);
            continue;
        }
        assert_eq!(greeting.disposition, NpcIntentDisposition::Ok, "{name}");
        let word = if name == "murim" { "balance" } else { "trade" };
        let reply = talk_outcome(owner, a, npc, id + 1, word).await?;
        if opened {
            assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "{name}");
            if name == "murim" {
                assert!(reply.conversation.is_some());
            } else {
                let window = reply.window.ok_or("shop window")?;
                assert_eq!(window.open.map(|pair| pair.0), Some(npc));
                assert!(!window.offers.is_empty(), "{name}");
            }
        } else {
            assert_eq!(reply.disposition, NpcIntentDisposition::Rejected, "{name}");
            assert!(reply.window.is_none());
        }
        talk_outcome(owner, a, npc, id + 2, "bye").await?;
        owner.refresh_quest_session(a.game_session_id, false).await;
    }
    Ok(())
}
