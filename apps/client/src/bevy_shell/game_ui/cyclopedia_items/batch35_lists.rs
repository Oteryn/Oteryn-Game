//! A refused search and a list with more items than the window keeps.
use super::*;

/// A page of ten swords up to this one; more of them follow.
fn blades(last: u32) -> Vec<wire::InspectedItem> {
    let mut blades: Vec<_> = (last - 9..=last)
        .map(|id| item(id, &format!("Blade {id:04}"), &[("Category", "Swords")]))
        .collect();
    if let Some(first) = blades.first_mut() {
        let next = ("Catalogue next".into(), last.to_string());
        first.attributes.push(next);
    }
    blades
}

#[test]
fn a_refused_search_goes_back_to_the_name_whose_items_are_listed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            search_for(&mut client, "bl")?;
            assert_eq!(request(&mut client, "search")?, browse(0, 0, "bl")?);
            page(&client, blades(10))?;
            assert_eq!(request(&mut client, "details")?, Request::Catalogue(1));
            reply(&client, vec![item(1, "Blade 0001", &[("Attack", "35")])])?;
            request(&mut client, "drops")?;
            reply(&client, vec![item(1, "Blade 0001", &[])])?;
            client.wait("the blade", |app| visible(app).contains("Attack: 35"))?;

            search_for(&mut client, "plate")?;
            assert_eq!(request(&mut client, "search")?, browse(0, 0, "plate")?);
            respond(&client, CommandStatus::Rejected, Vec::new())?;
            client.wait("the refusal and the list before it", |app| {
                let field = named(app, SEARCH)
                    .and_then(|field| app.world().get::<EditableText>(field))
                    .map(|field| field.value().to_string());
                !reads(app, NOTICE).is_empty()
                    && row(app, "Blade 0001").is_some()
                    && field.as_deref() == Some("bl")
            })?;
            for _ in 0..60 {
                if row(&mut client.app, "Blade 0010").is_some() {
                    break;
                }
                let list = |app: &mut App| named(app, "cyclopedia.items.list");
                client.wheel_over("the item list", list, -1.)?;
            }
            assert_eq!(request(&mut client, "next page")?, browse(10, 0, "bl")?);
        }
        Ok(())
    })
}

/// The search "bl" with its first ten items, read to the end of the first one's details.
fn blades_listed(client: &mut Client) -> TestResult {
    search_for(client, "bl")?;
    assert_eq!(request(client, "search")?, browse(0, 0, "bl")?);
    page(client, blades(10))?;
    assert_eq!(request(client, "details")?, Request::Catalogue(1));
    reply(client, vec![item(1, "Blade 0001", &[("Attack", "35")])])?;
    request(client, "drops")?;
    reply(client, vec![item(1, "Blade 0001", &[])])?;
    client.wait("the blade", |app| visible(app).contains("Attack: 35"))
}

/// The search "bl" is listed again, and its end still asks for the next page.
fn list_goes_on(client: &mut Client) -> TestResult {
    client.wait("the list of before", |app| {
        let field = named(app, SEARCH)
            .and_then(|field| app.world().get::<EditableText>(field))
            .map(|field| field.value().to_string());
        row(app, "Blade 0001").is_some() && field.as_deref() == Some("bl")
    })?;
    to_the_end(client)?;
    assert_eq!(request(client, "next page")?, browse(10, 0, "bl")?);
    Ok(())
}

fn to_the_end(client: &mut Client) -> TestResult {
    for _ in 0..60 {
        if row(&mut client.app, "Blade 0010").is_some() {
            break;
        }
        let list = |app: &mut App| named(app, "cyclopedia.items.list");
        client.wheel_over("the item list", list, -1.)?;
    }
    Ok(())
}

#[test]
fn a_list_goes_on_after_a_second_search_before_the_first_refusal() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            blades_listed(&mut client)?;
            search_for(&mut client, "plate")?;
            assert_eq!(request(&mut client, "search")?, browse(0, 0, "plate")?);
            search_for(&mut client, "axe")?;
            respond(&client, CommandStatus::Rejected, Vec::new())?;
            assert_eq!(request(&mut client, "search")?, browse(0, 0, "axe")?);
            respond(&client, CommandStatus::Rejected, Vec::new())?;
            list_goes_on(&mut client)?;
        }
        Ok(())
    })
}

#[test]
fn a_list_goes_on_after_the_player_returns_to_it_before_a_refusal() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            blades_listed(&mut client)?;
            search_for(&mut client, "plate")?;
            assert_eq!(request(&mut client, "search")?, browse(0, 0, "plate")?);
            search_for(&mut client, "bl")?;
            respond(&client, CommandStatus::Rejected, Vec::new())?;
            list_goes_on(&mut client)?;
        }
        Ok(())
    })
}

/// The window closes while a second search is on its way and is open again when its refusal
/// comes.
#[test]
fn a_list_goes_on_after_the_window_closed_before_a_refusal() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        blades_listed(&mut client)?;
        search_for(&mut client, "plate")?;
        assert_eq!(request(&mut client, "search")?, browse(0, 0, "plate")?);
        client.link()?.item_catalogue_set_open(false);
        client.wait("the closed window", |app| named(app, SEARCH).is_none())?;
        client.link()?.item_catalogue_open();
        client.wait("the window", |app| named(app, SEARCH).is_some())?;
        respond(&client, CommandStatus::Rejected, Vec::new())?;
        search_for(&mut client, "bl")?;
        client.wait("the list", |app| row(app, "Blade 0001").is_some())?;
        to_the_end(&mut client)?;
        // The first blade is chosen again, so its details may come before the next page.
        for _ in 0..3 {
            let asked = request(&mut client, "next page")?;
            if asked == browse(10, 0, "bl")? {
                return Ok(());
            }
            assert!(
                matches!(
                    asked,
                    Request::Catalogue(1)
                        | Request::CatalogueQuery(catalogue::Query::Drops {
                            reference: 1,
                            after: 0
                        })
                ),
                "{asked:?}"
            );
            reply(&client, vec![item(1, "Blade 0001", &[("Attack", "35")])])?;
        }
        Err("no next page".into())
    })
}

#[test]
fn a_list_with_too_many_items_says_that_there_are_more() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        client.click("Swords", |app| row(app, "Swords"))?;
        assert_eq!(request(&mut client, "swords")?, browse(0, 2, "")?);
        page(&client, blades(10))?;
        let full = "The list is full. Search for a name to find the other items.";
        client.wait("the page", |app| row(app, "Blade 0001").is_some())?;
        assert_ne!(reads(&mut client.app, NOTICE), full);
        // The player scrolls through every page.
        for last in (20..=2050).step_by(10) {
            client.link()?.item_catalogue_request(1);
            page(&client, blades(last))?;
        }
        client.wait("the end of the list", |app| {
            app.world().resource::<State>().rows.len() == 2050 && reads(app, NOTICE) == full
        })
    })
}
