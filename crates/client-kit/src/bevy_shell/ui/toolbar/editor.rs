//! Development-only live OTUI grid editor. Never evaluates scripts.
mod adjust;
mod catalog;
use super::live::{Layout, parse};
use crate::bevy_shell::ui::Skins;
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui_bevy as source;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Resource)]
pub struct Editor {
    pub path: PathBuf,
    pub original: String,
    pub root: Option<Entity>,
    pub draft: Option<Layout>,
    pub note: &'static str,
    pub history: Vec<(Layout, source::Typography)>,
    pub style: source::Typography,
}
#[derive(Component)]
pub struct Status;
#[derive(Component, Copy, Clone)]
enum Action {
    Size(i16),
    Gap(i16),
    Font(i8),
    Smooth,
    Contrast,
    Reset,
    Undo,
    Save,
    Close,
}

pub fn theme(src: &str) -> source::Typography {
    let mut t = source::Typography::default();
    if let Some(value) = src
        .lines()
        .find_map(|s| s.strip_prefix("// Oteryn typography: "))
    {
        let mut f = value.split_whitespace();
        t.delta = f
            .next()
            .and_then(|v| v.parse::<i8>().ok())
            .unwrap_or(0)
            .clamp(-1, 2);
        t.smooth = f.next() == Some("1");
        t.bright = f.next() == Some("1");
    }
    t
}
fn styled(src: String, t: source::Typography) -> String {
    let clean: String = src
        .split_inclusive('\n')
        .filter(|l| !l.starts_with("// Oteryn typography: "))
        .collect();
    if t == source::Typography::default() {
        return clean;
    }
    format!(
        "// Oteryn typography: {} {} {}\n{}",
        t.delta, t.smooth as u8, t.bright as u8, clean
    )
}
fn rewrite(src: &str, layout: Layout) -> Option<String> {
    parse(src)?;
    let mut result = String::new();
    let mut active = false;
    let mut count = 0;
    for line in src.split_inclusive('\n') {
        if line.trim() == "id: options" {
            active = true
        }
        let trimmed = line.trim_start();
        if active && (trimmed.starts_with("cell-size:") || trimmed.starts_with("cell-spacing:")) {
            let part = line.trim();
            let text = if part.starts_with("cell-size:") {
                format!("cell-size: {0} {0}", layout.cell)
            } else {
                format!("cell-spacing: {}", layout.gap)
            };
            result.push_str(&line.replacen(part, &text, 1));
            count += 1;
            if count == 2 {
                active = false
            }
        } else {
            result.push_str(line)
        }
    }
    (count == 2 && parse(&result) == Some(layout)).then_some(result)
}
fn save(path: &Path, old: &str, new: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("otui.{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let res = (|| {
        file.write_all(new.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if fs::read_to_string(path)? != old {
            return Err(std::io::Error::other("changed"));
        }
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(tmp);
    }
    res
}

/// Follows the look of the configuration file. The in-game editor of `OTERYN_LIVE_SIDEBAR` has a
/// sheet of its own beside the sidebar, unless `OTERYN_UI_DIR` names the one file to edit.
pub fn install(app: &mut App) {
    use crate::bevy_shell::ui::{live_file, one_file::Section};
    let Some(path) = std::env::var_os("OTERYN_LIVE_SIDEBAR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        super::widget_styles::install(app, live_file::source(Section::Look));
        return;
    };
    let look = if live_file::own_folder().is_some() {
        live_file::source(Section::Look)
    } else {
        path.with_file_name("widget-styles.json").into()
    };
    adjust::install(app, look.clone());
    catalog::install(app, path.with_file_name("otui-catalog.json"));
    super::widget_styles::install(app, look);
    let style = theme(&fs::read_to_string(&path).unwrap_or_default());
    app.insert_resource(style)
        .insert_resource(Editor {
            style,
            path,
            original: String::new(),
            root: None,
            draft: None,
            note: "",
            history: Vec::new(),
        })
        .add_systems(PreUpdate, toggle.after(bevy::input::InputSystems))
        .add_systems(Update, refresh);
}
fn close(ed: &mut Editor, c: &mut Commands) {
    if let Some(id) = ed.root.take() {
        c.entity(id).try_despawn();
    }
    ed.style = theme(&ed.original);
    ed.draft = None;
    ed.history.clear();
}
pub fn toggle(
    mut c: Commands,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut ed: ResMut<Editor>,
    skin: Option<Res<Skins>>,
) {
    // F10 with a modifier belongs to the game, for example the notification banners.
    let modified = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::AltLeft,
        KeyCode::AltRight,
        KeyCode::ShiftLeft,
        KeyCode::ShiftRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    if modified || !keys.just_pressed(KeyCode::F10) {
        return;
    }
    keys.reset(KeyCode::F10);
    if ed.root.is_some() {
        close(&mut ed, &mut c);
        return;
    }
    let Some(skin) = skin else { return };
    ed.original = fs::read_to_string(&ed.path).unwrap_or_default();
    ed.style = theme(&ed.original);
    ed.draft = parse(&ed.original);
    ed.note = if ed.draft.is_some() {
        "Podgląd  ·  F10 zamyka bez zapisu"
    } else {
        "Sprawdź plik OTUI i otwórz ponownie"
    };
    let root = c
        .spawn((
            Name::new("Live OTUI"),
            GlobalZIndex(30000),
            Node {
                position_type: PositionType::Absolute,
                top: px(65.),
                left: px(32.),
                width: px(322.),
                padding: UiRect::all(px(14.)),
                border: UiRect::all(px(1.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(10.),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(48, 48, 48)),
            BorderColor::all(Color::srgb_u8(159, 133, 84)),
            bevy::ui::FocusPolicy::Block,
        ))
        .id();
    ed.root = Some(root);
    c.spawn((
        ChildOf(root),
        source::text(
            "OTERYN    /    EDYTOR UI     F10",
            source::font(skin.font.clone(), true),
        ),
    ))
    .insert(TextColor(Color::srgb_u8(242, 200, 125)));
    c.spawn((
        ChildOf(root),
        Status,
        source::text("", source::font(skin.font.clone(), false)),
    ));
    catalog::spawn(&mut c, root, &skin);
    adjust::spawn(&mut c, root, &skin);
    for row in [
        [
            ("Ikony  -", Action::Size(-1)),
            ("Ikony  +", Action::Size(1)),
        ],
        [
            ("Odstęp  -", Action::Gap(-1)),
            ("Odstęp  +", Action::Gap(1)),
        ],
        [("Tekst -", Action::Font(-1)), ("Tekst +", Action::Font(1))],
        [
            ("Wygładzanie", Action::Smooth),
            ("Kontrast", Action::Contrast),
        ],
        [("Cofnij", Action::Undo), ("Przywróć", Action::Reset)],
        [("Zapisz OTUI", Action::Save), ("Zamknij", Action::Close)],
    ] {
        let id = c
            .spawn((
                ChildOf(root),
                Node {
                    column_gap: px(8.),
                    ..default()
                },
            ))
            .id();
        for (label, action) in row {
            let b = c
                .spawn((
                    ChildOf(id),
                    action,
                    source::button(skin.buttons.clone(), 142.),
                ))
                .observe(click)
                .id();
            c.spawn((ChildOf(b), source::button_caption(label, skin.font.clone())));
        }
    }
}
pub fn refresh(
    mut style: ResMut<source::Typography>,
    ed: Res<Editor>,
    mut labels: Query<&mut Text, With<Status>>,
) {
    if !ed.is_changed() {
        return;
    }
    style.set_if_neq(ed.style);
    for mut text in &mut labels {
        text.0 = match ed.draft {
            Some(l) => format!(
                "Pasek skrótów   /   5 kolumn\nIkony  {} px      Odstęp  {} px\nTekst {:+}   AA {}   Kontrast {}\n{}",
                l.cell,
                l.gap,
                ed.style.delta,
                if ed.style.smooth { "+" } else { "-" },
                if ed.style.bright { "+" } else { "-" },
                ed.note
            ),
            None => ed.note.to_owned(),
        };
    }
}
fn click(event: On<Activate>, actions: Query<&Action>, mut ed: ResMut<Editor>, mut c: Commands) {
    let Ok(&act) = actions.get(event.entity) else {
        return;
    };
    if matches!(act, Action::Close) {
        close(&mut ed, &mut c);
        return;
    }
    let Some(old) = ed.draft else { return };
    let before = ed.style;
    let mut next = old;
    match act {
        Action::Size(d) => next.cell = old.cell.wrapping_add_signed(d),
        Action::Gap(d) => next.gap = old.gap.wrapping_add_signed(d),
        Action::Font(d) => ed.style.delta = (ed.style.delta + d).clamp(-1, 2),
        Action::Smooth => ed.style.smooth = !ed.style.smooth,
        Action::Contrast => ed.style.bright = !ed.style.bright,
        Action::Undo => {
            if let Some((prev, style)) = ed.history.pop() {
                ed.style = style;
                ed.draft = Some(prev);
                ed.note = "Cofnięto zmianę"
            }
            return;
        }
        Action::Reset => {
            if let Some(saved) = parse(&ed.original) {
                ed.style = theme(&ed.original);
                next = saved
            }
        }
        Action::Save => {
            if let Some(src) = rewrite(&ed.original, old) {
                let src = styled(src, ed.style);
                if save(&ed.path, &ed.original, &src).is_ok() {
                    ed.original = src;
                    ed.note = "Zapisano układ w OTUI";
                } else {
                    ed.note = "Błąd zapisu lub zmiana na dysku"
                }
            }
            return;
        }
        Action::Close => return,
    }
    if rewrite(&ed.original, next).is_none() {
        ed.note = "Poza zakresem. Zmniejsz ikonę lub odstęp.";
        return;
    }
    if next != old || before != ed.style {
        ed.history.push((old, before));
        ed.draft = Some(next);
        ed.note = "Podgląd  ·  niezapisane zmiany"
    }
}
#[test]
fn round_trip_and_conflict() {
    let src = include_str!("../../../../../../apps/client/src/bevy_shell/game_ui/sidebar.otui");
    let t = source::Typography {
        delta: 1,
        smooth: true,
        bright: true,
    };
    let marked = styled(src.to_owned(), t);
    assert!(theme(&marked) == t);
    assert_eq!(styled(marked, source::Typography::default()), src);
    let a = parse(src).unwrap();
    let b = rewrite(src, Layout { cell: 16, gap: 3 }).unwrap();
    assert_eq!(rewrite(&b, a).unwrap(), src);
    let path = std::env::temp_dir().join(format!("oteryn-editor-{}.otui", std::process::id()));
    fs::write(&path, src).unwrap();
    save(&path, src, &b).unwrap();
    assert!(save(&path, src, src).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), b);
    fs::remove_file(path).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f10_with_modifiers_leaves_the_open_editor_alone() {
        for (modifier, stays_open) in [(Some(KeyCode::ControlLeft), true), (None, false)] {
            let mut app = App::new();
            let root = app.world_mut().spawn_empty().id();
            let mut keys = ButtonInput::<KeyCode>::default();
            keys.press(KeyCode::F10);
            if let Some(modifier) = modifier {
                keys.press(modifier);
            }
            app.insert_resource(keys)
                .insert_resource(Editor {
                    style: source::Typography::default(),
                    path: PathBuf::new(),
                    original: String::new(),
                    root: Some(root),
                    draft: None,
                    note: "",
                    history: Vec::new(),
                })
                .add_systems(Update, toggle);
            app.update();
            assert_eq!(app.world().resource::<Editor>().root.is_some(), stays_open);
        }
    }
}
