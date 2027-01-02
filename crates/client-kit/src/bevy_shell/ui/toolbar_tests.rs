use super::*;
#[test]
fn toolbar_registry_sorted() {
    assert!(TOOLBAR.windows(2).all(|pair| pair[0].0 < pair[1].0));
}
#[test]
fn toolbar_opens_window() -> Result<(), Box<dyn std::error::Error>> {
    for label in [
        "Analysers",
        "Battle",
        "Change Channel",
        "Chat",
        "Depot",
        "Compendium",
        "Inspection",
        "Inventory",
        "Loot Containers",
        "Market",
        "Minimap",
        "Options",
        "Party",
        "Quest Log",
        "Skills",
        "Spellbook",
        "Store Inbox",
        "Unjustified Points",
        "VIP",
    ] {
        let mut owner = HostOwner::new(None)?;
        owner.settings.preferences.visible_panels.clear();
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.bevy_hud_skills_fixture()?;
        outbox.bevy_cyclopedia_initialize(true, false, false);
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let entry = TOOLBAR
            .iter()
            .find(|entry| entry.0 == label)
            .ok_or("missing toolbar entry")?;
        let mut app = App::new();
        app.init_resource::<toolbar::Manager>()
            .insert_non_send(owner);
        let button = app
            .world_mut()
            .spawn((entry.1, Node::default()))
            .observe(activate)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        let owner = app.world().non_send::<HostOwner>();
        match entry.1 {
            Control::Panel(id) => assert!(owner.settings.preferences.panel_visible(id)),
            Control::Depot => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.depot_panel().open)
            ),
            Control::Options => assert!(owner.draft().is_some()),
            // chsw: the window opens; a session without capability 512 shows why it cannot.
            Control::ChangeChannel => assert!(
                owner.dialogs.active()
                    && owner
                        .play
                        .as_ref()
                        .is_some_and(|play| play.link.channel_switch_panel().open)
            ),
            Control::Analysers => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.analyser_panel().open)
            ),
            Control::Skills => assert!(commands.try_recv().is_ok()),
            Control::Inspection => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.inspection_panel().open)
            ),
            Control::Loot => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.discovery_panel().loot.open)
            ),
            Control::Notices => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.notices_panel().open)
            ),
            Control::Market => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.market_panel().open)
            ),
            Control::UnjustifiedPoints => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.party_skull_panel().open)
            ),
            Control::Party => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.party_is_open())
            ),
            Control::Quests => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.quest_window_open())
            ),
            Control::Spells => assert!(
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.spellbook_window_open())
            ),
            Control::StoreInbox => {
                let play = owner.play.as_ref().ok_or("missing play")?;
                assert!(play.link.cyclopedia_character_panel().inbox_items.open);
                let crate::combat_input::PlayCommand::Feature(command) =
                    outbox.poll_cyclopedia_command(&mut commands)?
                else {
                    return Err("expected remote inbox summary request".into());
                };
                assert_eq!((command.capability, command.kind), (199, 388));
                assert_eq!(command.payload, [130, 0, 0]);
            }
            _ => return Err("unexpected toolbar action".into()),
        }
    }
    Ok(())
}

#[test]
fn toolbar_covers_existing_keyboard_windows() {
    for label in [
        "Cyclopedia",
        "Daily Rewards",
        "Forge",
        "Highscores",
        "Imbuing",
        "NPC Trade",
        "Outfit",
        "Prey",
        "Report Bug",
        "Report Player",
        "Stash",
        "Store",
        "Task Board",
        "Weapon Proficiency",
        "Wheel",
    ] {
        assert!(
            TOOLBAR.iter().any(|entry| entry.0 == label),
            "missing {label}"
        );
    }
}

