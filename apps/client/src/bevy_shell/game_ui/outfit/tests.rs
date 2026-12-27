use super::*;
use oteryn_client_runtime::appearance::{Catalogue, Context, OutfitOption};
fn panel() -> Panel {
    Panel {
        selected: true,
        fields: [
            "knight".into(),
            "0".into(),
            String::new(),
            "0,0,0,0".into(),
            "revision".into(),
        ],
        catalogue: Some(Catalogue {
            context: Context {
                content_generation: [1; 32],
                cosmetics_digest: [2; 32],
            },
            root_revision: 1,
            selected: None,
            palette: vec![[128, 64, 32]; 133],
            outfits: vec![
                OutfitOption {
                    key: "knight".into(),
                    look_type: 128,
                    permitted_addons: 1,
                },
                OutfitOption {
                    key: "mage".into(),
                    look_type: 130,
                    permitted_addons: 3,
                },
            ],
            mounts: vec!["horse".into()],
        }),
        ..Default::default()
    }
}
#[test]
fn outfit_list_and_addons() {
    let mut p = panel();
    assert_eq!(outfits(&p), vec!["knight", "mage"]);
    assert!(!edit(&mut p, &Kind::Addon(2)));
    assert!(edit(&mut p, &Kind::Addon(1)));
    assert_eq!(p.fields[1], "1");
    assert!(edit(&mut p, &Kind::Outfit("mage".into())));
    assert!(edit(&mut p, &Kind::Addon(2)));
    assert_eq!(p.fields[1], "3");
}
#[test]
fn outfit_colour_parts() {
    assert_eq!(PARTS, ["Head", "Primary", "Secondary", "Detail"]);
    let mut p = panel();
    for part in 0..4 {
        assert!(edit(&mut p, &Kind::Colour(part, 132)));
    }
    assert_eq!(p.fields[3], "132,132,132,132");
    assert!(!edit(&mut p, &Kind::Colour(0, 133)));
}
#[test]
fn outfit_preview_uses_selection() {
    let mut p = panel();
    assert!(edit(&mut p, &Kind::Outfit("mage".into())));
    assert_eq!(p.preview().map(|v| v.look_type), Some(130));
    assert!(edit(&mut p, &Kind::Mount("horse".into())));
    assert_eq!(p.fields[2], "horse");
}
#[test]
fn outfit_ok_maps_apply() {
    assert_eq!(
        intent(&Kind::Ok),
        Some(oteryn_client_ui::appearance::Intent::Apply)
    );
    assert_eq!(intent(&Kind::Close), None);
}
#[test]
fn outfit_ok_sends_intent() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, outbox) = crate::play::play_channel();
    outbox.bevy_outfit_test_panel(panel());
    send(&link, &Kind::Ok);
    let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("appearance command missing".into());
    };
    assert_eq!(
        command.kind,
        oteryn_client_runtime::appearance::COMMAND_TYPE_APPEARANCE_CHANGE
    );
    let change = oteryn_client_runtime::appearance::Change::decode(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(change.selection.outfit_key, "knight");
    assert_eq!(change.selection.colours, [0; 4]);
    send(&link, &Kind::Ok);
    assert!(receiver.try_recv().is_err());
    Ok(())
}
#[test]
fn outfit_apply_explains_missing_server_content_revision_without_sending()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, outbox) = crate::play::play_channel();
    let mut value = panel();
    value.fields[4].clear();
    outbox.bevy_outfit_test_panel(value.clone());
    send(&link, &Kind::Colour(0, 132));
    send(&link, &Kind::Ok);
    let after = link.appearance_panel();
    assert!(!after.pending);
    assert!(receiver.try_recv().is_err());
    assert_eq!(after.fields[3], "132,0,0,0");
    assert_eq!(after.catalogue, value.catalogue);
    assert_eq!(
        after.feedback,
        "Appearance changes are unavailable: the server has not supplied the required outfit data"
    );
    Ok(())
}
#[test]
fn outfit_shortcut_follows_the_rebound_chord_and_the_input_fence()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        bevy_shell::owner::{ActivePlay, HostOwner},
        play::{PlayView, play_channel},
    };
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let key = |code: u16,
               modifiers: Modifiers|
     -> Result<NormalizedInputEvent, Box<dyn std::error::Error>> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Pressed,
            modifiers,
            repeat: false,
        })
    };
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, _outbox) = play_channel();
    link.use_shared_frontend();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner
        .settings
        .preferences
        .rebind("0025-appearance-open", "CTRL+ALT+SHIFT+L")?;
    let open = |owner: &HostOwner| {
        owner
            .play
            .as_ref()
            .is_some_and(|p| p.link.appearance_panel().open)
    };
    let default_chord = key(4, Modifiers::one(Modifier::Control).with(Modifier::Alt))?;
    let rebound = key(
        15,
        Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
    )?;
    owner.route_input(std::slice::from_ref(&default_chord), false);
    assert!(!open(&owner), "the old default chord was rebound away");
    owner.route_input(std::slice::from_ref(&rebound), true);
    assert!(
        !open(&owner),
        "blocked input (focused editor or modal window) must not open it"
    );
    owner.route_input(&[rebound], false);
    assert!(open(&owner), "the rebound chord opens the outfit window");
    Ok(())
}

