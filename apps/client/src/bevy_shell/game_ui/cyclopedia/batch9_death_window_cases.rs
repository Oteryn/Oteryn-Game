//! The losses of a death in the HUD, after the reference death window.
use super::{
    death_hud_cases::{SELECTED, install_views, press_ok, visible_hud},
    *,
};
use wire::death_protection::{DeathItemLoss, DeathOutcome, DeathSkillLoss};

#[test]
fn the_death_report_lists_the_blessing_and_every_loss_after_ok() -> TestResult {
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
    let replies = vec![
        (664, vec![], vec![0]),
        general(legacy_stats()),
        (6331, vec![1], report),
    ];
    play_reports_with_peer(
        SELECTED,
        install_views,
        async move |stream| peer(stream, SELECTED, replies).await,
        async |app, outbox| {
            rendered(app, "Level: 42").await?;
            respawn(outbox, Some(id(7)));
            death_text(app, "Levels lost 0 · Progress lost 0.50%").await?;
            press_ok(app)?;
            visible_hud(
                app,
                &[
                    "Experience lost: 1234",
                    "Twist Of Fate",
                    "4 × oteryn:item.tibia.i3031",
                    "1 × oteryn:item.tibia.i2854 (equipped backpack)",
                    "Magic · Levels lost 1 · Progress lost 1.25%",
                    "Levels lost 0 · Progress lost 0.50%",
                ],
            )
            .await
        },
    )
}
