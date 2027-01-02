//! The Gem Atelier and the Fragment Workshop tell what each gem and mod gives at its grade, in
//! the names of the items in the backpack.
use super::*;
use crate::bevy_shell::{
    local_art::{Art, tests::write},
    ui::Skins,
};
use bevy::ecs::system::RunSystemOnce;
use oteryn_client_runtime::gem_presentation as gem_wire;

/// A monk's gem with Fire Resistance at grade III, and a vessel that holds it.
fn monk() -> Result<WheelPanel, Box<dyn std::error::Error>> {
    let mut p = model();
    p.vessels[1] = Some([1; 16]);
    p.confirmed_wheel.as_mut().ok_or("wheel")?.vessels = Some(p.vessels);
    p.diagram.reply.as_mut().ok_or("diagram")?.request.vessels = p.vessels;
    let atelier = p.confirmed_atelier.as_mut().ok_or("atelier")?;
    atelier.gems = vec![
        atelier::GemView {
            domain: 1,
            vessel: true,
            ..loose_gem(1, vec![9])
        },
        loose_gem(2, vec![9]),
    ];
    atelier.grades = vec![atelier::GradeView {
        kind: 0,
        mod_id: 9,
        grade: 2,
    }];
    p.gems.reply = Some(gem_wire::Reply {
        request: gem_wire::Request {
            nonce: 4,
            revision: 3,
        },
        catalogue: "fixture".into(),
        vocation: "monk".into(),
        grades_current: true,
        qualified_gems: vec![[1; 16]],
        modifiers: vec![gem_wire::Modifier {
            kind: 0,
            id: 9,
            name: "Fire Resistance".into(),
            effects: vec![gem_wire::Effect {
                name: "Fire Resistance".into(),
                target: String::new(),
                unit: 0,
                values: [1000, 1500, 2500, 4000],
            }],
        }],
    });
    Ok(p)
}
fn write_in(app: &mut App, text: &str) -> TestResult {
    let world = app.world_mut();
    world
        .query::<&mut bevy::text::EditableText>()
        .single_mut(world)?
        .editor_mut()
        .set_text(text);
    app.update();
    app.update();
    Ok(())
}
/// The colour of the line that reads so.
fn colour(app: &mut App, line: &str) -> Result<Color, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(&Text, &TextColor)>()
        .iter(app.world())
        .find_map(|(text, color)| (text.0 == line).then_some(color.0))
        .ok_or_else(|| line.to_owned().into())
}

#[test]
fn a_gem_has_the_name_of_its_item_and_the_gems_are_counted() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(monk()?)?;
    open_tab(&mut app, GEMS);
    for text in [
        "Lesser Spiritualist Gem",
        "Greater Spiritualist Gem (x ",
        "Page 1 / 1 (2 Gems)",
    ] {
        assert!(says(&mut app, text), "{text}");
    }
    assert!(!texts(&mut app).iter().any(|text| text == "Lesser Gem"));
    // The value the player reads at grade III is found, the one of grade I is not.
    write_in(&mut app, "2.5%")?;
    assert!(says(&mut app, "(2 Gems)"));
    write_in(&mut app, "+1%")?;
    assert!(says(&mut app, "Page 1 / 1 (0 Gems)"));
    assert!(says(&mut app, "There are no gems that match your filters."));
    Ok(())
}

#[test]
fn the_workshop_counts_its_mods_and_lights_every_reached_grade() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(monk()?)?;
    open_tab(&mut app, WORKSHOP);
    assert!(says(&mut app, "(1 Mods)"));
    let reached = colour(&mut app, "Grade III")?;
    assert_eq!(colour(&mut app, "Grade I")?, reached);
    assert_eq!(colour(&mut app, "Grade II")?, reached);
    assert_ne!(colour(&mut app, "Grade IV")?, reached);
    write_in(&mut app, "2.5%")?;
    assert!(says(&mut app, "(1 Mods)"));
    write_in(&mut app, "+1%")?;
    assert!(says(&mut app, "(0 Mods)"));
    // The cross beside the field shows all mods again.
    let world = app.world_mut();
    let cross = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "Clear the search").then_some(entity))
        .ok_or("the cross of the search")?;
    world.trigger(bevy::ui_widgets::Activate { entity: cross });
    app.update();
    app.update();
    app.update();
    assert!(says(&mut app, "(1 Mods)"));
    Ok(())
}

