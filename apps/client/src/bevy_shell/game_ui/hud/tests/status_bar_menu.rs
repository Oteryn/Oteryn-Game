//! The menu of the status bar under the right button, `openDropMenu` of `widgets/statsbar.lua`.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, options_page::named, scenario};

fn menu(client: &mut Client) -> TestResult<Vec<String>> {
    client.player_right_click("the status bar", |app| named(app, "Status bar"))?;
    Ok(client.menu_rows())
}

fn prefs(client: &Client) -> &crate::play::ReferencePreferences {
    let owner = client.app.world().non_send::<HostOwner>();
    &owner.settings.preferences
}

#[test]
fn a_right_click_on_the_status_bar_changes_its_style_place_and_skills() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            outbox.bevy_hud_fixture(&[], None);
            let mut prefs = owner.settings.preferences.clone();
            prefs.status_bar_style = 0;
            prefs.status_bar_bottom = false;
            prefs.status_bar_experience = true;
            prefs.status_bar_skills = [false; 8];
            owner.settings.apply(prefs);
            Ok(())
        })?;
        assert_eq!(
            menu(&mut client)?,
            [
                "Switch to Compact Style",
                "Switch to Large Style",
                "Switch to Parallel Style",
                "Switch to Bottom Style",
                "-",
                "Hide Level",
                "Show Magic Level",
                "Show Axe Fighting Skill",
                "Show Club Fighting Skill",
                "Show Distance Fighting Skill",
                "Show Fist Fighting Skill",
                "Show Shielding Fighting Skill",
                "Show Sword Fighting Skill",
                "Show Fishing Fighting Skill",
                "-",
                "Hide Customisable Status Bars",
            ]
        );
        client.choose("Switch to Large Style")?;
        assert_eq!(prefs(&client).status_bar_style, 2);

        let rows = menu(&mut client)?;
        assert_eq!(rows[0], "Switch to Default Style");
        assert!(!rows.iter().any(|row| row == "Switch to Large Style"));
        client.choose("Show Axe Fighting Skill")?;
        assert_eq!(
            prefs(&client).status_bar_skills,
            [false, false, false, false, true, false, false, false]
        );

        assert!(menu(&mut client)?.contains(&"Hide Axe Fighting Skill".to_owned()));
        client.choose("Hide Level")?;
        assert!(!prefs(&client).status_bar_experience);

        menu(&mut client)?;
        client.choose("Switch to Bottom Style")?;
        assert!(prefs(&client).status_bar_bottom);
        client.wait("the bar in its new place", |app| {
            named(app, "Status bar").is_some()
        })?;

        assert!(menu(&mut client)?.contains(&"Switch to Top Style".to_owned()));
        client.choose("Hide Customisable Status Bars")?;
        assert!(!prefs(&client).status_bar_visible);
        client.wait("the hidden bar", |app| {
            let bar = named(app, "Status bar");
            bar.and_then(|bar| app.world().get::<Node>(bar))
                .is_some_and(|node| node.display == Display::None)
        })
    })
}

#[test]
fn a_skill_on_the_status_bar_has_its_polish_name() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || -> TestResult {
            let mut client = Client::new(SIZES[1], |owner, outbox| {
                outbox.bevy_hud_skills_fixture()?;
                let mut prefs = owner.settings.preferences.clone();
                prefs.status_bar_skills = [false, false, false, false, true, false, false, false];
                owner.settings.apply(prefs);
                Ok(())
            })?;
            client.wait("the axe skill in Polish", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<&Text, With<super::super::top_bar::SkillText>>()
                    .iter(world)
                    .any(|text| text.0.starts_with("Topór "))
            })
        })
    })
}
