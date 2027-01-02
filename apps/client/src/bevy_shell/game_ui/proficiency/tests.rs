use super::*;
use crate::bevy_shell::owner::HostOwner;
use crate::{
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use bevy::ui_widgets::Activate;
use oteryn_client_runtime::{
    raw_feature::{FeatureCommand, GatedCommandResult},
    weapon_proficiency::{
        ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
        SelectPerkRequest,
    },
};
use oteryn_client_ui::weapon_proficiency::Intent;
use oteryn_session::CommandStatus;
#[path = "art_tests.rs"]
mod art_tests;
#[path = "batch17_perk.rs"]
mod batch17_perk;
#[path = "batch26_shape.rs"]
mod batch26_shape;
#[path = "batch30_filters.rs"]
mod batch30_filters;
#[path = "press_tests.rs"]
mod press;
use press::{bars, chosen, click, control, says, show_shaping};
#[path = "kept_draft_tests.rs"]
mod kept_draft;
#[path = "layout_tests.rs"]
mod layout;
#[path = "options_forget_tests.rs"]
mod options_forget;
#[path = "paged_refresh_tests.rs"]
mod paged_refresh;
#[path = "poll_click_tests.rs"]
mod poll_click;
#[path = "rank_max_tests.rs"]
mod rank_max;
#[path = "recovery_controls_tests.rs"]
mod recovery_controls;
#[path = "window_clicks.rs"]
mod window_clicks;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);
fn catalogue(experience: u32) -> ProficiencyCataloguePage {
    ProficiencyCataloguePage {
        offset: 0,
        total: 2,
        entries: vec![
            ProficiencyCatalogueEntry {
                definition: 258,
                weapon: "sword".into(),
                name: "Sword".into(),
                experience,
                thresholds: [100, 200, 300, 400, 500, 600, 700, 800, 900],
                levels: vec![
                    ProficiencyCatalogueLevel {
                        selected: Some(0),
                        perks: vec!["Critical hit +1%".into(), "Damage +2%".into()],
                    },
                    ProficiencyCatalogueLevel {
                        selected: None,
                        perks: vec!["Life leech +1%".into()],
                    },
                ],
            },
            ProficiencyCatalogueEntry {
                definition: 259,
                weapon: "axe".into(),
                name: "Axe".into(),
                experience: 0,
                thresholds: [100, 200, 300, 400, 500, 600, 700, 800, 900],
                levels: vec![ProficiencyCatalogueLevel {
                    selected: None,
                    perks: vec!["Damage +3%".into()],
                }],
            },
        ],
    }
}
fn publish(outbox: &crate::play::Outbox, page: &ProficiencyCataloguePage) -> Result {
    outbox.bevy_proficiency_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: page.encode().ok_or("catalogue encoding")?,
    });
    Ok(())
}
fn command(
    outbox: &crate::play::Outbox,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> std::result::Result<FeatureCommand, Box<dyn std::error::Error>> {
    let marker = commands.try_recv()?;
    match marker {
        PlayCommand::Feature(command) if !matches!(command.capability, 195 | 448 | 736) => {
            Ok(command)
        }
        marker => outbox
            .fixture_feature_command(marker)
            .ok_or_else(|| "feature command".into()),
    }
}
fn app() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_proficiency_initialize();
    open(&link)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    publish(&outbox, &catalogue(150))?;
    let mut app = shell(link)?;
    app.update();
    Ok((app, commands, outbox))
}
fn open(link: &crate::play::PlayLink) -> Result {
    link.weapon_proficiency_input(&[oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(19)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)
            .with(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    }]);
    Ok(())
}
fn shell(link: crate::play::PlayLink) -> std::result::Result<App, Box<dyn std::error::Error>> {
    shell_with_preferences(link, None)
}

