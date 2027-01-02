#[test]
fn foolish_guards_confiscate_only_a_carried_pie_box() -> Result<(), String> {
    const TRACKS: &str = "oteryn:quest-progress/quest/u8_1/what_afoolish_quest";
    let callbacks = super::super::load()?;
    assert_eq!(
        callbacks
            .iter()
            .filter(|callback| callback.key.contains("foolish-confiscate-pies"))
            .count(),
        3
    );
    for x in 33190..=33192 {
        let key = format!("oteryn:quest-callback/foolish-confiscate-pies-{x}");
        let guard = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or_else(|| format!("missing pie guard {key}"))?;
        assert!(guard.has_fenced_step_reward(), "{key}");
        let anchor = guard.selector.native.as_ref().ok_or("guard tile")?;
        assert_eq!(
            (anchor.position.x, anchor.position.y, anchor.position.floor),
            (x, 31787, -7)
        );
        let input = guard.item_on_target.as_ref().ok_or("carried pie box")?;
        assert_eq!(
            (input.item.as_str(), input.count, input.on_step),
            ("oteryn:item.tibia.i119", 1, true)
        );
        assert!(
            input.alternatives.is_empty() && input.ingredients.is_empty(),
            "{key}"
        );
        let reward = guard.effects.item_reward.as_ref().ok_or("empty box")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i3135", 1)
        );
        // The mission stage is only read; a running timer of any length is cleared.
        assert_eq!(
            guard
                .storage
                .iter()
                .map(|op| (
                    op.track.clone(),
                    op.minimum,
                    op.maximum,
                    op.set,
                    op.preserve
                ))
                .collect::<Vec<_>>(),
            [
                (format!("{TRACKS}/questline"), 5, 5, 5, true),
                (format!("{TRACKS}/pie_box_timer"), 1, i64::MAX, 0, false),
            ],
            "{key}"
        );
    }
    Ok(())
}
