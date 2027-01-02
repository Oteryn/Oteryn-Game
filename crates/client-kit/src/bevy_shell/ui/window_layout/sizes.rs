//! The window sizes of the section `sizes` of `ui.json`: the initial size (no height follows the content) and
//! the minimum at 100%. It is compiled in; a `live-ui` build also follows its edits.
use super::Geometry;
#[cfg(any(test, feature = "live-ui"))]
use super::WindowLayouts;
use crate::bevy_shell::ui::one_file::Section;
use bevy::prelude::*;
use std::{collections::BTreeMap, sync::LazyLock};

pub type Sizes = Vec<(&'static str, Geometry)>;

/// Ordered by window id.
pub static WINDOWS: LazyLock<Sizes> = LazyLock::new(|| {
    read(Section::Sizes.compiled())
        .map(|sizes| sizes.into_iter().collect())
        .unwrap_or_default()
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    width: f32,
    #[serde(default)]
    height: Option<f32>,
    min: [f32; 2],
}

impl Entry {
    fn geometry(self) -> Option<Geometry> {
        let min = Vec2::from_array(self.min);
        let size = Vec2::new(self.width, self.height.unwrap_or(min.y));
        (min.cmpge(Vec2::ONE).all()
            && size.cmpge(min).all()
            && size.cmple(Vec2::splat(4096.)).all())
        .then_some(Geometry {
            width: self.width,
            height: self.height,
            min,
        })
    }
}

fn read(raw: &str) -> Result<BTreeMap<&str, Geometry>, String> {
    let entries: BTreeMap<&str, Entry> =
        serde_json::from_str(raw).map_err(|error| error.to_string())?;
    entries
        .into_iter()
        .map(|(id, entry)| {
            entry
                .geometry()
                .map(|geometry| (id, geometry))
                .ok_or_else(|| format!("{id}: sizes are 1 to 4096 and at least the minimum"))
        })
        .collect()
}

/// An edited section. A window that it leaves out keeps its compiled size.
#[cfg(any(test, feature = "live-ui"))]
pub fn parse(raw: &str) -> Result<Sizes, String> {
    let mut sizes = WINDOWS.clone();
    for (id, geometry) in read(raw)? {
        let entry = sizes
            .iter_mut()
            .find(|(known, _)| *known == id)
            .ok_or_else(|| format!("{id}: no such window"))?;
        entry.1 = geometry;
    }
    Ok(sizes)
}

/// Moves the windows with a size of `from` to the one of `to`. A size that the player changed
/// stays, above the new minimum. Returns whether anything changed.
#[cfg(any(test, feature = "live-ui"))]
pub fn follow(
    layouts: &mut WindowLayouts,
    from: &[(&'static str, Geometry)],
    to: &[(&'static str, Geometry)],
) -> bool {
    let mut changed = false;
    for ((id, old), (_, new)) in from.iter().zip(to) {
        if old == new {
            continue;
        }
        let Some(layout) = layouts.0.get_mut(*id) else {
            continue;
        };
        if layout.geometry != *old {
            continue;
        }
        let untouched = layout.untouched();
        layout.geometry = *new;
        layout.size = if untouched {
            layout.initial_size()
        } else {
            layout.size.map(|size| size.max(layout.min()))
        };
        changed = true;
    }
    changed
}

#[cfg(feature = "live-ui")]
pub(super) fn watch(app: &mut App) {
    use crate::bevy_shell::ui::live_file;
    live_file::watch(
        app,
        "live-window-sizes",
        live_file::source(Section::Sizes),
        parse,
    );
    app.add_systems(
        PreUpdate,
        receive
            .after(super::load_layouts)
            .run_if(resource_exists::<live_file::Inbox<Sizes>>),
    );
}

/// The edited sizes also go into the baseline of the saved layout: they are not a choice of the
/// player, so they are never written to the player's file.
#[cfg(feature = "live-ui")]
fn receive(
    inbox: Res<crate::bevy_shell::ui::live_file::Inbox<Sizes>>,
    mut current: Local<Option<Sizes>>,
    mut layouts: ResMut<WindowLayouts>,
    mut saved: ResMut<super::SavedBaseline>,
) {
    let next = inbox.take();
    // Loading and resetting the saved layout start from the compiled sizes again.
    if next.is_none() && !saved.is_changed() {
        return;
    }
    let before = current.take().unwrap_or_else(|| WINDOWS.clone());
    let sizes = next.unwrap_or_else(|| before.clone());
    let apply = |layouts: &mut WindowLayouts| {
        let moved = follow(layouts, &before, &sizes);
        follow(layouts, &WINDOWS, &sizes) || moved
    };
    let mut edited = layouts.clone();
    if apply(&mut edited) {
        *layouts = edited;
    }
    if let Some(baseline) = saved.bypass_change_detection().layouts.as_mut() {
        apply(baseline);
    }
    *current = Some(sizes);
}

#[cfg(test)]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn the_compiled_file_has_every_window_at_its_former_size() {
        let size = |id: &str| {
            WINDOWS
                .iter()
                .find(|(known, _)| *known == id)
                .map(|(_, geometry)| (geometry.width, geometry.height, geometry.min.to_array()))
        };
        for (id, width, height, min) in [
            ("chat", 640., Some(200.), [320., 120.]),
            ("cyclopedia", 700., Some(538.), [700., 538.]),
            ("depot", 640., None, [450., 300.]),
            ("forge", 500., None, [500., 300.]),
            ("highscores", 700., Some(566.), [698., 430.]),
            ("imbuing", 740., None, [530., 300.]),
            ("item_details", 482., None, [340., 300.]),
            ("journal", 785., Some(637.), [550., 430.]),
            ("locker_search", 620., Some(420.), [430., 300.]),
            ("market", 1000., Some(645.), [800., 480.]),
            ("minimap", 176., None, [176., 130.]),
            ("module.analytics_selector", 176., None, [176., 38.]),
            ("module.battle_list", 176., None, [176., 38.]),
            ("module.battle_list.3", 176., None, [176., 38.]),
            ("module.container.corpse", 176., None, [176., 56.]),
            ("module.containers", 176., None, [176., 38.]),
            ("module.skills", 176., None, [176., 38.]),
            ("module.vip", 176., None, [176., 38.]),
            ("npc", 597., None, [397., 394.]),
            ("options", 685., Some(534.), [560., 420.]),
            ("outfit", 735., Some(575.), [717., 360.]),
            ("prey", 698., Some(563.), [600., 300.]),
            ("proficiency", 1000., Some(572.), [700., 420.]),
            ("quick_loot", 700., Some(425.), [490., 300.]),
            ("reward_calendar", 920., Some(570.), [920., 320.]),
            ("reward_wall", 832., Some(331.), [530., 300.]),
            ("satellite_map", 500., None, [350., 300.]),
            ("selection", 745., None, [560., 300.]),
            ("stash", 789., Some(570.), [430., 300.]),
            ("store", 780., Some(537.), [660., 430.]),
            ("store_inbox", 620., None, [430., 300.]),
            ("task_board", 1000., Some(632.), [460., 300.]),
            ("team_finder", 753., Some(543.), [500., 300.]),
            ("wheel", 1000., Some(645.), [550., 300.]),
        ] {
            assert_eq!(size(id), Some((width, height, min)), "{id}");
        }
        for view in 0..16 {
            let id = format!("module.container.{view}");
            assert_eq!(size(&id), Some((176., None, [176., 56.])), "{id}");
        }
        assert_eq!(WINDOWS.len(), 33 + 16 + 3 + 3);
    }

    #[test]
    fn an_unknown_window_or_an_impossible_size_is_refused() {
        for raw in [
            "not json",
            r#"{"missing":{"width":100,"min":[10,10]}}"#,
            r#"{"market":{"width":100,"height":645,"min":[800,480]}}"#,
            r#"{"market":{"width":9000,"height":645,"min":[800,480]}}"#,
            r#"{"market":{"width":1000,"height":645,"min":[0,480]}}"#,
            r#"{"market":{"width":1000,"script":1,"min":[800,480]}}"#,
        ] {
            assert!(parse(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn an_edit_moves_untouched_windows_and_keeps_the_players_size() -> TestResult {
        let edited = parse(
            r#"{"market":{"width":900,"height":600,"min":[850,500]},
                "options":{"width":700,"height":540,"min":[560,420]}}"#,
        )?;
        let screen = Vec2::new(1920., 1080.);
        let mut layouts = WindowLayouts::default();
        layouts
            .0
            .get_mut("options")
            .ok_or("options")?
            .set_zoom(1.5, screen);
        let mut player = layouts.clone();
        player
            .0
            .get_mut("market")
            .ok_or("market")?
            .resize(Vec2::new(810., 700.), screen);
        assert!(follow(&mut layouts, &WINDOWS, &edited));
        assert!(!follow(&mut layouts, &WINDOWS, &edited));
        assert_eq!(layouts.0["market"].size, Some(Vec2::new(900., 600.)));
        assert_eq!(layouts.0["options"].size, Some(Vec2::new(1050., 810.)));
        assert!(follow(&mut player, &WINDOWS, &edited));
        assert_eq!(player.0["market"].size, Some(Vec2::new(850., 700.)));
        Ok(())
    }

    #[test]
    fn only_a_size_the_player_changed_is_saved() -> TestResult {
        let screen = Vec2::new(1920., 1080.);
        let mut layouts = WindowLayouts::default();
        layouts
            .0
            .get_mut("options")
            .ok_or("options")?
            .set_zoom(1.5, screen);
        layouts
            .0
            .get_mut("market")
            .ok_or("market")?
            .resize(Vec2::new(900., 500.), screen);
        let saved = serde_json::to_value(&layouts)?;
        assert!(saved["options"]["size"].is_null());
        assert_eq!(saved["market"]["size"], serde_json::json!([900., 500.]));
        assert_eq!(serde_json::from_value::<WindowLayouts>(saved)?, layouts);
        Ok(())
    }

    #[test]
    fn zooming_in_steps_saves_no_size() -> TestResult {
        let screen = Vec2::new(3840., 2160.);
        let mut layouts = WindowLayouts::default();
        for id in ["market", "prey", "stash", "store"] {
            let layout = layouts.0.get_mut(id).ok_or("window")?;
            for zoom in [1.1, 1.2, 1.3, 1.2, 1.1, 1.2] {
                layout.set_zoom(zoom, screen);
            }
        }
        let saved = serde_json::to_value(&layouts)?;
        for id in ["market", "prey", "stash", "store"] {
            assert!(saved[id]["size"].is_null(), "{id}: {}", saved[id]);
        }
        Ok(())
    }

    #[cfg(feature = "live-ui")]
    #[test]
    fn an_edited_file_resizes_an_open_window_without_changing_the_saved_layout() -> TestResult {
        use crate::bevy_shell::ui::{live_file::Inbox, window_layout as layout};
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<WindowLayouts>()
            .insert_resource(layout::SavedBaseline {
                layouts: Some(WindowLayouts::default()),
                ..default()
            })
            .insert_resource(Inbox::holding(parse(
                r#"{"market":{"width":900,"height":600,"min":[800,480]}}"#,
            )?))
            .add_systems(PreUpdate, receive)
            .add_systems(PostUpdate, layout::project);
        let market = app
            .world_mut()
            .spawn(layout::window("market", Node::default()))
            .id();
        app.update();
        let node = app.world().get::<Node>(market).ok_or("market")?;
        assert_eq!((node.width, node.height), (px(900.), px(600.)));
        assert_eq!(
            app.world()
                .resource::<layout::SavedBaseline>()
                .layouts
                .as_ref(),
            Some(app.world().resource::<WindowLayouts>())
        );
        Ok(())
    }
}
