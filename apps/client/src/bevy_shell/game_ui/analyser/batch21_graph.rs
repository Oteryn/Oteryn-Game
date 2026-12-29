//! Ten minutes of experience frames in the graph of the XP Analyser.
use super::*;
use std::time::Instant;

/// The experience of each minute, and its bar in the report: eight steps up to the largest one.
const MINUTES: [(u64, char); 10] = [
    (150, '▂'),
    (300, '▃'),
    (450, '▄'),
    (600, '▅'),
    (1000, '█'),
    (750, '▆'),
    (900, '▇'),
    (100, '▁'),
    (200, '▂'),
    (50, '▁'),
];

/// The heights of the bars in the docked graph, from the oldest minute to the newest one, in
/// percent of the graph.
fn bars(app: &mut App) -> Result<Vec<Val>, Box<dyn std::error::Error>> {
    let world = app.world_mut();
    let graph = world
        .query::<(Entity, &Name, &ChildOf)>()
        .iter(world)
        .filter(|(_, name, _)| name.as_str() == "ChartTimeAxis")
        .find_map(|(axis, _, graph)| {
            let mut above = Some(axis);
            while let Some(entity) = above {
                if world
                    .get::<Overlay>(entity)
                    .is_some_and(|overlay| overlay.0 == Tool::Xp)
                {
                    return Some(graph.parent());
                }
                above = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            None
        })
        .ok_or("no graph in the XP Analyser")?;
    let node = world.get::<Node>(graph).ok_or("graph node")?;
    assert_eq!(node.display, Display::Flex, "the graph is hidden");
    let children = world.get::<Children>(graph).ok_or("graph parts")?;
    Ok(children
        .iter()
        .filter_map(|child| world.get::<Node>(child))
        .filter(|node| node.position_type == PositionType::Relative)
        .map(|node| node.height)
        .collect())
}

#[test]
fn ten_minutes_of_experience_frames_are_ten_bars_under_their_largest_value() -> TestResult {
    scenario(&[], async |app, peer| {
        select(app, Tool::Xp)?;
        let mut total = 0;
        for (minute, (gained, _)) in (0_u64..).zip(MINUTES) {
            // The middle of the minute.
            let start = Instant::now()
                .checked_sub(Duration::from_secs(minute * 60 + 30))
                .ok_or("the clock of the machine is too young")?;
            link(app)?.set_analyser_start_for_test(start);
            let payload = wire::analyser::encode_analyser_facts(&[AnalyserFact::Experience {
                raw: gained / 2,
                gained,
            }])
            .map_err(|error| format!("{error:?}"))?;
            write_frame(
                peer,
                &wire::encode_state_delta(1, minute + 1, 15, minute + 1, minute + 2, 1, &payload)?,
            )
            .await?;
            total += gained;
            when_report(app, &format!("{} raw / {total} gained", total / 2)).await?;
        }
        app.update();

        let steps: String = MINUTES.iter().map(|(_, step)| step).collect();
        let text = report(app)?;
        for (title, peak) in [("Gained XP", 1000), ("Raw XP", 500)] {
            let chart =
                format!("\r\n{title}\r\n{steps}\r\nPer minute · oldest → newest · peak {peak} ·");
            assert!(text.contains(&chart), "no {chart:?} in {text:?}");
        }

        let bars = bars(app)?;
        let (before, shown) = bars.split_at(bars.len() - MINUTES.len());
        assert!(before.iter().all(|height| *height == percent(0.)));
        let expected = MINUTES.map(|(gained, _)| percent(gained as f32 / 10.));
        assert_eq!(shown, expected);
        Ok(())
    })
}
