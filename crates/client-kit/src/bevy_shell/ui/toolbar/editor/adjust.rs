use super::super::widget_styles::{Current, Length, MAX_RULES, Sheet, over_defaults, parse};
use super::{Editor, Skins, save, source};
use crate::bevy_shell::ui::{
    live_file::Source,
    one_file::{add_entry, entries, splice},
};
use bevy::{picking::events::PointerDrag, prelude::*, ui_widgets::Activate};
use serde::Serialize;
use std::{fs, io, io::Write};

#[derive(Resource, Default)]
struct Edit {
    /// Where the edited rules are saved.
    target: Option<Source>,
    selection: usize,
    targets: Vec<String>,
    original: Option<Sheet>,
    preview: Option<Sheet>,
    note: &'static str,
}
#[derive(Component)]
struct LabelText;
#[derive(Component, Clone, Copy)]
enum Tool {
    Prev,
    Next,
    Move,
    Size,
    Text,
    Fill,
    Revert,
    Save,
}

pub(super) fn install(app: &mut App, target: Source) {
    app.insert_resource(Edit {
        target: Some(target),
        ..default()
    })
    .add_systems(Update, refresh);
}
pub(super) fn spawn(c: &mut Commands, root: Entity, skin: &Skins) {
    let panel = c
        .spawn((
            ChildOf(root),
            Node {
                position_type: PositionType::Absolute,
                left: px(326.),
                top: px(0.),
                width: px(316.),
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                padding: UiRect::all(px(12.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(48, 48, 48)),
            bevy::ui::FocusPolicy::Block,
        ))
        .id();
    c.spawn((
        ChildOf(panel),
        LabelText,
        source::text("", source::font(skin.font.clone(), false)),
    ));
    for row in [
        [
            ("< Poprzedni", Tool::Prev),
            ("Nast\u{119}pny >", Tool::Next),
        ],
        [
            ("Przesu\u{144} (drag)", Tool::Move),
            ("Rozmiar (drag)", Tool::Size),
        ],
        [
            ("Kolor tekstu", Tool::Text),
            ("Kolor t\u{142}a", Tool::Fill),
        ],
        [("Cofnij style", Tool::Revert), ("Zapisz style", Tool::Save)],
    ] {
        let id = c
            .spawn((
                ChildOf(panel),
                Node {
                    column_gap: px(8.),
                    ..default()
                },
            ))
            .id();
        for (label, tool) in row {
            let b = c
                .spawn((
                    ChildOf(id),
                    tool,
                    source::button(skin.buttons.clone(), 142.),
                ))
                .observe(click)
                .observe(drag)
                .id();
            c.spawn((ChildOf(b), source::button_caption(label, skin.font.clone())));
        }
    }
}

fn revert(edit: &mut Edit, current: &mut Current) {
    if let Some(old) = edit.original.take()
        && edit.preview.as_ref() == Some(&current.0)
    {
        current.0 = old;
    }
    edit.preview = None;
}
fn refresh(
    ed: Res<Editor>,
    mut edit: ResMut<Edit>,
    mut current: ResMut<Current>,
    nodes: Query<(&Name, &ComputedNode, &InheritedVisibility)>,
    mut labels: Query<&mut Text, With<LabelText>>,
) {
    if ed.root.is_none() {
        if edit.original.is_some() {
            revert(&mut edit, &mut current);
        }
        return;
    }
    if edit.preview.as_ref().is_some_and(|s| s != &current.0) {
        edit.original = None;
        edit.preview = None;
        edit.note = "Wczytano zewn\u{119}trzne zmiany";
    }
    let mut names: Vec<_> = nodes
        .iter()
        .filter(|(name, node, vis)| {
            vis.get()
                && node.size().min_element() > 0.
                && name.as_str() != "Live OTUI"
                && !name.as_str().is_empty()
                && name.as_str().len() <= 128
        })
        .map(|(name, _, _)| name.to_string())
        .collect();
    names.sort_unstable();
    names.dedup();
    if edit.targets != names {
        edit.selection = edit
            .targets
            .get(edit.selection)
            .and_then(|n| names.binary_search(n).ok())
            .unwrap_or_default();
        edit.targets = names;
    }
    let Some(name) = edit.targets.get(edit.selection) else {
        return;
    };
    let label = format!(
        "{} / {}  {}\n{}",
        edit.selection + 1,
        edit.targets.len(),
        name,
        edit.note
    );
    for mut text in &mut labels {
        if text.0 != label {
            text.0 = label.clone();
        }
    }
}

/// JSON on one line with a space after each comma and colon, as the sheet is written by hand.
struct Spaced;
impl serde_json::ser::Formatter for Spaced {
    fn begin_array_value<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { out.write_all(b", ") }
    }
    fn begin_object_key<W: ?Sized + Write>(&mut self, out: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { out.write_all(b", ") }
    }
    fn begin_object_value<W: ?Sized + Write>(&mut self, out: &mut W) -> io::Result<()> {
        out.write_all(b": ")
    }
}

/// The text of a sheet with the rules in which `current` differs from `original`. The other
/// rules keep their text.
fn rewritten(raw: &str, original: &Sheet, current: &Sheet) -> Result<String, String> {
    let mut raw = raw.to_owned();
    for (name, rule) in current {
        if original.get(name) == Some(rule) {
            continue;
        }
        let mut text = Vec::new();
        rule.serialize(&mut serde_json::Serializer::with_formatter(
            &mut text, Spaced,
        ))
        .map_err(|error| error.to_string())?;
        let text = String::from_utf8(text).map_err(|error| error.to_string())?;
        let present = entries(&raw)?.into_iter().rfind(|(known, _)| known == name);
        raw = match present {
            Some((_, place)) => splice(&raw, place, &text),
            None => add_entry(&raw, "  ", name, &text)?,
        };
    }
    Ok(raw)
}

fn persist(target: &Source, original: &Sheet, current: &Sheet) -> io::Result<()> {
    let old = match fs::read_to_string(&target.path) {
        Err(error) if target.section.is_none() && error.kind() == io::ErrorKind::NotFound => {
            let raw = rewritten("{}", &Sheet::new(), current).map_err(io::Error::other)?;
            if parse(&raw).as_ref() != Some(current) {
                return Err(io::Error::other("invalid sheet"));
            }
            let mut file = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&target.path)?;
            file.write_all(raw.as_bytes())?;
            return file.sync_all();
        }
        old => old?,
    };
    let sheet = match target.section {
        Some(section) => section
            .place(&old)
            .map_err(io::Error::other)?
            .and_then(|place| old.get(place))
            .unwrap_or("{}"),
        None => old.as_str(),
    };
    if parse(sheet).map(over_defaults).as_ref() != Some(original) {
        return Err(io::Error::other("stale sheet"));
    }
    let new = rewritten(sheet, original, current).map_err(io::Error::other)?;
    if parse(&new).map(over_defaults) != Some(over_defaults(current.clone())) {
        return Err(io::Error::other("invalid sheet"));
    }
    let new = match target.section {
        Some(section) => section.replaced(&old, &new).map_err(io::Error::other)?,
        None => new,
    };
    save(&target.path, &old, &new)
}
fn next(old: Option<[u8; 3]>) -> [u8; 3] {
    let palette = [
        [236, 236, 236],
        [244, 199, 112],
        [110, 174, 217],
        [113, 194, 128],
        [193, 81, 73],
        [52, 52, 52],
        [26, 26, 26],
    ];
    palette[palette
        .iter()
        .position(|v| Some(*v) == old)
        .map_or(0, |i| (i + 1) % palette.len())]
}
fn begin(edit: &mut Edit, current: &Current) -> Option<String> {
    let name = edit.targets.get(edit.selection)?.clone();
    if edit.preview.as_ref().is_some_and(|s| s != &current.0) {
        return None;
    }
    if current.0.len() >= MAX_RULES && !current.0.contains_key(&name) {
        edit.note = "Za du\u{17c}o styl\u{f3}w";
        return None;
    }
    edit.original.get_or_insert_with(|| current.0.clone());
    edit.note = "Podgl\u{105}d";
    Some(name)
}
fn click(
    event: On<Activate>,
    tools: Query<&Tool>,
    mut edit: ResMut<Edit>,
    mut current: ResMut<Current>,
) {
    let Ok(&tool) = tools.get(event.entity) else {
        return;
    };
    let count = edit.targets.len().max(1);
    match tool {
        Tool::Next => edit.selection = (edit.selection + 1) % count,
        Tool::Prev => edit.selection = (edit.selection + count - 1) % count,
        Tool::Revert => {
            revert(&mut edit, &mut current);
            edit.note = "Cofni\u{119}to";
        }
        Tool::Save => {
            if let Some(old) = edit.original.as_ref() {
                if edit.preview.as_ref() == Some(&current.0)
                    && edit
                        .target
                        .as_ref()
                        .is_some_and(|target| persist(target, old, &current.0).is_ok())
                {
                    edit.original = None;
                    edit.preview = None;
                    edit.note = "Zapisano";
                } else {
                    edit.note = "B\u{142}\u{105}d zapisu lub zmiana pliku";
                }
            }
        }
        Tool::Text | Tool::Fill => {
            let Some(name) = begin(&mut edit, &current) else {
                return;
            };
            let s = current.0.entry(name).or_default();
            if matches!(tool, Tool::Text) {
                s.text_rgb = Some(next(s.text_rgb));
            } else {
                let [r, g, b] = next(s.background.map(|[r, g, b, _]| [r, g, b]));
                s.background = Some([r, g, b, 255]);
            }
            edit.preview = Some(current.0.clone());
        }
        _ => {}
    }
}

