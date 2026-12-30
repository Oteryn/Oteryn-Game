//! What the filters of one category do to a search and to the pages behind the shown rows.
use super::*;

/// A blade of the category "Swords"; `held` is its body position.
fn blade(id: u32, held: &str) -> wire::InspectedItem {
    item(
        id,
        &format!("Blade {id}"),
        &[("Category", "Swords"), ("Body Position", held)],
    )
}

/// The search disables the filters of the category, so it may not keep using them.
#[test]
fn a_search_ends_the_filters_of_the_category() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        client.click("1H", |app| filter(app, Toggle::OneHand))?;
        assert_eq!(
            request(&mut client, "equipment details")?,
            Request::Catalogue(SWORD)
        );
        reply(&client, vec![blade(SWORD, "weapon hand")])?;
        class(&mut client, "Class 1")?;
        search_for(&mut client, "plate")?;
        assert_eq!(request(&mut client, "search")?, browse(0, 0, "plate")?);
        page(&client, all_items().drain(..1).collect())?;
        client.wait("the armor", |app| row(app, "Plate armor").is_some())?;
        let one = filter(&mut client.app, Toggle::OneHand).ok_or("1H")?;
        assert!(client.app.world().get::<Checked>(one).is_none());
        Ok(())
    })
}

/// Four one-handed blades fill the first page; the second page has none, the third one is due.
#[test]
fn a_page_without_a_matching_item_does_not_end_the_list() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        client.click("Swords", |app| row(app, "Swords"))?;
        assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
        let blades = |last: u32| -> Vec<_> {
            let mut blades: Vec<_> = (last - 9..=last)
                .map(|id| item(id, &format!("Blade {id}"), &[("Category", "Swords")]))
                .collect();
            if let Some(first) = blades.first_mut() {
                first
                    .attributes
                    .push(("Catalogue next".into(), last.to_string()));
            }
            blades
        };
        page(&client, blades(10))?;
        client.wait("the first page", |app| {
            app.world().resource::<State>().rows.len() == 10
        })?;
        client.click("1H", |app| filter(app, Toggle::OneHand))?;
        for last in [10, 20] {
            let next = loop {
                match request(&mut client, "details or the next page")? {
                    Request::Catalogue(id) => {
                        let held = if id <= 4 { "weapon hand" } else { "both hands" };
                        reply(&client, vec![blade(id, held)])?;
                    }
                    other => break other,
                }
            };
            assert_eq!(next, browse(last, 2, "")?);
            page(&client, blades(last + 10))?;
        }
        client.wait("the matching blades", |app| {
            app.world().resource::<State>().rows.len() == 4
        })
    })
}

/// The reply can be there before the window has drawn its first frame.
#[test]
fn an_item_whose_details_came_before_the_window_is_shown() -> TestResult {
    scenario(|| {
        let mut client = game(SIZES[0])?;
        assert!(client.link()?.item_catalogue_show(SWORD));
        // No frame runs between the two.
        assert_eq!(request(&mut client, "details")?, Request::Catalogue(SWORD));
        reply(&client, vec![sword_details()])?;
        assert_eq!(request(&mut client, "categories")?, browse(0, 0, "")?);
        page(&client, all_items())?;
        client.wait("the details", |app| visible(app).contains("Attack: 35"))?;
        // The tab opened again for itself shows no item.
        client.link()?.item_catalogue_set_open(false);
        client.wait("the closed tab", |app| {
            app.world().resource::<State>().view.is_none()
        })?;
        client.link()?.item_catalogue_open();
        client.wait("the tab without an item", |app| {
            let state = app.world().resource::<State>();
            state.view.is_some() && state.chosen.is_none()
        })
    })
}

/// "Inspect" in the shop or an item menu, while the tab stands open for another item.
#[test]
fn an_open_tab_takes_the_item_that_is_inspected_next() -> TestResult {
    scenario(|| {
        let mut client = swords(SIZES[0])?;
        choose_sword(&mut client, Some(100))?;
        assert!(client.link()?.item_catalogue_show(ARMOR));
        assert_eq!(request(&mut client, "details")?, Request::Catalogue(ARMOR));
        reply(
            &client,
            vec![item(
                ARMOR,
                "Plate armor",
                &[("Category", "Armors"), ("Armor", "10")],
            )],
        )?;
        client.wait("the armor", |app| {
            let text = visible(app);
            text.contains("Armor: 10") && !text.contains("Attack: 35")
        })
    })
}