#[test]
fn outfit_escape_waits_for_top_modal() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = crate::play::play_channel();
    let mut value = panel();
    value.open = true;
    outbox.bevy_outfit_test_panel(value);
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let higher = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(300), Node::default()))
        .id();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .open
    );
    app.world_mut().despawn(higher);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .open
    );
    Ok(())
}

#[test]
fn outfit_content_updates_preserve_scroll_position() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = crate::play::play_channel();
    let mut value = panel();
    value.open = true;
    outbox.bevy_outfit_test_panel(value);
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let root = app
        .world_mut()
        .query_filtered::<Entity, (With<bevy::ui_widgets::ScrollArea>, With<Window>)>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(root)
        .insert(ScrollPosition(Vec2::new(0., 100.)));
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .appearance_edit(1, "1".into());
    app.update();
    let root = app
        .world_mut()
        .query_filtered::<Entity, (With<bevy::ui_widgets::ScrollArea>, With<Window>)>()
        .single(app.world())?;
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(root)
            .ok_or("scroll position")?
            .0,
        Vec2::new(0., 100.)
    );
    Ok(())
}

fn editor_app() -> Result<(App, crate::play::Outbox), Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, outbox) = crate::play::play_channel();
    let mut p = panel();
    p.open = true;
    outbox.bevy_outfit_test_panel(p);
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    Ok((app, outbox))
}
#[test]
fn outfit_escape_respects_foreground_modal() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _) = editor_app()?;
    let higher = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(500), Node::default()))
        .id();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .open
    );
    app.world_mut().despawn(higher);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.update();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .open
    );
    Ok(())
}

#[test]
fn outfit_cancel_restores_confirmed_appearance() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, outbox) = editor_app()?;
    let mut p = panel();
    p.open = true;
    p.confirmed = Some(oteryn_client_runtime::appearance::Selected {
        selection: oteryn_client_runtime::appearance::Selection {
            outfit_key: "knight".into(),
            addons: 0,
            mount_key: None,
            colours: [0; 4],
        },
        revision: 1,
        provenance: "test".into(),
    });
    outbox.bevy_outfit_test_panel(p);
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    for kind in [
        Kind::Outfit("mage".into()),
        Kind::Addon(2),
        Kind::Colour(0, 1),
        Kind::Mount("horse".into()),
    ] {
        send(link, &kind);
    }
    app.update();
    let close = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(id, a)| matches!(a.kind, Kind::Close).then_some(id))
        .ok_or("cancel")?;
    app.world_mut().trigger(Activate { entity: close });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    link.appearance_open();
    assert_eq!(
        &link.appearance_panel().fields[..4],
        &["knight", "0", "", "0,0,0,0"]
    );
    Ok(())
}

#[test]
fn outfit_preview_rotates_verified_artwork() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut assets = preview::Assets::load(&root)?;
    let selection = panel();
    let south = assets.draw_panel(&selection, 2, 0, false)?;
    let east = assets.draw_panel(&selection, 1, 0, false)?;
    assert!(south != east, "rotation must change the displayed sprite");
    Ok(())
}

