//! Refused search and price input must say why, or not get into the field.
use super::*;

#[test]
fn over_long_search_explains_itself() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            search_for(&mut client, &"é".repeat(33))?;
            client.wait("the reason", |app| {
                visible(app).contains("Search text is too long")
            })?;
            client.click("X", |app| named(app, "cyclopedia.items.clear"))?;
            client.wait("no reason", |app| {
                !visible(app).contains("Search text is too long")
            })?;
        }
        Ok(())
    })
}

/// OTClient's own value takes digits only, nine at most.
#[test]
fn price_that_is_not_a_number_explains_itself() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = swords(size)?;
            choose_sword(&mut client, Some(19))?;
            client.click("own value", |app| named(app, OWN))?;
            let keys = [
                (KeyCode::KeyK, "k"),
                (KeyCode::Digit1, "1"),
                (KeyCode::Period, "."),
                (KeyCode::Digit0, "0"),
                (KeyCode::KeyK, "k"),
            ];
            client.type_text(&keys)?;
            client.wait("the digits alone", |app| {
                named(app, OWN)
                    .and_then(|field| app.world().get::<EditableText>(field))
                    .is_some_and(|field| field.value() == "10")
                    && reads(app, RESULT) == "10"
            })?;
            let panel = client.link()?.analyser_panel();
            assert_eq!(panel.loot_prices.get(&SWORD), Some(&10));
        }
        Ok(())
    })
}
