//! What a condition slot draws: a strip cell or a glyph, never its caption.
use super::*;
use crate::bevy_shell::{
    game_ui::art::{ArtFallback, ArtSlot},
    ui::OptionalArt,
};
use bevy::render::render_resource::Extent3d;
use oteryn_client_runtime::boss_encounter::Taints;
use oteryn_session::{ActorCombatState, FightModes};
use std::{collections::HashSet, path::Path};

const STRIP: &str = "images/game/states/player-state-flags.png";

/// The game HUD with the projection of its art slots, as `hud_panes` installs it.
fn app() -> super::super::super::tests::AppResult {
    let (mut app, commands, outbox) = super::super::super::tests::unstarted_app(true, None)?;
    crate::bevy_shell::game_ui::art::install(&mut app);
    app.update();
    Ok((app, commands, outbox))
}
fn packaged() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets")
}
fn side(cell: u8) -> Rect {
    let x = f32::from(cell) * 9.;
    Rect::new(x, 0., x + 9., 9.)
}
fn taints(app: &App, soul_war: u8, rotten_blood: u8, rotten_blood_final: bool) -> TestResult {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_taints_fixture(Taints {
            soul_war,
            rotten_blood,
            rotten_blood_flags: 0,
            rotten_blood_final,
        });
    Ok(())
}
/// Every drawn condition of the row called `name`, asserting that no caption shows.
fn pictures(app: &mut App, name: &str) -> Result<Vec<(String, ImageNode)>, &'static str> {
    let world = app.world_mut();
    let row = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, row)| (row.as_str() == name).then_some(entity))
        .ok_or("condition row")?;
    let mut out = Vec::new();
    for icon in world.get::<Children>(row).into_iter().flatten() {
        let key = world.get::<Name>(*icon).ok_or("condition key")?.to_string();
        let slot = world
            .get::<Children>(*icon)
            .into_iter()
            .flatten()
            .find(|child| world.get::<ArtSlot>(**child).is_some())
            .ok_or("condition slot")?;
        for caption in world.get::<Children>(*slot).into_iter().flatten() {
            if world.get::<ArtFallback>(*caption).is_some() {
                let node = world.get::<Node>(*caption).ok_or("caption node")?;
                assert_eq!(node.display, Display::None, "{key} shows cut text");
            }
        }
        let image = world.get::<ImageNode>(*slot).ok_or("condition picture")?;
        assert_eq!(image.color, Color::WHITE, "{key} draws nothing");
        out.push((key, image.clone()));
    }
    Ok(out)
}
/// The pixels of a picture's cell.
fn pixels(app: &App, node: &ImageNode) -> Result<Vec<[u8; 4]>, &'static str> {
    let image = app
        .world()
        .resource::<Assets<Image>>()
        .get(&node.image)
        .ok_or("picture is not loaded")?;
    let left = node.rect.map_or(0, |rect| rect.min.x as usize);
    let width = image.width() as usize;
    let data = image.data.as_deref().ok_or("picture pixels")?;
    let (all, _) = data.as_chunks::<4>();
    let mut out = Vec::new();
    for row in all.chunks(width) {
        out.extend_from_slice(row.get(left..left + 9).ok_or("cell outside the picture")?);
    }
    Ok(out)
}

#[test]
fn every_condition_shows_a_picture_without_installed_files() -> TestResult {
    let (mut app, _commands, outbox) = app()?;
    app.insert_resource(OptionalArt::default());
    let all: Vec<(u8, u8)> = (1..=27).map(|id| (id, 0)).collect();
    let mut expected: Vec<String> = all.iter().map(|(id, _)| icon_key(*id).into()).collect();
    expected.extend(
        [
            "In Fight",
            "Resting Area",
            "Hungry",
            "Soul War",
            "Rotten Blood",
            "Battle Instinct",
            "a timer of a newer server",
        ]
        .map(String::from),
    );
    let mut timers = vec!["a timer of a newer server".to_owned()];
    for (key, ..) in super::super::TIMER_LABELS.iter() {
        expected.push((*key).into());
        timers.push((*key).into());
    }
    outbox.battle_publish(
        Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: true,
        }),
        Some(7),
        &[],
    );
    taints(&app, 3, 2, false)?;
    publish(
        &app,
        conditions(&all),
        RestStatusPanel {
            selected: true,
            snapshot: Some(RestStatus {
                inside_resting_area: true,
                food_remaining_ms: 0,
                ..default()
            }),
            ..default()
        },
        BattleInstinctStatusPanel {
            selected: true,
            snapshot: Some(BattleInstinctStatus {
                active: true,
                melee: 4,
                shielding: 24,
            }),
            ..default()
        },
        MechanicsStatusPanel {
            selected: true,
            snapshot: Some(MechanicsStatus {
                observed_unix_ms: 100,
                dust: 0,
                dust_limit: 100,
                deaths: vec![],
                members: vec![],
                timers: timers
                    .into_iter()
                    .map(|key| EffectTimer {
                        key,
                        remaining_ms: 1000,
                        online_only: true,
                    })
                    .collect(),
            }),
            ..default()
        },
    )?;
    app.update();
    expected.sort();
    let cells = [
        ("Poison", 0),
        ("Burning", 1),
        ("Energy", 2),
        ("Drunk", 3),
        ("Paralysed", 5),
        ("Haste", 6),
        ("In Fight", 7),
        ("Drowning", 8),
        ("Freezing", 9),
        ("Dazzled", 10),
        ("Cursed", 11),
        ("Bleeding", 15),
        ("Intense Hex", 17),
        ("Rooted", 19),
        ("Feared", 20),
        ("Soul War", 23),
        ("Mana Shield", 26),
        ("Agony", 27),
        ("Powerless", 28),
        ("Hungry", 31),
        ("Rotten Blood", 33),
    ];
    for row in ["Status icons", "HUD condition icons"] {
        let shown = pictures(&mut app, row)?;
        let mut keys: Vec<_> = shown.iter().map(|(key, _)| key.clone()).collect();
        keys.sort();
        assert_eq!(keys, expected, "{row}");
        let mut distinct = HashSet::new();
        for (key, node) in &shown {
            let cell = cells.iter().find(|(name, _)| name == key);
            assert_eq!(node.rect, cell.map(|(_, cell)| side(*cell)), "{key}");
            let pixels = pixels(&app, node)?;
            assert_eq!(pixels.len(), 81, "{key}");
            assert!(
                pixels.iter().filter(|pixel| pixel[3] != 0).count() >= 14,
                "{key} is empty"
            );
            assert!(
                distinct.insert(pixels),
                "{key} looks like another condition"
            );
        }
    }
    Ok(())
}

