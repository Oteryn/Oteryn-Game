//! Choices that outlive a dialog of the server, and a weapon asked for before the list is there.
use super::*;

#[test]
fn a_server_dialog_keeps_the_perks_that_are_not_applied() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    app.update();
    let dialog = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_server_modal_fixture();
    app.update();
    app.update();
    drop(dialog);
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    let sent = command(&outbox, &mut commands)?;
    assert_eq!((sent.capability, sent.kind), (195, 378));
    let selection = SelectPerkRequest::decode(&sent.payload).ok_or("perk request")?;
    assert_eq!((selection.level, selection.perk), (0, Some(1)));
    Ok(())
}

#[test]
fn a_weapon_asked_for_before_the_list_is_loaded_is_shown_with_it() -> Result {
    let (link, mut commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_proficiency_initialize();
    link.open_weapon_proficiency(259);
    assert!(link.weapon_proficiency_is_open());
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    let mut app = shell(link)?;
    app.update();
    publish(&outbox, &catalogue(150))?;
    app.update();
    app.update();
    // Without the wish the window opens with the sword, which has more experience.
    for line in ["Axe", "0 / 100"] {
        assert!(says(&mut app, line), "{line}");
    }
    Ok(())
}
