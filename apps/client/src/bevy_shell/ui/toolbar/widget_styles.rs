//! Developer-only overrides for named Bevy widgets. No script evaluation.
use bevy::prelude::*;
use oteryn_client_ui_bevy::{Frame, FrameFill};
use std::{
    collections::BTreeMap,
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(serde::Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Style {
    left: Option<u16>,
    top: Option<u16>,
    width: Option<u16>,
    height: Option<u16>,
    padding: Option<[u16; 4]>,
    row_gap: Option<u16>,
    column_gap: Option<u16>,
    text_rgb: Option<[u8; 3]>,
    background: Option<[u8; 4]>,
}
type Sheet = BTreeMap<String, Style>;
fn parse(raw: &str) -> Option<Sheet> {
    let sheet: Sheet = serde_json::from_str(raw).ok()?;
    (sheet.len() <= 512
        && sheet.iter().all(|(name, s)| {
            !name.is_empty()
                && name.len() <= 128
                && [s.left, s.top].into_iter().flatten().all(|v| v <= 4096)
                && [s.width, s.height]
                    .into_iter()
                    .flatten()
                    .all(|v| (1..=4096).contains(&v))
                && [s.row_gap, s.column_gap]
                    .into_iter()
                    .flatten()
                    .chain(s.padding.into_iter().flatten())
                    .all(|v| v <= 256)
        }))
    .then_some(sheet)
}

#[derive(Resource, Default)]
pub(in crate::bevy_shell) struct Current(Sheet);
/// Docked frames derive their height from the scroll body each update.
#[derive(Component)]
pub(in crate::bevy_shell) struct DockHeight;
impl Current {
    pub(in crate::bevy_shell) fn height(&self, name: &str) -> Option<f32> {
        self.0.get(name)?.height.map(f32::from)
    }
    #[cfg(test)]
    pub(in crate::bevy_shell) fn from_json(raw: &str) -> Option<Self> {
        parse(raw).map(Self)
    }
    pub(in crate::bevy_shell::ui) fn size(&self, id: &str) -> Option<Vec2> {
        if self.0.is_empty() {
            return None;
        }
        let s = self.0.get(&format!("window.{id}"))?;
        Some(Vec2::new(s.width? as f32, s.height? as f32))
    }
}
#[derive(Resource, Default)]
struct Inbox(Arc<Mutex<Option<Sheet>>>);

pub(super) fn install(app: &mut App, path: PathBuf) {
    let inbox = Inbox::default();
    let queue = Arc::downgrade(&inbox.0);
    let worker = std::thread::Builder::new()
        .name("live-widget-styles".into())
        .spawn(move || {
            let mut last = String::new();
            while queue.strong_count() > 0 {
                let mut raw = String::new();
                if let Ok(file) = std::fs::File::open(&path)
                    && file.take(65537).read_to_string(&mut raw).is_ok()
                    && raw != last
                {
                    if let Some(sheet) = (raw.len() <= 65536).then(|| parse(&raw)).flatten() {
                        let Some(q) = queue.upgrade() else { break };
                        if let Ok(mut pending) = q.lock() {
                            *pending = Some(sheet);
                        }
                    } else {
                        eprintln!(
                            "Invalid live UI styles in {}, retaining previous values",
                            path.display()
                        );
                    }
                    last = raw;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    if worker.is_ok() {
        app.insert_resource(inbox)
            .init_resource::<Current>()
            .add_systems(
                PostUpdate,
                (receive, apply).chain().before(bevy::ui::UiSystems::Layout),
            );
    }
}
fn receive(inbox: Res<Inbox>, mut style: ResMut<Current>) {
    if let Ok(mut slot) = inbox.0.try_lock()
        && let Some(next) = slot.take()
        && style.0 != next
    {
        style.0 = next;
    }
}

#[derive(Component, Clone)]
struct Base {
    left: Val,
    top: Val,
    width: Val,
    height: Val,
    padding: UiRect,
    row_gap: Val,
    column_gap: Val,
    text: Option<Color>,
    background: Option<Color>,
    fill: Option<FrameFill>,
}
fn apply(
    mut commands: Commands,
    sheet: Res<Current>,
    mut widgets: Query<(
        Entity,
        Ref<Name>,
        &mut Node,
        Option<&mut TextColor>,
        Option<&mut BackgroundColor>,
        Option<&Base>,
        Has<Frame>,
        Option<&FrameFill>,
        Has<DockHeight>,
    )>,
) {
    if sheet.0.is_empty() && !sheet.is_changed() {
        return;
    }
    for (entity, name, mut node, text, background, saved, frame, fill, dock) in &mut widgets {
        if !sheet.is_changed() && !name.is_changed() {
            continue;
        }
        let rule = sheet.0.get(name.as_str());
        if saved.is_none() && rule.is_none() {
            continue;
        }
        let base = saved.cloned().unwrap_or_else(|| Base {
            left: node.left,
            top: node.top,
            width: node.width,
            height: node.height,
            padding: node.padding,
            row_gap: node.row_gap,
            column_gap: node.column_gap,
            text: text.as_ref().map(|v| v.0),
            background: background.as_ref().map(|v| v.0),
            fill: fill.copied(),
        });
        let style = rule.cloned().unwrap_or_default();
        if node.position_type == PositionType::Absolute {
            node.left = style.left.map_or(base.left, |v| px(v as f32));
            node.top = style.top.map_or(base.top, |v| px(v as f32));
        }
        node.width = style.width.map_or(base.width, |v| px(v as f32));
        if !dock {
            node.height = style.height.map_or(base.height, |v| px(v as f32));
        }
        node.padding = style.padding.map_or(base.padding, |[t, r, b, l]| UiRect {
            top: px(t as f32),
            right: px(r as f32),
            bottom: px(b as f32),
            left: px(l as f32),
        });
        node.column_gap = style.column_gap.map_or(base.column_gap, |v| px(v as f32));
        node.row_gap = style.row_gap.map_or(base.row_gap, |v| px(v as f32));
        if let (Some(mut text), Some(default)) = (text, base.text) {
            text.0 = style
                .text_rgb
                .map_or(default, |[r, g, b]| Color::srgb_u8(r, g, b));
        }
        if let (Some(mut fill), Some(default)) = (background, base.background) {
            fill.0 = style
                .background
                .map_or(default, |[r, g, b, a]| Color::srgba_u8(r, g, b, a));
        }
        if frame {
            let next = style
                .background
                .map(|[r, g, b, a]| FrameFill(Color::srgba_u8(r, g, b, a)))
                .or(base.fill);
            if next != fill.copied() {
                if let Some(value) = next {
                    commands.entity(entity).try_insert(value);
                } else {
                    commands.entity(entity).remove::<FrameFill>();
                }
            }
        }
        if rule.is_none() {
            commands.entity(entity).remove::<Base>();
        } else if saved.is_none() {
            commands.entity(entity).insert(base);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_style_can_replace_and_restore_a_textured_centre() {
        let mut app = App::new();
        app.init_resource::<Current>().add_systems(Update, apply);
        let id = app
            .world_mut()
            .spawn((
                Name::new("prey.details"),
                Node::default(),
                Frame { insets: [1.; 4] },
            ))
            .id();
        app.world_mut().resource_mut::<Current>().0 =
            parse(r#"{"prey.details":{"background":[73,73,73,255]}}"#).unwrap();
        app.update();
        assert_eq!(
            app.world().get::<FrameFill>(id),
            Some(&FrameFill(Color::srgba_u8(73, 73, 73, 255)))
        );
        app.world_mut().resource_mut::<Current>().0.clear();
        app.update();
        assert!(app.world().get::<FrameFill>(id).is_none());
    }
    #[test]
    fn live_widget_rules_update_existing_and_new_nodes_and_restore_defaults() {
        let mut app = App::new();
        app.init_resource::<Current>().add_systems(Update, apply);
        let spawn = |app: &mut App| {
            app.world_mut()
                .spawn((
                    Name::new("exit.panel"),
                    Node {
                        width: px(392.),
                        ..default()
                    },
                ))
                .id()
        };
        let a = spawn(&mut app);
        app.update();
        let raw = r#"{"exit.panel":{"width":470,"padding":[12,4,4,4]}}"#;
        app.world_mut().resource_mut::<Current>().0 = parse(raw).unwrap();
        app.update();
        let b = spawn(&mut app);
        app.update();
        for e in [a, b] {
            assert_eq!(app.world().get::<Node>(e).unwrap().width, px(470.));
        }
        app.world_mut().resource_mut::<Current>().0.clear();
        app.update();
        for e in [a, b] {
            assert_eq!(app.world().get::<Node>(e).unwrap().width, px(392.));
        }
        assert!(parse(r#"{"exit.panel":{"width":0}}"#).is_none());
        assert!(parse(r#"{"exit.panel":{"script":"bad"}}"#).is_none());
    }
}
