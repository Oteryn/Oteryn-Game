//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::shortcuts::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::shortcuts::{
    Edit, Entry, build, edit, lists,
};

#[cfg(test)]
#[test]
fn shortcuts_edit_the_sidebar_draft_and_reset_to_defaults() -> Result<(), Box<dyn std::error::Error>>
{
    let mut app = super::tests::app(Page::Shortcuts, None)?;
    let click = |app: &mut App, action| {
        let entity = app.world_mut().spawn(action).observe(edit).id();
        app.world_mut().trigger(Activate { entity });
    };
    click(&mut app, Edit::Select("battle"));
    click(&mut app, Edit::Up);
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        lists(owner.preferences_draft().ok_or("draft")?).0[0].1,
        "battle"
    );
    assert!(owner.settings.preferences.toolbar_order.is_none());
    click(&mut app, Edit::Remove);
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        lists(owner.preferences_draft().ok_or("draft")?)
            .1
            .iter()
            .any(|e| e.1 == "battle")
    );
    click(&mut app, Edit::Add);
    assert_eq!(app.world().resource::<OptionsState>().revision, 4);
    app.world_mut().non_send_mut::<HostOwner>().apply(false);
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        lists(&owner.settings.preferences).0.last().map(|e| e.1),
        Some("battle")
    );
    let entity = app.world_mut().spawn(Control::Reset).observe(activate).id();
    app.world_mut().trigger(Activate { entity });
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        owner
            .preferences_draft()
            .ok_or("draft")?
            .toolbar_order
            .is_none()
    );
    Ok(())
}
