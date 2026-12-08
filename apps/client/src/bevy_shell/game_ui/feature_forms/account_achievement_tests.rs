use super::*;
use oteryn_client_runtime::account_achievements::{
    AccountAchievementRow, AccountAchievementsResult, Response,
};
use oteryn_client_ui::localization::{Language, with_language};

#[test]
fn account_achievements_form_renders_in_german() -> TestResult {
    with_language(Language::De, || {
        let (mut app, mut commands, outbox) = capable()?;
        open_key(
            &mut app,
            crate::play::PlayLink::achievements_input,
            4,
            ctrl_shift(),
        )?;
        let page = Response::Page(AccountAchievementsResult {
            total_points: 7,
            fact_count: 1,
            page: 0,
            has_more: false,
            rows: vec![AccountAchievementRow {
                key: "oteryn:achievement/explorer".into(),
                name: "Entdecker".into(),
                description: "Entdecke einen neuen Ort".into(),
                grade: 2,
                points: 7,
                earned_at: 10,
                secret: true,
            }],
        });
        let mut missing = Vec::new();
        for (load, expected) in [
            (
                false,
                "7 Punkte · 1 erreicht · 1 hier; für Filter alle laden · Seite 1",
            ),
            (true, "7 Punkte · 1 erreicht · 1 passend · Seite 1"),
        ] {
            if load {
                click(&mut app, Some(0))?;
            }
            assert_eq!(commands.try_recv()?, PlayCommand::AccountAchievements(0));
            outbox.bevy_achievements_result(&page);
            app.update();
            if !app
                .world_mut()
                .query_filtered::<&Text, With<Summary>>()
                .iter(app.world())
                .any(|text| text.0.lines().any(|line| line == expected))
            {
                missing.push(expected);
            }
        }
        missing.extend(
            [
                "Suche",
                "Filter: 0 alle, 1 regulär, 2 geheim",
                "Sortierung: 0 Name, 1 Punkte, 2 Stufe, 3 Erhalt",
                "Alle laden",
                "Zurück",
                "Weiter",
                "Erfolgsfilter anwenden",
                "Schließen",
            ]
            .into_iter()
            .filter(|expected| !has_text(&mut app, expected)),
        );
        let row = "Entdecker — Stufe 2 — 7 Punkte — Geheimer Erfolg";
        if !summary(&mut app).contains(row) {
            missing.push(row);
        }
        assert!(missing.is_empty(), "Missing German text: {missing:?}");
        Ok(())
    })
}
