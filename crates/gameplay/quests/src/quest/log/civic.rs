use super::*;

pub(super) fn append(entries: &mut Vec<QuestLogQuest>) -> Result<(), String> {
    let election = oteryn_gameplay_world_change::owner::civic::rathleton()
        .ok_or("missing Rathleton election")?;
    let mut text = BTreeMap::new();
    for (index, rank) in election.ranks.iter().enumerate() {
        let current = index
            .checked_sub(1)
            .map_or("Unranked", |rank| election.ranks[rank].title.as_str());
        text.insert(
            index as i64,
            JournalText::Template(vec![
                JournalPiece::Text(format!("{current}. Votes cast: ")),
                JournalPiece::Track(election.spent_track.clone()),
                JournalPiece::Text(format!(
                    ". Cast {} votes in total and ask Marvin for promotion to {}.",
                    rank.threshold, rank.title
                )),
            ]),
        );
    }
    let final_rank = election.ranks.last().ok_or("missing civic ranks")?;
    let end = i64::try_from(election.ranks.len()).map_err(|error| error.to_string())?;
    text.insert(
        end,
        JournalText::Text(format!("You have earned the rank of {}.", final_rank.title)),
    );
    entries.retain(|entry| entry.key != election.quest);
    entries.push(QuestLogQuest {
        key: election.quest.clone(),
        title: "Rathleton Quest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((election.journal_track.clone(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Rathleton Citizenship".into(),
            track: election.rank_track.clone(),
            start_value: 0,
            end_value: end,
            journal: QuestJournal::PerStage(text),
        }],
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader::load_embedded_quest_state, reward_callbacks, world_callbacks};
    use oteryn_gameplay_world_change::owner::civic::rathleton;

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
        super::super::loader::load_embedded_quest_log(&lowered)?;
        let mut journals = Vec::new();
        append(&mut journals)?;
        assert_eq!(
            journals[0].start.as_ref().map(|(track, _)| track),
            Some(&election.journal_track)
        );
        assert_eq!(journals[0].missions[0].end_value, 4);
        Ok(())
    }
}
