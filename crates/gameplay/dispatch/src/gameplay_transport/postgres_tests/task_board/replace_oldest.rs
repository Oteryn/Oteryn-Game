use super::*;

#[test]
fn task_board_replacement_rotates_fifo_once_and_does_not_change_balance() -> TestResult {
    postgres_case("p04_replace_oldest", async |owner, h, mut admitted| {
        let kind = wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN;
        let claim = request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?;
        let replace = request(wire::full::ACTION_REPLACE_OLDEST_BOUNTY_TOKEN, 0, "")?;
        for count in 1..=10 {
            let reply = command(owner, &mut admitted, kind, &claim).await?;
            assert_eq!((reply.refusal, reply.bounty.rerolls), (0, count));
            advance_reset(h).await?;
        }
        let before: task_board::full::TaskBoardData =
            serde_json::from_value(durable_board(h).await?)?;
        assert_eq!(before.reroll_token_days.len(), 10);
        let reply = command(owner, &mut admitted, kind, &replace).await?;
        assert_eq!((reply.refusal, reply.bounty.rerolls), (0, 10));
        assert!(reply.bounty.daily_bounty_claimed_for_committed_reset);
        let after: task_board::full::TaskBoardData =
            serde_json::from_value(durable_board(h).await?)?;
        assert_eq!(after.reroll_token_days[..9], before.reroll_token_days[1..]);
        assert_eq!(after.reroll_token_days[9], after.daily_bounty_claim_day);
        assert!(after.daily_bounty_claim_day > before.daily_bounty_claim_day);
        assert_eq!(
            command(owner, &mut admitted, kind, &replace).await?.refusal,
            5
        );
        assert_eq!(token_ledger(h).await?, (10, 10));
        let spent = board(owner, &mut admitted, 11, 0, "").await?;
        assert_eq!((spent.refusal, spent.bounty.rerolls), (0, 9));
        assert_eq!(
            command(owner, &mut admitted, kind, &claim).await?.refusal,
            5
        );
        assert_eq!(token_ledger(h).await?, (9, 11));
        Ok(())
    })
}