fn shell_with_preferences(
    link: crate::play::PlayLink,
    preferences: Option<std::path::PathBuf>,
) -> std::result::Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(preferences)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    parts::install(&mut app);
    install(&mut app);
    Ok(app)
}
fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}
impl crate::window_tests::ProficiencyTextFixture for crate::play::PlayLink {
    fn test_proficiency_open_text(self) -> std::result::Result<Vec<String>, String> {
        let mut app = shell(self).map_err(|error| error.to_string())?;
        app.update();
        {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("active play")?.link;
            assert!(!link.weapon_proficiency_is_open());
            open(link).map_err(|error| error.to_string())?;
            assert!(link.weapon_proficiency_is_open());
        }
        app.update();
        app.world_mut().resource_mut::<State>().dirty = true;
        app.update();
        Ok(texts(&mut app))
    }
}
#[test]
fn proficiency_weapon_list() -> Result {
    let (mut app, mut commands, _) = app()?;
    // The list has the weapon with the most experience first, and the window opens with it.
    assert_eq!(app.world().resource::<State>().order, [0, 1]);
    for line in [
        "Sword",
        "150 / 200",
        "50 XP for next level",
        "Critical hit +1%",
    ] {
        assert!(says(&mut app, line), "{line}");
    }
    let shown = bars(&mut app);
    // One bar for each level, in percent, and one for the way to mastery.
    assert_eq!(shown.len(), 3);
    for bar in [(100, 100), (50, 100), (150, 400)] {
        assert!(shown.contains(&bar), "{bar:?} in {shown:?}");
    }
    click(&mut app, |kind| matches!(kind, Kind::Weapon(1)))?;
    app.update();
    for line in ["Axe", "0 / 100", "100 XP for next level"] {
        assert!(says(&mut app, line), "{line}");
    }
    assert!(bars(&mut app).contains(&(0, 300)));
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    assert!(says(&mut app, "Critical hit +1%"));
    assert!(
        commands.try_recv().is_err(),
        "selection must not invent a shaping query without capability 448"
    );
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}
#[test]
fn proficiency_perk_select_guard() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(1, 0)))?;
    assert!(
        commands.try_recv().is_err(),
        "locked level must never send an intent"
    );
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    assert!(commands.try_recv().is_err());
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    let sent = command(&outbox, &mut commands)?;
    assert_eq!((sent.capability, sent.kind), (195, 378));
    let selection = SelectPerkRequest::decode(&sent.payload).ok_or("perk request")?;
    assert_eq!(selection.definition.get(), 258);
    assert_eq!((selection.level, selection.perk), (0, Some(1)));
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    assert!(
        commands.try_recv().is_err(),
        "pending/stale widget must be fenced"
    );
    // A reply can invalidate the displayed catalogue before the next Bevy projection.
    outbox.bevy_proficiency_result(&GatedCommandResult {
        command_id: 2,
        status: CommandStatus::Rejected,
        server_sequence: 2,
        payload: vec![],
    });
    let owner = app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_request(Intent::Catalogue);
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    publish(&outbox, &catalogue(0))?;
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    assert!(
        commands.try_recv().is_err(),
        "a stale unlocked widget must not select after XP changes"
    );
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn proficiency_modal_and_session_fences() -> Result {
    let (mut app, mut commands, _) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    let blocker = app
        .world_mut()
        .spawn((super::super::GameModal, Node::default(), GlobalZIndex(999)))
        .id();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    assert!(commands.try_recv().is_err());
    app.world_mut().despawn(blocker);
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Control>()
            .iter(app.world())
            .count(),
        0
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn proficiency_reopen_restarts_catalogue_after_all_pages() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert_eq!(command(&outbox, &mut commands)?.payload, 0u32.to_be_bytes());
    let mut first = catalogue(150);
    first.total = 3;
    publish(&outbox, &first)?;
    app.update();
    let next = command(&outbox, &mut commands)?;
    assert_eq!(next.kind, 660);
    assert_eq!(next.payload, 2u32.to_be_bytes());
    let mut last = catalogue(150);
    last.offset = 2;
    last.total = 3;
    last.entries.truncate(1);
    last.entries[0].definition = 260;
    last.entries[0].weapon = "club".into();
    last.entries[0].name = "Club".into();
    publish(&outbox, &last)?;
    app.update();
    assert!(app.world().resource::<State>().order.contains(&2), "Club");
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    let key = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(19)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)
            .with(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[key], false);
    let reopened = command(&outbox, &mut commands)?;
    assert_eq!(reopened.kind, 660);
    assert_eq!(
        reopened.payload,
        0u32.to_be_bytes(),
        "reopening must refresh from the first catalogue page"
    );
    Ok(())
}