fn drag(
    event: On<PointerDrag>,
    tools: Query<&Tool>,
    nodes: Query<(&Name, &Node, &ComputedNode)>,
    mut edit: ResMut<Edit>,
    mut current: ResMut<Current>,
) {
    let Ok(&tool @ (Tool::Move | Tool::Size)) = tools.get(event.entity) else {
        return;
    };
    let Some(name) = edit.targets.get(edit.selection) else {
        return;
    };
    let Some((_, node, computed)) = nodes.iter().find(|(n, _, _)| n.as_str() == name) else {
        return;
    };
    if matches!(tool, Tool::Move) && node.position_type != PositionType::Absolute {
        edit.note = "Pozycja zale\u{17c}y od uk\u{142}adu";
        return;
    }
    let Some(name) = begin(&mut edit, &current) else {
        return;
    };
    let size = computed.size() * computed.inverse_scale_factor();
    let shift = |old: Option<Length>, base: f32, d: f32, min: f32| {
        let old = old.and_then(Length::px).unwrap_or(base);
        Length(px((old + d).round().clamp(min, 4096.)))
    };
    let coord = |val| if let Val::Px(x) = val { x } else { 0. };
    let s = current.0.entry(name).or_default();
    if matches!(tool, Tool::Move) {
        s.left = Some(shift(s.left, coord(node.left), event.delta.x, 0.));
        s.top = Some(shift(s.top, coord(node.top), event.delta.y, 0.));
    } else {
        s.width = Some(shift(s.width, size.x, event.delta.x, 1.));
        s.height = Some(shift(s.height, size.y, event.delta.y, 1.));
    }
    edit.preview = Some(current.0.clone());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_preview_keeps_external_edits() {
        let mut current = Current::default();
        let mut edit = Edit {
            targets: vec!["Skills".into()],
            ..default()
        };
        let key = begin(&mut edit, &current).unwrap();
        current.0.entry(key).or_default().width = Some(Length(px(100.)));
        edit.preview = Some(current.0.clone());
        current.0.get_mut("Skills").unwrap().width = Some(Length(px(200.)));
        revert(&mut edit, &mut current);
        assert_eq!(current.0["Skills"].width, Some(Length(px(200.))));
    }

    #[test]
    fn widget_save_roundtrips_and_rejects_stale_sheet() {
        let dir = std::env::temp_dir().join(format!("oteryn-adjust-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("widget-styles.json");
        let target = Source::from(path.clone());
        let original = Sheet::new();
        let mut sheet = original.clone();
        sheet.entry("Skills".into()).or_default().background = Some([41, 44, 55, 255]);
        persist(&target, &original, &sheet).unwrap();
        assert!(persist(&target, &original, &original).is_err());
        assert_eq!(parse(&fs::read_to_string(&path).unwrap()), Some(sheet));
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_save_changes_only_the_rule_in_the_look_of_the_one_file()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::bevy_shell::ui::one_file::Section;
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("ui.json");
        let raw = "{\n\"icons\" : {},\n\"look\": {\n  \"a\": {\"width\":1},\n  \
                   \"b\":  {\"top\": 2}\n},\n\"sizes\":{ }\n}\n";
        fs::write(&path, raw)?;
        let target = Source {
            path: path.clone(),
            section: Some(Section::Look),
        };
        let original =
            over_defaults(parse(r#"{"a":{"width":1},"b":{"top":2}}"#).ok_or("no sheet")?);
        let mut sheet = original.clone();
        sheet.entry("a".into()).or_default().left = Some(Length(px(7.)));
        sheet.entry("c".into()).or_default().text_rgb = Some([1, 2, 3]);
        persist(&target, &original, &sheet)?;
        let wanted = raw
            .replace("{\"width\":1}", "{\"left\": 7, \"width\": 1}")
            .replace(
                "{\"top\": 2}",
                "{\"top\": 2},\n  \"c\": {\"text_rgb\": [1, 2, 3]}",
            );
        assert_eq!(fs::read_to_string(&path)?, wanted);
        // The sheet of the editor is older than the file now.
        assert!(persist(&target, &original, &sheet).is_err());
        assert_eq!(fs::read_to_string(&path)?, wanted);
        Ok(())
    }
}
