use super::*;

#[test]
fn replacing_a_full_daily_token_requires_confirmation_and_fresh_state()
-> Result<(), Box<dyn std::error::Error>> {
    let mut p = panel();
    p.daily_bounty_selected = true;
    p.daily_bounty_claimed_selected = true;
    for (count, claimed) in [(9, false), (11, false), (10, true)] {
        let bounty = &mut p.weekly.as_mut().ok_or("board")?.bounty;
        bounty.rerolls = count;
        bounty.daily_bounty_claimed_for_committed_reset = claimed;
        assert!(model::full_request(&mut p, model::FullIntent::ReplaceOldestBountyToken).is_none());
    }
    let bounty = &mut p.weekly.as_mut().ok_or("board")?.bounty;
    bounty.rerolls = 10;
    bounty.daily_bounty_claimed_for_committed_reset = false;
    p.daily_bounty_claimed_selected = false;
    assert!(model::full_request(&mut p, model::FullIntent::ReplaceOldestBountyToken).is_none());
    p.daily_bounty_claimed_selected = true;
    let (mut app, mut commands, _) = extra_fixture(p)?;
    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Bounty)))?;
    extra_click(&mut app, |kind| {
        matches!(kind, Kind::Extra(extras::Action::ReplaceOldestToken))
    })?;
    assert!(commands.try_recv().is_err());
    extra_click(&mut app, |kind| {
        matches!(kind, Kind::ConfirmExtra(extras::Action::ReplaceOldestToken))
    })?;
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("replacement command".into());
    };
    assert_eq!((command.capability, command.kind), (578, 6319));
    assert_eq!(command.payload, [8, 23, 16, 0, 26, 0]);
    assert!(commands.try_recv().is_err());
    Ok(())
}