#[test]
fn proficiency_poll_preserves_panes_scroll_and_focused_control() -> Result {
    use bevy::{
        input_focus::{FocusCause, InputFocus},
        ui::ScrollPosition,
        ui_widgets::ScrollArea,
    };
    let (mut app, _commands, outbox) = app()?;
    app.init_resource::<InputFocus>();
    let panes: Vec<_> = app
        .world_mut()
        .query_filtered::<Entity, With<ScrollArea>>()
        .iter(app.world())
        .collect();
    let weapon = app
        .world()
        .resource::<State>()
        .window
        .as_ref()
        .ok_or("window")?
        .list();
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(weapon, FocusCause::Navigated);
    for pane in &panes {
        app.world_mut()
            .entity_mut(*pane)
            .insert(ScrollPosition(Vec2::new(0., 50.)));
    }
    publish(&outbox, &catalogue(175))?;
    app.update();
    for pane in panes {
        assert_eq!(
            app.world()
                .get::<ScrollPosition>(pane)
                .ok_or("pane replaced")?
                .0
                .y,
            50.
        );
    }
    assert!(
        app.world().get::<List>(weapon).is_some(),
        "focused control replaced"
    );
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(weapon));
    assert!(bars(&mut app).contains(&(175, 400)));
    Ok(())
}

#[test]
fn proficiency_preview_does_not_commit_and_close_offers_discard() -> Result {
    let (mut app, mut commands, _) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    assert!(commands.try_recv().is_err());
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    assert!(says(&mut app, "Would you like to save your perks?"));
    click(&mut app, |kind| matches!(kind, Kind::DiscardClose))?;
    app.update();
    assert!(commands.try_recv().is_err());
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .weapon_proficiency_is_open()
    );
    Ok(())
}

#[test]
fn proficiency_applies_a_reviewed_build_only_after_each_server_confirmation() -> Result {
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
    let (mut app, mut commands, outbox) = app()?;
    publish(&outbox, &catalogue(300))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(1, 0)))?;
    app.update();
    assert!(commands.try_recv().is_err());
    click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    let first = command(&outbox, &mut commands)?;
    assert_eq!(
        SelectPerkRequest::decode(&first.payload)
            .ok_or("first perk")?
            .level,
        0
    );
    assert!(commands.try_recv().is_err());
    for (id, selections) in [(2, vec![Some(1), None]), (3, vec![Some(1), Some(0)])] {
        outbox.bevy_proficiency_result(&GatedCommandResult {
            command_id: id,
            server_sequence: id,
            status: CommandStatus::Accepted,
            payload: SelectPerkReply {
                result: SelectPerkResult::Accepted,
                selections,
            }
            .encode()
            .ok_or("perk reply")?,
        });
        app.update();
        if id == 2 {
            let next = command(&outbox, &mut commands)?;
            assert_eq!(
                SelectPerkRequest::decode(&next.payload)
                    .ok_or("next perk")?
                    .level,
                1
            );
        }
        assert!(commands.try_recv().is_err());
    }
    assert!(says(&mut app, draft::SAVED));
    Ok(())
}

#[test]
fn restored_proficiency_preview_allows_switch_and_refresh_then_apply() -> Result {
    for refresh in [false, true] {
        let (mut app, mut commands, outbox) = app()?;
        click(&mut app, |k| matches!(k, Kind::Weapon(0)))?;
        app.update();
        click(&mut app, |k| matches!(k, Kind::Perk(0, 1)))?;
        app.update();
        click(&mut app, |k| matches!(k, Kind::Perk(0, 0)))?;
        app.update();
        if refresh {
            click(&mut app, |k| matches!(k, Kind::Refresh))?;
            assert_eq!(command(&outbox, &mut commands)?.kind, 660);
        } else {
            click(&mut app, |k| matches!(k, Kind::Weapon(1)))?;
        }
        let mut page = catalogue(250);
        page.entries[1].experience = 250;
        publish(&outbox, &page)?;
        app.update();
        click(&mut app, |k| {
            if refresh {
                matches!(k, Kind::Perk(0, 1))
            } else {
                matches!(k, Kind::Perk(0, 0))
            }
        })?;
        app.update();
        click(&mut app, |k| matches!(k, Kind::Apply))?;
        let sent = command(&outbox, &mut commands)?;
        let selection = SelectPerkRequest::decode(&sent.payload).ok_or("perk request")?;
        assert_eq!(selection.definition.get(), if refresh { 258 } else { 259 });
    }
    Ok(())
}