fn finish_draw(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.world().resource::<State>().draw.is_some() {
        if std::time::Instant::now() >= deadline {
            return Err("outfit draw timed out".into());
        }
        std::thread::yield_now();
        app.update();
    }
    Ok(())
}

#[test]
fn outfit_preview_buttons_animate_the_retained_image_without_sending_a_change()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::ActivePlay;
    use std::time::Duration;
    let mut owner = HostOwner::new(None)?;
    let generation = owner.generation();
    let (link, mut receiver, _) = crate::play::play_channel();
    owner.play = Some(ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let artwork = preview::Assets::load(&root)?;
    let mut images = Assets::<Image>::default();
    let handle = images.add(Image::default());
    let mut app = App::new();
    app.insert_non_send(owner)
        .insert_resource(images)
        .insert_resource(Time::<Real>::default())
        .insert_resource(State {
            rendered: Some((generation, panel())),
            artwork: Some(artwork),
            image: Some(handle.clone()),
            ..default()
        })
        .add_systems(Update, animation::animate);
    let mut control = |kind| {
        app.world_mut()
            .spawn((
                Node::default(),
                Action {
                    generation,
                    kind: Kind::Preview(kind),
                },
            ))
            .observe(activate)
            .id()
    };
    let right = control(animation::Control::Right);
    let left = control(animation::Control::Left);
    let stop = control(animation::Control::Movement(false));
    let walk = control(animation::Control::Movement(true));
    let pixels = |app: &App| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        app.world()
            .resource::<Assets<Image>>()
            .get(&handle)
            .and_then(|image| image.data.clone())
            .ok_or_else(|| "image".into())
    };
    let placeholder = pixels(&app)?;
    app.update();
    assert_eq!(
        pixels(&app)?,
        placeholder,
        "sprite sheets were drawn on the input frame"
    );
    finish_draw(&mut app)?;
    let south = pixels(&app)?;
    app.world_mut().trigger(Activate { entity: right });
    app.update();
    finish_draw(&mut app)?;
    assert!(pixels(&app)? != south);
    app.world_mut().trigger(Activate { entity: left });
    app.update();
    finish_draw(&mut app)?;
    assert_eq!(pixels(&app)?, south);
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_millis(300));
    app.update();
    finish_draw(&mut app)?;
    assert!(
        pixels(&app)? != south,
        "walking must advance the rendered frame"
    );
    app.world_mut().trigger(Activate { entity: stop });
    app.update();
    finish_draw(&mut app)?;
    let standing = pixels(&app)?;
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_secs(1));
    app.update();
    finish_draw(&mut app)?;
    assert_eq!(pixels(&app)?, standing);
    app.world_mut().trigger(Activate { entity: walk });
    assert!(app.world().resource::<State>().playback.moving);
    assert_eq!(
        app.world().resource::<State>().image.as_ref(),
        Some(&handle)
    );
    assert_eq!(
        app.world().resource::<State>().rendered,
        Some((generation, panel()))
    );
    assert!(
        receiver.try_recv().is_err(),
        "preview controls must stay local"
    );
    app.world_mut().resource_mut::<State>().rendered = None;
    app.update();
    finish_draw(&mut app)?;
    assert_eq!(app.world().resource::<State>().playback.direction, 2);
    Ok(())
}

