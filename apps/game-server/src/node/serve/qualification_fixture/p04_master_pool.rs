//! Read-only proof of the Master selection pool in the node's live content generation.
use super::NativeGameplayState;
use crate::durability::task_board::TaskBoardCatalogue;
use oteryn_gameplay_quests::quest::task_board::full as rules;
use std::collections::BTreeSet;

type ProofResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) fn verify(native: &NativeGameplayState) -> ProofResult<()> {
    let catalogue = TaskBoardCatalogue::try_from(native)?;
    let observed = selectable_races(&catalogue.creatures)?;
    let expected =
        include_str!("../../../qualification/client_phases/p04_master_creature_oracle.txt")
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(str::to_owned)
            .collect();
    compare_races(&expected, &observed)?;
    eprintln!("P04_MASTER_RUNTIME_POOL candidates={}", observed.len());
    Ok(())
}

fn selectable_races(creatures: &[rules::TaskBoardCreature]) -> ProofResult<BTreeSet<String>> {
    let context = rules::TaskBoardContext {
        level: 400,
        has_vocation: true,
        now_unix_seconds: 1_800_000_000,
        period: 42,
        reset_day: Some(42),
        creatures,
        available_gold: 0,
        reroll_tokens: 0,
    };
    let mut observed = BTreeSet::new();
    let mut index = 0;
    loop {
        let mut data = rules::TaskBoardData::default();
        let mut first_draw_width = None;
        rules::apply_action(
            &mut data,
            &mut rules::TaskBoardBalances::default(),
            &rules::TaskBoardAction::StartWeekly { difficulty: 3 },
            &context,
            &mut |width| {
                if first_draw_width.is_some() {
                    return 0;
                }
                first_draw_width = Some(width);
                index
            },
        )
        .map_err(|error| format!("Master draw {index}: {error:?}"))?;
        let width = first_draw_width.ok_or("Master selection did not draw a candidate")?;
        let first = data
            .weekly
            .and_then(|board| board.kills.into_iter().next())
            .ok_or("Master selection did not produce a first kill task")?;
        if !observed.insert(first.race.clone()) {
            return Err(format!("P04 duplicate runtime Master candidate: {}", first.race).into());
        }
        index += 1;
        if index >= width {
            return Ok(observed);
        }
    }
}

fn compare_races(expected: &BTreeSet<String>, observed: &BTreeSet<String>) -> ProofResult<()> {
    if expected != observed {
        return Err(format!(
            "P04 runtime Master candidates missing={:?} extra={:?}",
            expected.difference(observed).collect::<Vec<_>>(),
            observed.difference(expected).collect::<Vec<_>>()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_missing_runtime_candidate() -> ProofResult<()> {
        let mut creatures: Vec<_> = [
            "adult_goanna",
            "afflicted_strider",
            "angry_sugar_fairy",
            "animated_feather",
            "arachnophobica",
            "sabretooth",
        ]
        .into_iter()
        .map(|key| rules::TaskBoardCreature {
            race: format!("oteryn:creature.{key}"),
            bestiary_stars: 4,
            experience: 1000,
            preyable: true,
            prey_exclusive: false,
        })
        .collect();
        let expected = creatures
            .iter()
            .map(|creature| creature.race.clone())
            .collect();
        compare_races(&expected, &selectable_races(&creatures)?)?;
        creatures.pop();
        let observed = selectable_races(&creatures)?;
        let result = compare_races(&expected, &observed);
        assert!(result.is_err_and(|error| {
            error
                .to_string()
                .contains("missing=[\"oteryn:creature.sabretooth\"]")
        }));
        Ok(())
    }
}