fn reply(outbox: &crate::play::Outbox, sequence: u64, payload: Vec<u8>) {
    outbox.bevy_proficiency_result(&GatedCommandResult {
        command_id: sequence,
        status: CommandStatus::Accepted,
        server_sequence: sequence,
        payload,
    });
}
fn shaping_state(revision: u64) -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
    first_slot(revision, Some(true))
}
/// The first slot shapes level 1, with an offer to answer or without; `None` is an empty slot.
fn first_slot(
    revision: u64,
    offered: Option<bool>,
) -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
    use oteryn_client_runtime::weapon_proficiency_state::{Slot, State};
    Ok(State {
        definition: 258,
        revision,
        slots: [
            offered.map(|offered| Slot {
                level: 0,
                rank: 1,
                current: "Attack +1".into(),
                next: "Attack +2".into(),
                maximum: "Attack +10".into(),
                offers: if offered {
                    vec!["Defence +2".into(), "Skill +2".into(), "Health +2".into()]
                } else {
                    Vec::new()
                },
            }),
            None,
        ],
        modify_dust: [10, 20],
        rank_dust: [5; 10],
        reshape_dust: 30,
        clear_dust: 40,
        orbs: 2,
    }
    .encode()
    .ok_or("shaping state encoding")?)
}
#[test]
fn proficiency_not_found_notice_survives_redraws() -> Result {
    proficiency_recovery_notice_survives_redraws("bevy-receipt-not-found", false)
}

#[test]
fn proficiency_exhausted_notice_survives_redraws() -> Result {
    proficiency_recovery_notice_survives_redraws("bevy-receipt-exhausted", true)
}

fn proficiency_recovery_notice_survives_redraws(
    character: &'static str,
    exhausted: bool,
) -> Result {
    use oteryn_client_runtime::weapon_proficiency::ProficiencyPage;
    let (link, mut commands, outbox) =
        crate::play::PlayLink::proficiency_notice_test_channel(character, exhausted)
            .map_err(|error| -> Box<dyn std::error::Error> { error })?;
    link.use_shared_frontend();
    outbox.bevy_proficiency_initialize();
    outbox.bevy_proficiency_state_initialize();
    open(&link)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    let mut app = shell(link)?;
    let notice = "The server refused the proficiency action";
    let visible = |app: &mut App| {
        texts(app)
            .iter()
            .any(|text| text.lines().any(|line| line == notice))
    };
    app.update();
    assert!(visible(&mut app), "initial recovery notice");

    publish(&outbox, &catalogue(150))?;
    app.update();
    assert!(visible(&mut app), "after the catalogue reply (660)");

    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 732);
    app.update();
    reply(&outbox, 2, shaping_state(9)?);
    app.update();
    assert!(visible(&mut app), "after the shaping state reply (732)");

    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_tick(std::time::Instant::now() + std::time::Duration::from_secs(6));
    assert_eq!(command(&outbox, &mut commands)?.kind, 641);
    app.update();
    let page = ProficiencyPage {
        offset: 0,
        total: 0,
        rows: Vec::new(),
    };
    reply(&outbox, 3, page.encode().ok_or("progress encoding")?);
    app.update();
    assert!(visible(&mut app), "after the progress reply (641)");

    let mut search = app.world_mut().query::<&mut bevy::text::EditableText>();
    *search.single_mut(app.world_mut())? = bevy::text::EditableText::new("sword");
    app.update();
    assert_eq!(app.world().resource::<State>().search, "sword");
    assert!(visible(&mut app), "after editing search");

    if exhausted {
        let dismiss = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == "Dismiss").then_some(parent.parent()))
            .ok_or("notice dismissal button")?;
        app.world_mut().trigger(Activate { entity: dismiss });
        app.update();
        assert!(!visible(&mut app), "after acknowledging the notice");
    }
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    assert!(!visible(&mut app));
    open(
        &app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link,
    )?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    app.update();
    assert!(
        !visible(&mut app),
        "after deliberately closing and reopening"
    );
    Ok(())
}