#[test]
fn outfit_mount_composition_requires_owned_key_and_matching_metadata_digest()
-> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut assets = preview::Assets::load(&root)?;
    let mut document: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/cosmetics/outfits/authoring.json"),
    )?)?;
    document["document"]["schema"] = "OTERYN_CHARACTER_COSMETICS_CANDIDATE/v1".into();
    let digest = Sha256::digest(serde_json::to_vec(&document["document"])?).into();
    let mut p = panel();
    let catalogue = p.catalogue.as_mut().ok_or("catalogue")?;
    catalogue.context.cosmetics_digest = digest;
    catalogue.mounts.push("oteryn:content.mount.haze".into());
    let plain = assets.draw_panel(&p, 2, 0, true)?;
    p.fields[2] = "oteryn:content.mount.haze".into();
    let mounted = assets.draw_panel(&p, 2, 0, true)?;
    assert!(
        mounted != plain,
        "the verified mount must be composed beneath the rider"
    );
    assert!(assets.draw_panel(&p, 1, 0, true)? != mounted);
    assert!(assets.draw_panel(&p, 2, 300, true)? != mounted);
    p.catalogue
        .as_mut()
        .ok_or("catalogue")?
        .context
        .cosmetics_digest = [0; 32];
    assert_eq!(
        assets.draw_panel(&p, 2, 0, true).err().as_deref(),
        Some("Mount artwork needs updating")
    );
    p.catalogue
        .as_mut()
        .ok_or("catalogue")?
        .context
        .cosmetics_digest = digest;
    p.fields[2] = "horse".into();
    assert_eq!(
        assets.draw_panel(&p, 2, 0, true).err().as_deref(),
        Some("Mount artwork unavailable")
    );
    p.fields[2] = "not-owned".into();
    assert_eq!(
        assets.draw_panel(&p, 2, 0, true).err().as_deref(),
        Some("Choose an owned mount")
    );
    Ok(())
}

#[test]
fn outfit_escape_waits_for_topmost_modal_then_closes() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .insert_non_send(HostOwner::new(None)?)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    let (link, _, outbox) = crate::play::play_channel();
    let mut p = panel();
    p.open = true;
    outbox.bevy_outfit_test_panel(p);
    app.world_mut().non_send_mut::<HostOwner>().play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    app.init_resource::<ButtonInput<KeyCode>>();
    install(&mut app);
    app.update();
    let top = app
        .world_mut()
        .spawn((GameModal, Node::default(), GlobalZIndex(999)))
        .id();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .open
    );
    app.world_mut().entity_mut(top).despawn();
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .open
    );
    Ok(())
}

#[test]
fn outfit_cancel_and_escape_restore_confirmed_selection() -> Result<(), Box<dyn std::error::Error>>
{
    for escape in [false, true] {
        let mut p = panel();
        p.open = true;
        p.confirmed = Some(oteryn_client_runtime::appearance::Selected {
            selection: oteryn_client_runtime::appearance::Selection {
                outfit_key: "knight".into(),
                colours: [0; 4],
                addons: 0,
                mount_key: None,
            },
            revision: 1,
            provenance: "confirmed".into(),
        });
        let expected = p.fields.clone();
        let (link, _, outbox) = crate::play::play_channel();
        outbox.bevy_outfit_test_panel(p);
        let mut owner = HostOwner::new(None)?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            for (field, value) in ["mage", "3", "horse", "1,2,3,4"].iter().enumerate() {
                link.appearance_edit(field, (*value).into());
            }
        }
        if escape {
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::Escape);
            app.update();
        } else {
            let button = app
                .world_mut()
                .query::<(Entity, &Action)>()
                .iter(app.world())
                .find_map(|(entity, action)| matches!(action.kind, Kind::Close).then_some(entity))
                .ok_or("cancel")?;
            app.world_mut().trigger(Activate { entity: button });
        }
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(!link.appearance_panel().open);
        assert_eq!(link.appearance_panel().fields, expected);
        link.appearance_open();
        assert_eq!(link.appearance_panel().fields, expected);
    }
    Ok(())
}

