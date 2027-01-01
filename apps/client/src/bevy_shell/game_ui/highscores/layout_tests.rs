//! The sizes of Tibia's own highscores window.
use super::batch23_filters::{answer, settled};
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::{
        live_client_tests::batch23_answers::{join, toolbar},
        market::tests::window_sizes::{SCREENS, measures, place, texts_fit},
    },
};
use oteryn_client_ui::localization::{Language, with_language};
use oteryn_session::highscores::{COMMAND_TYPE_HIGHSCORES_QUERY_V1, decode_highscores_query};

#[test]
fn the_highscores_have_the_size_and_the_rows_of_the_original() -> TestResult {
    scenario(|| {
        for screen in SCREENS {
            for language in [Language::En, Language::Pl] {
                with_language(language, || -> TestResult {
                    let mut live =
                        join(screen, &[6, 9], &[], "highscores")?.answered(move |kind, payload| {
                            (kind == COMMAND_TYPE_HIGHSCORES_QUERY_V1)
                                .then(|| decode_highscores_query(payload).ok().and_then(answer))
                                .flatten()
                        });
                    live.client
                        .click("the Highscores button", |app| toolbar(app, "highscores"))?;
                    live.until("the first list", |app| settled(app, 1, 0, 1))?;
                    let app = &mut live.client.app;
                    measures(app, "highscores.window", [700., 566.])?;
                    measures(app, "highscores.filter", [668., 118.])?;
                    measures(app, "highscores.table", [668., 338.])?;
                    measures(app, "highscores.paging", [668., 20.])?;
                    measures(app, "highscores.footer", [668., 20.])?;
                    let window = place(app, "highscores.window")?;
                    let filter = place(app, "highscores.filter")?;
                    let table = place(app, "highscores.table")?;
                    let paging = place(app, "highscores.paging")?;
                    let footer = place(app, "highscores.footer")?;
                    for (what, found, wanted) in [
                        ("the left edge", filter.min.x - window.min.x, 16.),
                        ("the top edge", filter.min.y - window.min.y, 29.),
                        ("below the filters", table.min.y - filter.max.y, 5.),
                        ("below the table", paging.min.y - table.max.y, 5.),
                        ("above the footer", footer.min.y - paging.max.y, 15.),
                        ("the bottom edge", window.max.y - footer.max.y, 16.),
                    ] {
                        assert!((found - wanted).abs() <= 1., "{what}: {found}");
                    }
                    for part in [
                        "highscores.filter",
                        "highscores.paging",
                        "highscores.footer",
                    ] {
                        texts_fit(app, part)?;
                    }

                    Ok(())
                })?;
            }
        }
        Ok(())
    })
}