#[test]
fn taints_show_the_strip_cell_of_their_level() -> TestResult {
    let (mut app, _commands, _outbox) = app()?;
    let soul = (1..=5).map(|level| (level, 0, false, 20 + level));
    let rotten = (1..=4).map(|level| (0, level, false, 31 + level));
    let last = (0..=4).map(|level| (0, level, true, 36 + level));
    for (soul_war, rotten_blood, final_taint, cell) in soul.chain(rotten).chain(last) {
        taints(&app, soul_war, rotten_blood, final_taint)?;
        app.update();
        let shown = pictures(&mut app, "Status icons")?;
        let rects: Vec<_> = shown.iter().map(|(_, node)| node.rect).collect();
        assert_eq!(rects, [Some(side(cell))]);
    }
    Ok(())
}

fn image(width: u32, height: u32) -> Image {
    let mut image = Image::default();
    image.resize(Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    });
    image
}

#[test]
fn the_installed_strip_replaces_the_built_in_one_when_it_fits() -> TestResult {
    let (mut app, _commands, _outbox) = app()?;
    app.insert_resource(OptionalArt::scan(&packaged()));
    publish(&app, conditions(&[(1, 0)]), default(), default(), default())?;
    app.update();
    let file = app
        .world()
        .resource::<AssetServer>()
        .get_handle::<Image>(STRIP)
        .ok_or("the installed strip was not requested")?;
    for (width, installed) in [(9, false), (369, true)] {
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(file.id(), image(width, 9))?;
        app.update();
        let shown = pictures(&mut app, "Status icons")?;
        let (_, node) = shown.first().ok_or("poison")?;
        assert_eq!(node.image.id() == file.id(), installed, "{width} px");
        assert_eq!(node.rect, Some(side(0)));
    }
    Ok(())
}

#[test]
fn a_picture_under_the_slot_key_wins_over_the_strip() -> TestResult {
    let dir = tempfile::tempdir()?;
    let sidebar = dir.path().join("images/game/sidebar");
    std::fs::create_dir_all(&sidebar)?;
    std::fs::write(sidebar.join("player-state-flags-0.png"), b"")?;
    let (mut app, _commands, _outbox) = app()?;
    app.insert_resource(OptionalArt::scan(dir.path()));
    publish(&app, conditions(&[(1, 0)]), default(), default(), default())?;
    app.update();
    let file = app
        .world()
        .resource::<AssetServer>()
        .get_handle::<Image>("images/game/sidebar/player-state-flags-0.png")
        .ok_or("the slot's own picture was not requested")?;
    app.world_mut()
        .resource_mut::<Assets<Image>>()
        .insert(file.id(), image(9, 9))?;
    app.update();
    let shown = pictures(&mut app, "Status icons")?;
    let (_, node) = shown.first().ok_or("poison")?;
    assert_eq!((node.image.id(), node.rect), (file.id(), None));
    Ok(())
}

#[test]
fn the_condition_strip_is_packaged_and_installed() -> TestResult {
    let png = std::fs::read(packaged().join(STRIP))?;
    assert_eq!(png.get(..8), Some(&b"\x89PNG\r\n\x1a\n"[..]));
    let size = [369_u32.to_be_bytes(), 9_u32.to_be_bytes()].concat();
    assert_eq!(png.get(16..24), Some(size.as_slice()));
    let script = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/installer/oteryn-client.iss"
    ));
    let file = format!(
        r#"#define UiAsset7 "ui-assets\{}""#,
        STRIP.replace('/', "\\")
    );
    assert!(script.contains(&file));
    assert!(script.contains(r"{#PayloadDir}\{#UiAsset7}"));
    // The staging and the validation loop both reach the last file.
    assert_eq!(script.matches("for I := 0 to 7 do").count(), 2);
    Ok(())
}