#[test]
fn outfit_search_filters_names_without_changing_draft() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _) = editor_app()?;
    let before = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .appearance_panel();
    let editor = app
        .world_mut()
        .query_filtered::<Entity, With<search::Field>>()
        .single(app.world())?;
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(editor, bevy::input_focus::FocusCause::Navigated);
    app.world_mut()
        .get_mut::<bevy::text::EditableText>(editor)
        .ok_or("search")?
        .editor_mut()
        .set_text(" MaGe ");
    app.update();
    assert!(app.world().get::<search::Field>(editor).is_some());
    assert_eq!(
        app.world()
            .resource::<bevy::input_focus::InputFocus>()
            .get(),
        Some(editor)
    );
    let actions: Vec<_> = app
        .world_mut()
        .query::<&Action>()
        .iter(app.world())
        .filter_map(|a| {
            if let Kind::Outfit(key) = &a.kind {
                Some(key.clone())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(actions, ["mage"]);
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .fields,
        before.fields
    );
    Ok(())
}
#[test]
fn actor_motion_outfit_toggle_sends_mount_action_independently_of_selection()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
        actor_motion::ActorMotion,
    };
    let (link, mut receiver, outbox) = crate::play::play_channel();
    let actor = WorldSpatialEntity {
        motion: Some(ActorMotion::default()),
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    outbox.bevy_mount_test_actor(actor);
    send(&link, &Kind::Riding);
    let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("mount command".into());
    };
    assert_eq!(
        (command.capability, command.kind, command.payload),
        (502, 6242, vec![8, 1])
    );
    assert!(link.appearance_panel().confirmed.is_none());
    send(&link, &Kind::Riding);
    assert!(
        receiver.try_recv().is_err(),
        "only one pending mount action"
    );
    // Reinitializing after a session handoff cancels the pending action.
    outbox.bevy_mount_test_actor(WorldSpatialEntity {
        motion: Some(ActorMotion {
            mount_look_type: 139,
            ..ActorMotion::default()
        }),
        ..actor
    });
    send(&link, &Kind::Riding);
    let crate::combat_input::PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("dismount command".into());
    };
    assert_eq!(command.payload, [8, 0]);
    Ok(())
}

#[path = "gallery_tests.rs"]
mod gallery_tests;

#[test]
fn native_refusal_empty_appearance_receipt_reaches_outfit_ok()
-> std::result::Result<(), crate::bevy_shell::game_ui::refusal_tests::Error> {
    use super::super::refusal_tests::{Error, PLAYER, play, player_spatial, run, wait_for};
    use oteryn_client_runtime::appearance as wire;
    use oteryn_session::CommandStatus;
    run(|| {
        oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
            let (link, commands, outbox) = crate::play::play_channel();
            let mut catalogue = panel().catalogue.ok_or("catalogue")?;
            catalogue.context.content_generation = [17; 32];
            let snapshot = wire::Snapshot {
                catalogue: catalogue.clone(),
                bindings: vec![wire::Binding {
                    context: catalogue.context,
                    appearance_ref: 1,
                    entity: PLAYER,
                    root_revision: 1,
                    condition_revision: 1,
                    owner_time_us: 1,
                    look: wire::Look::EmptyOutfit,
                    selection_revision: None,
                    forge_stacks: None,
                }],
                high_water: 1,
            }
            .encode()
            .map_err(|error| format!("{error:?}"))?;
            let request = wire::Change {
                context: catalogue.context,
                expected_root_revision: catalogue.root_revision,
                prior: None,
                selection: wire::Selection {
                    outfit_key: "knight".into(),
                    colours: [0; 4],
                    addons: 0,
                    mount_key: None,
                },
                content_revision: "revision".into(),
            }
            .encode()
            .map_err(|error| format!("{error:?}"))?;
            let spatial = player_spatial(false)?;
            let peer = play(
                commands,
                outbox,
                &[6, 25],
                Some((2, &spatial)),
                &[(21, 1, &snapshot)],
                vec![(25, request, CommandStatus::Rejected, vec![])],
            )
            .await?;
            wait_for(|| link.appearance_panel().catalogue.is_some()).await?;
            link.appearance_open();
            link.appearance_edit(4, "revision".into());
            send(&link, &Kind::Ok);
            wait_for(|| !link.appearance_panel().pending).await?;
            let _transport = peer.await??;
            let after = link.appearance_panel();
            assert!(after.selected);
            assert_eq!(after.feedback, "The server refused the appearance request");
            assert_eq!(after.catalogue, Some(catalogue));
            Ok::<(), Error>(())
        })?
    })
}

#[test]
fn palette_tabs_route_swatches_to_selected_part_only() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _outbox) = editor_app()?;
    let tab = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(id, action)| matches!(action.kind, Kind::ColourPart(2)).then_some(id))
        .ok_or("secondary colour tab")?;
    app.world_mut().trigger(Activate { entity: tab });
    app.update();
    let cells: Vec<_> = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .filter_map(|(id, action)| match &action.kind {
            Kind::Colour(part, index) => Some((id, *part, *index)),
            _ => None,
        })
        .collect();
    assert_eq!(cells.len(), 133);
    assert!(cells.iter().all(|(_, part, _)| *part == 2));
    let cell = cells
        .iter()
        .find(|(_, _, index)| *index == 132)
        .ok_or("last colour")?
        .0;
    app.world_mut().trigger(Activate { entity: cell });
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .fields[3],
        "0,0,132,0"
    );
    Ok(())
}

