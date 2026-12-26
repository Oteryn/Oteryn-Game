use super::*;
#[test]
fn children_completion_commits_both_source_tracks_only_for_solved_branch() -> Result<(), String> {
    let loaded =
        crate::quest::loader::load_embedded_quest_state("qn1").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    for callback in callbacks() {
        let (_, solved) = binding(&callback.key).ok_or("binding")?;
        let transition = catalogue.transition(&callback.key).ok_or("transition")?;
        let stored = std::collections::BTreeMap::from([
            (callback.storage[0].track.clone(), 14),
            (
                "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/mission04".into(),
                4,
            ),
        ]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(changes[0].after, if solved { 17 } else { 14 });
        if solved {
            assert_eq!(changes[1].after, 5);
        }
    }
    Ok(())
}
