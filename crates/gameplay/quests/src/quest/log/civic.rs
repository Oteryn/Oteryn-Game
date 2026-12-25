use super::{JournalPiece, JournalText};
use crate::quest::{loader::load_embedded_quest_state, reward_callbacks, world_callbacks};
use oteryn_gameplay_world_change::owner::civic::rathleton;
use std::collections::BTreeMap;

#[test]
fn civic_rathleton_loads_native_ballots_routes_and_journal() -> Result<(), String> {
    let election = rathleton().ok_or("civic election")?;
    let lowered =
        load_embedded_quest_state("rathleton-test").map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    assert!(catalogue.track(&election.rights).is_some());
    let ballots = reward_callbacks::load_for(catalogue)?;
    for ballot in &election.ballots {
        let callback = ballots
            .iter()
            .find(|callback| callback.key == ballot.transition)
            .ok_or("missing vote")?;
        assert_eq!(callback.npc, election.npc);
        let transition = catalogue
            .transition(&callback.key)
            .ok_or("vote transition")?;
        let mut stored = BTreeMap::from([(election.spent_track.clone(), 0)]);
        let credit = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(credit[0].after, ballot.amount);
        let participant = reward_callbacks::participant_key(&callback.key, 0);
        let debit = catalogue.transition(&participant).ok_or("vote debit")?;
        stored.insert(election.rights.clone(), ballot.amount - 1);
        assert!(catalogue.evaluate(debit, &stored, 0).is_err());
        stored.insert(election.rights.clone(), ballot.amount);
        let debit = catalogue
            .evaluate(debit, &stored, 0)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(debit[0].after, 0);
    }
    let routes = world_callbacks::load()?;
    for route in &election.routes {
        assert!(
            routes
                .iter()
                .any(|callback| callback.key == route.transition
                    && callback.selector.native.is_some()
                    && callback.teleport.is_some())
        );
    }
    let log = super::loader::load_embedded_quest_log(&lowered)?;
    let journal = log
        .content
        .active()
        .quests()
        .iter()
        .find(|journal| journal.key == election.quest)
        .ok_or("civic journal")?;
    assert_eq!(
        journal.start.as_ref().map(|(track, _)| track),
        Some(&election.journal_track)
    );
    let mission = &journal.missions[0];
    assert_eq!(mission.end_value, 4);
    // The journal entry repeats the votes and the title of every rank.
    assert_eq!(mission.track, election.rank_track);
    assert_eq!(election.ranks.len(), 4);
    for (stage, rank) in (0..).zip(election.ranks.iter()) {
        let Some(JournalText::Template(pieces)) = mission.journal.entry(stage) else {
            return Err(format!("civic stage {stage}"));
        };
        assert_eq!(pieces[1], JournalPiece::Track(election.spent_track.clone()));
        assert_eq!(
            pieces[2],
            JournalPiece::Text(format!(
                ". Cast {} votes in total and ask Marvin for promotion to {}.",
                rank.threshold, rank.title
            ))
        );
    }
    Ok(())
}