#[test]
fn catalogue_labels_do_not_change_server_keys() -> Result<(), Box<dyn std::error::Error>> {
    let mut p = panel();
    let key = "oteryn:content.outfit.citizen_outfits";
    let mount = "oteryn:content.mount.night_horse";
    let catalogue = p.catalogue.as_mut().ok_or("fixture")?;
    catalogue.outfits[0].key = key.into();
    catalogue.mounts.push(mount.into());
    assert_eq!(appearance_name(key), caption("Citizen"));
    assert_eq!(
        appearance_name("oteryn:outfit.barbarian"),
        caption("Barbarian")
    );
    assert_eq!(appearance_name(mount), "Night Horse");
    assert_eq!(appearance_name("catalogue familiar"), "catalogue familiar");
    assert!(search::matches(mount, "night horse"));
    assert!(search::matches(key, caption("Citizen")));
    assert!(edit(&mut p, &Kind::Outfit(key.into())));
    assert!(edit(&mut p, &Kind::Mount(mount.into())));
    assert_eq!(p.fields[0], key);
    assert_eq!(p.fields[2], mount);
    Ok(())
}

#[test]
fn citizen_variants_keep_separate_choices_and_consistent_preview_labels()
-> Result<(), Box<dyn std::error::Error>> {
    let mut p = panel();
    let keys = [
        "oteryn:content.outfit.citizen_outfits",
        "oteryn:outfit.citizen",
    ];
    for (outfit, key) in p
        .catalogue
        .as_mut()
        .ok_or("catalogue")?
        .outfits
        .iter_mut()
        .zip(keys)
    {
        outfit.key = key.to_owned();
    }
    for (index, key) in keys.iter().enumerate() {
        assert!(edit(&mut p, &Kind::Outfit(key.to_string())));
        assert_eq!(p.fields[0], *key);
        let labels = outfit_labels(&p);
        assert_eq!(labels.len(), 2);
        assert_eq!(
            labels[p.fields[0].as_str()],
            format!("{} ({})", caption("Citizen"), index + 1)
        );
    }
    Ok(())
}

#[test]
fn mount_tab_exposes_mounts_without_changing_draft() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _outbox) = editor_app()?;
    for mounts in [true, false] {
        let tab = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(id, action)| {
                matches!(action.kind,Kind::MountTab(value) if value == mounts).then_some(id)
            })
            .ok_or("missing tab")?;
        app.world_mut().trigger(Activate { entity: tab });
        app.update();
        let mut actions = app.world_mut().query::<&Action>();
        assert_eq!(
            actions
                .iter(app.world())
                .any(|a| matches!(&a.kind,Kind::Mount(key) if key=="horse")),
            mounts
        );
        assert_eq!(
            actions
                .iter(app.world())
                .any(|a| matches!(&a.kind,Kind::Outfit(key) if key=="knight")),
            !mounts
        );
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .appearance_panel()
                .fields,
            panel().fields
        );
    }
    Ok(())
}

#[test]
fn outfit_window_matches_panel_dimensions_and_bars_are_local()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _outbox) = editor_app()?;
    let world = app.world_mut();
    for (name, width, height) in [
        ("Preview", 469., 220.),
        ("Configure", 130., 263.),
        ("Change Appearance", 335., 263.),
        ("Filter", 230., 50.),
        ("outfit.preview", 335., 189.),
    ] {
        let (_, node) = world
            .query::<(&Name, &Node)>()
            .iter(world)
            .find(|(n, _)| n.as_str() == name)
            .ok_or("missing outfit panel")?;
        assert_eq!((node.width, node.height), (px(width), px(height)));
    }
    let entity = world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(id, a)| matches!(a.kind, Kind::Bars).then_some(id))
        .ok_or("bars checkbox")?;
    world.trigger(Activate { entity });
    app.update();
    assert!(app.world().resource::<State>().show_bars);
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .appearance_panel()
            .fields,
        panel().fields
    );
    Ok(())
}
