//! The losses of a death in the death window, before the player continues.
use super::*;
use wire::death_protection::{DeathItemLoss, DeathOutcome, DeathSkillLoss};

/// The text of the window that holds the Continue button.
fn window_text(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    let mut entity = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find_map(|(entity, text)| (text.0 == "Continue").then_some(entity))?;
    let world = app.world();
    loop {
        entity = world.get::<ChildOf>(entity)?.parent();
        let mut text = String::new();
        let mut open = vec![entity];
        while let Some(next) = open.pop() {
            if let Some(Text(value)) = world.get::<Text>(next) {
                text.push_str(value);
                text.push('\n');
            }
            open.extend(world.get::<Children>(next).into_iter().flatten().copied());
        }
        if text.contains("Experience lost") {
            return Some(text);
        }
    }
}

#[test]
fn the_death_window_lists_the_blessing_and_every_loss_before_continue() -> TestResult {
    let report = DeathReportReply(Some(DeathReport {
        protection: protection(),
        death_type: DeathType::Pve,
        experience_lost: 1234,
    }))
    .encode_with_outcome(&DeathOutcome {
        skills: vec![
            DeathSkillLoss {
                family: 0,
                levels_lost: 1,
                progress_bps_lost: Some(125),
            },
            DeathSkillLoss {
                family: 2,
                levels_lost: 0,
                progress_bps_lost: Some(50),
            },
        ],
        items: vec![
            DeathItemLoss {
                instance: [3; 16],
                item_type: "oteryn:item.tibia.i3031".into(),
                count: 4,
                backpack: false,
            },
            DeathItemLoss {
                instance: [4; 16],
                item_type: "oteryn:item.tibia.i2854".into(),
                count: 1,
                backpack: true,
            },
        ],
    })
    .ok_or("encode death report")?;
    play_reports(
        &[
            199,
            382,
            503,
            584,
            692,
            wire::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
        ],
        vec![
            (664, vec![], vec![0]),
            general(legacy_stats()),
            (6331, vec![1], report),
        ],
        async |app, outbox| {
            rendered(app, "Level: 42").await?;
            respawn(outbox, Some(id(7)));
            death_text(app, "Levels lost 0 · Progress lost 0.50%").await?;
            let window = window_text(app).ok_or("death window")?;
            for line in [
                "Experience lost: 1234",
                "Twist Of Fate",
                "4 × oteryn:item.tibia.i3031",
                "1 × oteryn:item.tibia.i2854 (equipped backpack)",
                "Magic · Levels lost 1 · Progress lost 1.25%",
                "Levels lost 0 · Progress lost 0.50%",
            ] {
                assert!(window.contains(line), "no {line:?} in {window:?}");
            }
            Ok(())
        },
    )
}
