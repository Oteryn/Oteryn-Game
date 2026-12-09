//! Replay the GeneralStats and SkillProgress replies recorded by the S16b dispatch case.
use oteryn_client_runtime::cyclopedia_character::CharacterTab;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::{cyclopedia_character as stats, skill_progress as skills};

const BEFORE_STATS: &[u8] = &[
    1, 0, 25, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 10, 0, 10, 0, 11, 0, 10, 0, 10, 0, 10, 0, 10, 0,
    216, 9, 208, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
];
const BEFORE_SKILLS: &[u8] = &[
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 6, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 11, 0,
    80, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 0, 64, 31, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
];
const CONVERTED_STATS: &[u8] = &[
    1, 0, 25, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 10, 0, 10, 0, 12, 0, 10, 0, 10, 0, 10, 0, 10, 0,
    216, 9, 208, 2, 1, 195, 0, 0, 0, 105, 0, 0, 0, 8,
];
const CONVERTED_SKILLS: &[u8] = &[
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 6, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0,
    20, 0, 0, 0, 0, 0, 0, 0, 72, 0, 0, 0, 0, 0, 0, 0, 218, 10, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
];
const RESUMED_STATS: &[u8] = &[
    1, 0, 25, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 10, 0, 10, 0, 12, 0, 10, 0, 10, 0, 10, 0, 10, 0,
    216, 9, 208, 2, 1, 195, 0, 0, 0, 105, 0, 0, 0, 8,
];
const RESUMED_SKILLS: &[u8] = &[
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 6, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0,
    20, 0, 0, 0, 0, 0, 0, 0, 72, 0, 0, 0, 0, 0, 0, 0, 218, 10, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
];

fn stats_panel() -> stats::CyclopediaCharacterPanel {
    stats::CyclopediaCharacterPanel {
        selected: true,
        tab: CharacterTab::GeneralStats,
        extensions: stats::TabExtensions {
            vocation: true,
            death_details: false,
        },
        ..Default::default()
    }
}

fn skill_panel() -> skills::SkillProgressPanel {
    skills::SkillProgressPanel {
        selected: true,
        ..Default::default()
    }
}

fn reply(command_id: u64, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id,
        server_sequence: command_id,
        status: CommandStatus::Accepted,
        payload: payload.to_vec(),
    }
}

fn apply_stats(
    panel: &mut stats::CyclopediaCharacterPanel,
    frame: &GatedCommandResult,
) -> Result<(), &'static str> {
    let request = stats::request(panel, stats::Intent::Tab).ok_or("GeneralStats request")?;
    assert_eq!(request.payload[0], 1);
    assert!(stats::apply_result(panel, frame));
    Ok(())
}

fn apply_skills(
    panel: &mut skills::SkillProgressPanel,
    payload: &[u8],
) -> Result<(), &'static str> {
    skills::request(panel).ok_or("SkillProgress request")?;
    assert!(panel.finish(true, payload));
    assert_eq!(panel.gauges().len(), 8);
    Ok(())
}

#[test]
fn converted_stats_and_skill_rows_replace_old_rows_and_survive_reconnect()
-> Result<(), &'static str> {
    let mut statistics = stats_panel();
    let mut progress = skill_panel();
    let before = reply(1, BEFORE_STATS);
    apply_stats(&mut statistics, &before)?;
    apply_skills(&mut progress, BEFORE_SKILLS)?;
    assert_eq!(statistics.vocation_id, Some(1));
    assert!(stats::panel_text(&statistics).contains("Sword: 11"));
    assert!(skills::panel_text(&progress).contains("80.00% (80/100)"));

    apply_stats(&mut statistics, &reply(2, CONVERTED_STATS))?;
    apply_skills(&mut progress, CONVERTED_SKILLS)?;
    assert_eq!(statistics.vocation_id, Some(8));
    assert!(!stats::apply_result(&mut statistics, &before));
    assert_paladin(&statistics, &progress);

    // A fresh client scope starts empty and applies the reconnect's own replies.
    let mut statistics = stats_panel();
    let mut progress = skill_panel();
    assert!(!stats::apply_result(&mut statistics, &before));
    assert_eq!(statistics.vocation_id, None);
    assert!(progress.gauges().is_empty());
    apply_stats(&mut statistics, &reply(1, RESUMED_STATS))?;
    apply_skills(&mut progress, RESUMED_SKILLS)?;
    assert_paladin(&statistics, &progress);
    Ok(())
}

fn assert_paladin(
    statistics: &stats::CyclopediaCharacterPanel,
    progress: &skills::SkillProgressPanel,
) {
    assert_eq!(statistics.vocation_id, Some(8));
    let text = stats::panel_text(statistics);
    for line in [
        "Sword: 12",
        "Health: 195 (last saved)",
        "Mana: 105 (last saved)",
        "Vocation: Paladin",
    ] {
        assert!(text.contains(line), "missing {line}");
    }
    assert!(!text.contains("Sword: 11"));
    let trained = skills::panel_text(progress);
    assert!(trained.contains("Sword: 12 [##--------] 27.78% (20/72)"));
    assert!(!trained.contains("80.00% (80/100)"));
}
