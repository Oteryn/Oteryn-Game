//! Fandom, Friday. Neither of the first two quotes qualifies the sword.
use super::super::grizzly_npc_fixtures::wire;
use super::*;

pub(super) async fn retry(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    track: &str,
) -> TestResult {
    prepare_item(owner, a, 3035, 16, 224).await?;
    let expensive: &[&str] = &["crimson sword", "forge", "no", "yes"];
    let cheap: &[&str] = &["crimson sword", "forge", "no", "no", "yes"];
    for (words, cost) in [(expensive, 10), (cheap, 3), (cheap, 3)] {
        let gold = carried(h, 3035).await?;
        let smith = visit(owner, a, "oteryn:npc.uzgod").await?;
        let mut next = a.continuity.next_command_id;
        say(owner, a, smith, &mut next, words).await?;
        wire::talk(owner, a, smith, &[(next - 1, "yes")]).await?;
        assert_eq!(carried(h, 3035).await?, gold - cost);
        assert_eq!(carried(h, 5880).await?, 3);
        assert_eq!(carried(h, 7385).await?, 1);
        assert_eq!(value(owner, a, track).await?, 9);
        owner.refresh_quest_session(a.game_session_id, false).await;
        let next = a.continuity.next_command_id;
        wire::talk_refused(
            owner,
            a,
            smith,
            &[(next, "hi"), (next + 1, "crimson sword")],
        )
        .await?;
        let rashid = visit(owner, a, RASHID_NPC_KEY).await?;
        let mut next = a.continuity.next_command_id;
        say(owner, a, rashid, &mut next, &["sword"]).await?;
        wire::talk(owner, a, rashid, &[(next - 1, "sword")]).await?;
        assert_eq!(value(owner, a, track).await?, 9);
        assert_eq!(carried(h, 7385).await?, 0);
        assert_eq!(carried(h, 3035).await?, gold - cost);
    }
    Ok(())
}