#[test]
fn toolbar_shortcuts_activate_existing_window_owners() -> Result<(), Box<dyn std::error::Error>> {
    for &(label, control) in TOOLBAR {
        let Control::Shortcut(id) = control else {
            continue;
        };
        let mut owner = HostOwner::new(None)?;
        let (link, _commands, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        // Capability admission is required; no report response payload is fabricated.
        if id == "report" {
            outbox.bevy_report_selected(true);
        }
        owner.phase = crate::bevy_shell::owner::Phase::Playing;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let mut app = App::new();
        app.init_resource::<toolbar::Manager>()
            .insert_non_send(owner);
        let button = app
            .world_mut()
            .spawn((control, Node::default()))
            .observe(activate)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        if id == "map" || id == "houses" {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            assert!(if id == "map" {
                owner.take_satellite_request()
            } else {
                owner.take_house_request()
            });
            continue;
        }
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        let open = match id {
            "bars" => !owner.settings.preferences.action_bar.visible,
            "cyclopedia" => link.cyclopedia_character_panel().open,
            "rewards" => link.daily_reward_panel().open,
            "forge" => link.item_forge_panel().open,
            "outfit" => link.appearance_panel().open,
            "prey" => link.prey_panel().open,
            "proficiency" => link.weapon_proficiency_is_open(),
            "wheel" => link.wheel_panel().open,
            "highscores" => owner.controls.highscores_generation == Some(owner.generation()),
            "imbuing" => link.imbue_panel().open,
            "stash" => link.stash_panel().open,
            "store" => link.store_panel().open,
            "tasks" => link.task_board_panel().open,
            "bestiary_tracker" => link.cyclopedia_tracker_panel().bestiary_widget_open,
            "bosstiary_tracker" => link.cyclopedia_tracker_panel().bosstiary_widget_open,
            "bug" => link.player_report_panel().bug.open,
            "report" => link.player_report_panel().open,
            "memorial" => link.appearance_panel().memorial.open,
            "premium" => {
                link.feature_form_view(form_by_title(link, "Oteryn Premium overview")?)
                    .open
            }
            "private" => {
                link.feature_form_view(form_by_title(link, "Private channels")?)
                    .open
            }
            "returner" => link.daily_reward_panel().returner_open,
            "sanctions" => link.sanctions_panel().open,
            // `toolbar/forms.rs` checks its buttons itself.
            _ if toolbar::forms::has(id) => true,
            // Without a selected NPC the keyboard owner must not invent one.
            "npc" => !link.npc_dialogue_is_visible(),
            _ => false,
        };
        assert!(open, "{label} did not reach its window owner");
    }
    Ok(())
}

#[test]
fn social_toolbar_opens_join_team() -> Result<(), Box<dyn std::error::Error>> {
    let control = TOOLBAR
        .iter()
        .find(|(label, _)| *label == "Social")
        .map(|(_, control)| *control)
        .ok_or("Social toolbar entry absent")?;
    let mut owner = HostOwner::new(None)?;
    let (link, _, _) = crate::play::play_channel();
    link.use_shared_frontend();
    let view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    assert!(open_toolbar(&mut owner, control));
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .discovery_panel()
            .teams
            .open
    );
    Ok(())
}

#[test]
fn store_inbox_has_remote_toolbar_entry() {
    assert!(TOOLBAR.iter().any(|entry| entry.0 == "Store Inbox"));
}

fn form_by_title(
    link: &crate::play::PlayLink,
    title: &str,
) -> Result<crate::play::FeatureForm, Box<dyn std::error::Error>> {
    crate::play::FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(link) == title)
        .ok_or_else(|| format!("missing form {title}").into())
}

#[test]
fn entry_screen_has_no_status_prose_and_options_use_global_size()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(HostOwner::new(None)?)
        .add_systems(Startup, setup);
    app.update();
    assert!(
        !app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.starts_with("Offline"))
    );
    let window = app
        .world_mut()
        .query::<(&Name, &Node)>()
        .iter(app.world())
        .find_map(|(name, node)| (name.as_str() == "options.window").then(|| node.clone()))
        .ok_or("options window")?;
    assert_eq!((window.width, window.height), (px(685.), px(534.)));
    Ok(())
}

#[test]
fn s6fu1_quest_and_vip_buttons_defer_first_reads_until_admitted()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    let mut owner = HostOwner::new(None)?;
    owner.settings.preferences.visible_panels.clear();
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.begin_exchange_admission();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    assert!(open_toolbar(&mut owner, Control::Quests));
    assert!(open_toolbar(&mut owner, Control::Panel("vip")));
    assert!(commands.try_recv().is_err());
    outbox.finish_test_panel_admission();
    assert!(matches!(commands.try_recv()?, PlayCommand::QuestLog(_)));
    assert!(matches!(commands.try_recv()?, PlayCommand::Vip(_)));
    Ok(())
}
