//! The catalogue comes in pages; the perks of a weapon on a later page survive a refresh.
use super::*;

/// The sword on the first page and the axe, with experience, on the second one.
fn pages() -> [ProficiencyCataloguePage; 2] {
    let mut first = catalogue(150);
    let mut second = first.clone();
    first.entries.truncate(1);
    second.offset = 1;
    second.entries.remove(0);
    second.entries[0].experience = 150;
    [first, second]
}

fn ok_during_a_refresh(after_the_first_page: bool) -> Result {
    let (mut app, mut commands, outbox) = app()?;
    let [first, second] = pages();
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    command(&outbox, &mut commands)?;
    let mut whole = catalogue(150);
    whole.entries[1].experience = 150;
    publish(&outbox, &whole)?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Weapon(1)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 0)))?;
    app.update();

    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert_eq!(command(&outbox, &mut commands)?.payload, 0u32.to_be_bytes());
    app.update();
    if !after_the_first_page {
        click(&mut app, |kind| matches!(kind, Kind::Ok))?;
        app.update();
    }
    publish(&outbox, &first)?;
    app.update();
    let next = command(&outbox, &mut commands)?;
    assert_eq!(
        (next.kind, next.payload),
        (660, 1u32.to_be_bytes().to_vec())
    );
    if after_the_first_page {
        click(&mut app, |kind| matches!(kind, Kind::Ok))?;
        app.update();
    }
    assert!(commands.try_recv().is_err(), "the axe is not read yet");
    publish(&outbox, &second)?;
    app.update();
    let sent = SelectPerkRequest::decode(&command(&outbox, &mut commands)?.payload);
    assert_eq!(sent.ok_or("the perk")?.definition.get(), 259);
    Ok(())
}

#[test]
fn ok_during_a_refresh_sends_the_perks_of_a_weapon_on_a_later_page() -> Result {
    ok_during_a_refresh(false)
}

#[test]
fn ok_between_two_pages_sends_the_perks_of_a_weapon_on_the_later_one() -> Result {
    ok_during_a_refresh(true)
}