#[test]
fn a_mod_lies_on_the_colour_of_its_grade() -> TestResult {
    const MODS: Art = Art::new("images/skillwheel/icons-skillwheel-basicmods.png", 1470, 30);
    const GRADES: Art = Art::new("images/skillwheel/backdrop_modgrades.png", 450, 50);
    let folder = tempfile::tempdir()?;
    for art in [MODS, GRADES] {
        write(folder.path(), art)?;
    }
    let (mut app, _commands, _outbox) = fixture_with_art(model(), None, Some(folder.path()))?;
    let icon = art::modifier((0, 9)).ok_or("the picture of the mod")?;
    app.world_mut()
        .run_system_once(move |mut commands: Commands, skins: Res<Skins>| {
            let holder = commands.spawn(Node::default()).id();
            art::graded(&mut commands, &skins, holder, icon, 2);
        })
        .map_err(|error| error.to_string())?;
    app.update();
    let drawn: Vec<Rect> = app
        .world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .filter_map(|image| image.rect)
        .collect();
    for rect in [
        Rect::new(100., 0., 150., 50.),
        Rect::new(270., 0., 300., 30.),
    ] {
        assert!(drawn.contains(&rect), "{rect:?} of {drawn:?}");
    }
    Ok(())
}

#[test]
fn the_cells_tell_the_values_and_where_the_mods_are() -> TestResult {
    use crate::bevy_shell::click_harness::{SIZES, scenario};
    scenario(|| {
        let mut played = batch26_workshop::three_gems(SIZES[1])?;
        played.open("wheel")?;
        played.press("Gem Atelier")?;
        let hovers = |app: &mut App, parts: &[&str]| {
            app.world_mut()
                .query::<&parts::HoverText>()
                .iter(app.world())
                .any(|hint| parts.iter().all(|part| hint.0.contains(part)))
        };
        played.wait("the values of the third gem", |app| {
            hovers(
                app,
                &["Capacity (I)\n+1 Bonus", "Gift of Life (I)\n+1 Bonus"],
            )
        })?;
        played.press("Fragment Workshop")?;
        played.wait("the count of a mod", |app| {
            hovers(
                app,
                &[
                    "Capacity (I)\n+1 Bonus",
                    "This mod can be found 3 time(s) on your gems.",
                ],
            )
        })?;
        Ok(())
    })
}

#[test]
fn an_empty_preset_field_says_what_it_takes() -> TestResult {
    let (mut app, _commands, _outbox) = fixture(model())?;
    activate_kind(&mut app, Kind::Information(false))?;
    activate_kind(&mut app, Kind::Preset(presets::Action::New))?;
    app.update();
    let seen = |app: &mut App| -> Vec<(String, Visibility)> {
        let world = app.world_mut();
        world
            .query::<(&presets::Example, &Visibility, &Children)>()
            .iter(world)
            .filter_map(|(_, seen, children)| {
                let text = children.iter().find_map(|child| world.get::<Text>(child))?;
                Some((text.0.clone(), *seen))
            })
            .collect()
    };
    let name = "Enter a unique name".to_owned();
    assert!(seen(&mut app).contains(&(name.clone(), Visibility::Inherited)));
    assert!(says(
        &mut app,
        "Enter copied export code or URL of the planner"
    ));
    let world = app.world_mut();
    let field = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, found)| (found.as_str() == "Preset name").then_some(entity))
        .ok_or("name field")?;
    world
        .get_mut::<bevy::text::EditableText>(field)
        .ok_or("editor")?
        .editor_mut()
        .set_text("Hunt");
    app.update();
    assert!(seen(&mut app).contains(&(name, Visibility::Hidden)));
    Ok(())
}