#[test]
fn proficiency_shapes_slot_through_modify_rank_reshape_and_confirmed_clear() -> Result {
    use oteryn_client_runtime::weapon_proficiency::{
        ModificationOperation, ModificationReply, ModificationRequest, ModificationResult,
        ModifiedSlot,
    };
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_proficiency_state_initialize();
    // Actions bind to the observed panel; let the window observe the selected capability.
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    let query = command(&outbox, &mut commands)?;
    assert_eq!((query.capability, query.kind), (448, 732));
    assert_eq!(query.payload, 258u32.to_be_bytes());
    let mut revision = 9;
    reply(&outbox, 2, shaping_state(revision)?);
    app.update();
    show_shaping(&mut app)?;
    for line in [
        "Shapes level 1",
        "Rank 1 of 10",
        "Now: Attack +1",
        "Highest rank: Attack +10",
        "You carry 2 orbs.",
    ] {
        assert!(says(&mut app, line), "{line}");
    }
    assert!(chosen(&mut app, |kind| kind == Kind::Slot(1)));
    click(&mut app, |kind| matches!(kind, Kind::Slot(2)))?;
    assert!(commands.try_recv().is_err(), "selecting a slot is local");
    app.update();
    assert!(chosen(&mut app, |kind| kind == Kind::Slot(2)));
    assert!(says(&mut app, "Empty"));
    click(&mut app, |kind| matches!(kind, Kind::Slot(1)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Offer(2)))?;
    assert!(commands.try_recv().is_err(), "choosing an offer is local");
    app.update();
    assert!(chosen(&mut app, |kind| kind == Kind::Offer(2)));
    assert!(control(&mut app, |kind| kind == Kind::Offer(3)).is_none());
    type Matcher = fn(Kind) -> bool;
    // Each step with the slot it needs: the server refuses it for any other.
    let steps: [(Option<bool>, Matcher, ModificationOperation); 7] = [
        (
            Some(true),
            |kind| matches!(kind, Kind::Shape(Intent::ReshapeChoose)),
            ModificationOperation::ReshapeChoose { choice: Some(2) },
        ),
        (
            Some(true),
            |kind| matches!(kind, Kind::Shape(Intent::DeclineOffer)),
            ModificationOperation::ReshapeChoose { choice: None },
        ),
        (
            Some(false),
            |kind| matches!(kind, Kind::Shape(Intent::ConfirmClear)),
            ModificationOperation::Clear,
        ),
        (
            None,
            |kind| matches!(kind, Kind::Modify(0)),
            ModificationOperation::Modify { level: 0 },
        ),
        (
            Some(false),
            |kind| matches!(kind, Kind::Shape(Intent::RankUp)),
            ModificationOperation::RankUp,
        ),
        (
            Some(false),
            |kind| matches!(kind, Kind::Shape(Intent::OrbRank)),
            ModificationOperation::OrbRank,
        ),
        (
            Some(false),
            |kind| matches!(kind, Kind::Shape(Intent::ReshapeOffer)),
            ModificationOperation::ReshapeOffer,
        ),
    ];
    let mut sequence = 3;
    let needed = steps.map(|(slot, ..)| slot);
    for (step, (_, target, operation)) in steps.into_iter().enumerate() {
        if operation == ModificationOperation::Clear {
            click(&mut app, |kind| matches!(kind, Kind::Shape(Intent::Clear)))?;
            assert!(
                commands.try_recv().is_err(),
                "Clear first asks for confirmation"
            );
            app.update();
            assert!(says(
                &mut app,
                "Do you want to clear slot 1? This costs 40 dust."
            ));
        }
        click(&mut app, target)?;
        let sent = command(&outbox, &mut commands)?;
        assert_eq!(
            (sent.capability, sent.kind),
            (195, operation.command_type())
        );
        let request =
            ModificationRequest::decode(sent.kind, &sent.payload).ok_or("modification request")?;
        assert_eq!(request.definition.get(), 258);
        assert_eq!(request.slot, 1);
        assert_eq!(request.operation, operation);
        assert_eq!(request.expected_revision, revision);
        let slot = (operation != ModificationOperation::Clear).then_some(ModifiedSlot {
            level: 0,
            entry_index: 4,
            rank: 2,
            pending_offer: None,
        });
        reply(
            &outbox,
            sequence,
            ModificationReply {
                result: ModificationResult::Accepted,
                slot,
            }
            .encode(),
        );
        app.update();
        assert!(says(&mut app, wording::ACCEPTED));
        // The accepted change invalidates the projection; the window re-reads committed state.
        let refresh = command(&outbox, &mut commands)?;
        assert_eq!(refresh.kind, 732);
        revision += 1;
        let next = needed.get(step + 1).copied().unwrap_or(Some(true));
        reply(&outbox, sequence + 1, first_slot(revision, next)?);
        sequence += 2;
        app.update();
        let shown = app.world().resource::<State>().snapshot.as_ref();
        let shaping = shown.and_then(|panel| panel.shaping.as_ref());
        assert_eq!(shaping.map(|shaping| shaping.revision), Some(revision));
    }
    Ok(())
}

