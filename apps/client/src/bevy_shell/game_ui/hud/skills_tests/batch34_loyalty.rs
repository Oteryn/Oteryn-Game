//! The loyalty levels in the Skills widget, from the server's answer to what the player reads.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played},
};
use oteryn_session::loyalty_skills::{
    CAPABILITY_LOYALTY_SKILLS_V1, COMMAND_TYPE_LOYALTY_SKILLS_QUERY, LoyaltySkills, SkillLevel,
};

/// The trained level of each skill and the level with loyalty: magic, fist, club, sword, axe,
/// distance, shielding, fishing.
const LEVELS: [(u16, u16); 8] = [
    (20, 21),
    (30, 32),
    (40, 43),
    (50, 54),
    (60, 65),
    (70, 76),
    (80, 87),
    (90, 98),
];

/// The page `loyalty_skills_page` of `crates/gameplay/dispatch-progression` builds: 1080 points
/// are 5 percent for each 360 of them, and the title from 1000 points on.
fn page() -> TestResult<Vec<u8>> {
    let skills = LoyaltySkills {
        points: 1_080,
        bonus_percent: 15,
        title: Some("Squire of Tibia".into()),
        skills: LEVELS.map(|(base, with_loyalty)| SkillLevel { base, with_loyalty }),
    };
    skills.encode().ok_or_else(|| "loyalty page".into())
}

/// The client in the game, whose one loyalty query the server answers with this.
fn joined(size: [u32; 2], page: Option<Vec<u8>>) -> TestResult<Played> {
    let capabilities = [CAPABILITY_LOYALTY_SKILLS_V1];
    let mut played = Played::new(size, &capabilities, &[], move |kind, _| {
        Ok(match &page {
            Some(page) if kind == COMMAND_TYPE_LOYALTY_SKILLS_QUERY => Answer::accept(page.clone()),
            _ => Answer::reject(Vec::new()),
        })
    })?;
    assert_eq!(
        played.sent(COMMAND_TYPE_LOYALTY_SKILLS_QUERY)?,
        Vec::<u8>::new()
    );
    Ok(played)
}

/// Rests the pointer on the head of the widget.
fn hover(played: &mut Played) -> TestResult {
    let head = |app: &mut bevy::prelude::App| named(app, "Skills base");
    played.client.option_reach("the head of Skills", head)?;
    played.client.reach("the head of Skills", head)?;
    Ok(())
}

#[test]
fn the_skills_widget_shows_each_level_with_loyalty_and_the_title() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = joined(size, Some(page()?))?;
            // No reply gives the current level with bonuses, so that place stays a dash.
            let rows = LEVELS.map(|(base, loyalty)| format!("{base} / {loyalty} / —"));
            played.texts("the eight levels", |texts| {
                rows.iter().all(|row| texts.contains(row))
            })?;
            hover(&mut played)?;
            played.texts("the loyalty line", |texts| {
                texts.iter().any(|text| {
                    text.contains("Loyalty: 1080 points — 15% Squire of Tibia")
                        && !text.contains("could not be refreshed")
                })
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_loyalty_query_is_told_in_the_skills_tooltip() -> TestResult {
    scenario(|| {
        let mut played = joined(SIZES[0], None)?;
        hover(&mut played)?;
        played.texts("the refusal", |texts| {
            texts.iter().any(|text| {
                text.contains("Skills could not be refreshed. Try Refresh.")
                    && !text.contains("Loyalty:")
            })
        })?;
        assert_eq!(
            played.unread(COMMAND_TYPE_LOYALTY_SKILLS_QUERY),
            Vec::<Vec<u8>>::new()
        );
        Ok(())
    })
}