#[test]
fn proficiency_close_while_catalogue_refresh_is_pending() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_panel();
    assert!(!panel.open);
    Ok(())
}

#[test]
fn save_and_close_waits_for_a_periodic_refresh() -> Result {
    save_and_close_during_refresh(false)
}

#[test]
fn regression_save_and_close_after_refresh_reply_before_projection() -> Result {
    save_and_close_during_refresh(true)
}

fn save_and_close_during_refresh(reply_first: bool) -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    app.update();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .weapon_proficiency_tick(std::time::Instant::now() + std::time::Duration::from_secs(6));
    assert_eq!(command(&outbox, &mut commands)?.kind, 641);
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    let page = oteryn_client_runtime::weapon_proficiency::ProficiencyPage {
        offset: 0,
        total: 0,
        rows: Vec::new(),
    };
    let progress = page.encode().ok_or("progress reply")?;
    if reply_first {
        reply(&outbox, 2, progress);
        click(&mut app, |kind| matches!(kind, Kind::SaveClose))?;
    } else {
        click(&mut app, |kind| matches!(kind, Kind::SaveClose))?;
        assert!(commands.try_recv().is_err());
        reply(&outbox, 2, progress);
    }
    app.update();
    assert!(SelectPerkRequest::decode(&command(&outbox, &mut commands)?.payload).is_some());
    confirm_perk(&outbox, 3)?;
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .weapon_proficiency_is_open()
    );
    Ok(())
}

#[test]
fn close_and_escape_wait_for_an_applying_draft() -> Result {
    for escape in [false, true] {
        let (mut app, mut commands, outbox) = app()?;
        click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Apply))?;
        command(&outbox, &mut commands)?;
        app.update();
        if escape {
            use bevy::input::keyboard::{Key, KeyboardInput};
            app.world_mut().write_message(KeyboardInput {
                key_code: KeyCode::Escape,
                logical_key: Key::Escape,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
        } else {
            click(&mut app, |kind| matches!(kind, Kind::Close))?;
        }
        app.update();
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .weapon_proficiency_is_open()
        );
        confirm_perk(&outbox, 2)?;
        app.update();
        assert!(
            !app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .weapon_proficiency_is_open()
        );
    }
    Ok(())
}

fn confirm_perk(outbox: &crate::play::Outbox, sequence: u64) -> Result {
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
    reply(
        outbox,
        sequence,
        SelectPerkReply {
            result: SelectPerkResult::Accepted,
            selections: vec![Some(1), None],
        }
        .encode()
        .ok_or("perk reply")?,
    );
    Ok(())
}

#[test]
fn regression_proficiency_close_while_applying_feedback_is_localized() -> Result {
    close_feedback_is_localized(false)
}

#[test]
fn regression_proficiency_save_during_refresh_feedback_is_localized() -> Result {
    close_feedback_is_localized(true)
}

fn close_feedback_is_localized(refresh: bool) -> Result {
    use oteryn_client_ui::localization::{Language, translate, with_language};
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
    app.update();
    if refresh {
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .weapon_proficiency_tick(std::time::Instant::now() + std::time::Duration::from_secs(6));
    } else {
        click(&mut app, |kind| matches!(kind, Kind::Apply))?;
    }
    command(&outbox, &mut commands)?;
    app.update();
    with_language(Language::De, || {
        click(&mut app, |kind| matches!(kind, Kind::Close))
    })?;
    app.update();
    if refresh {
        with_language(Language::De, || {
            click(&mut app, |kind| matches!(kind, Kind::SaveClose))
        })?;
        app.update();
    }
    let source = "Waiting for the server";
    let german = translate(Language::De, source);
    assert_ne!(german, source);
    assert!(says(&mut app, german));
    Ok(())
}

#[path = "parity_tests.rs"]
mod parity_tests;

#[path = "houses_world_tests.rs"]
mod houses_world_tests;

#[path = "notice_handoff_tests.rs"]
mod notice_handoff_tests;

#[path = "perk_marks_tests.rs"]
mod perk_marks_tests;

#[path = "recovery_locale_tests.rs"]
mod recovery_locale_tests;
