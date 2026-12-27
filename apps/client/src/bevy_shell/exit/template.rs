//! OTClient 4.2 message box subset. See OTCLIENT-LICENSE.txt.
//! The holder is populated by the native action registry instead of running Lua.
#[path = "../../../build_support/otui_tree.rs"]
mod tree;
use bevy::prelude::*;
const DEFAULT: &str = include_str!("messagebox.otui");

#[derive(Resource, Clone, Debug, PartialEq)]
pub(super) struct Template {
    pub draggable: bool,
    pub min_width: f32,
    pub top: f32,
    pub left: f32,
    pub right: f32,
    pub separator_gap: f32,
    pub footer_gap: f32,
    pub color: Color,
    pub buttons: Vec<(usize, f32)>,
}
impl Default for Template {
    fn default() -> Self {
        Self::parse(DEFAULT).unwrap_or_else(|| Self {
            // The bundled file parses (tested below); these are its values.
            draggable: false,
            min_width: 246.,
            top: 32.,
            left: 15.,
            right: 15.,
            separator_gap: 10.,
            footer_gap: 12.,
            color: Color::srgb_u8(192, 192, 192),
            buttons: vec![(0, 80.), (1, 90.), (2, 100.)],
        })
    }
}
impl Template {
    fn parse(raw: &str) -> Option<Self> {
        let doc = tree::parse(raw).ok()?;
        let root = doc.child("MessageBoxWindow < UIMessageBox").ok()?;
        root.child("title").ok()?;
        let content = root.child("content").ok()?;
        let divider = root.child("messageBoxSeparator").ok()?;
        let holder = root.child("holder").ok()?;
        let number = |w: &tree::Widget, key: &str| {
            w.props
                .get(key)?
                .parse::<u16>()
                .ok()
                .filter(|v| *v <= 128)
                .map(f32::from)
        };
        let mut buttons = vec![];
        for child in &holder.children {
            if child.kind != "QtButton" {
                return None;
            }
            let key = match child.props.get("id")?.as_str() {
                "cancel" => 0,
                "logout" => 1,
                "exit" => 2,
                _ => return None,
            };
            let width = number(child, "width")?;
            if width < 48. || buttons.iter().any(|(i, _)| *i == key) {
                return None;
            }
            buttons.push((key, width));
        }
        // Unmodified 30-messageboxes.otui has an empty holder.
        if buttons.is_empty() {
            buttons = vec![(0, 80.), (1, 90.), (2, 100.)];
        }
        if buttons.len() != 3 {
            return None;
        }
        let width = root
            .props
            .get("size")?
            .split_whitespace()
            .next()?
            .parse::<u16>()
            .ok()?;
        if !(180..=916).contains(&width) {
            return None;
        }
        let color = Srgba::hex(content.props.get("color")?).ok()?.into();
        Some(Self {
            draggable: root.props.get("draggable")?.parse().ok()?,
            min_width: width as f32,
            top: number(content, "margin-top")?,
            left: number(content, "margin-left")?,
            right: number(divider, "margin-right")?,
            separator_gap: number(divider, "margin-top")?,
            footer_gap: number(holder, "margin-top")?,
            color,
            buttons,
        })
    }
}
#[cfg(feature = "live-ui")]
pub(super) fn watch(app: &mut App) {
    use std::{
        io::Read,
        path::PathBuf,
        sync::{Arc, Mutex},
        time::Duration,
    };
    let Some(path) = std::env::var_os("OTERYN_LIVE_SIDEBAR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return;
    };
    let path = path.with_file_name("messagebox.otui");
    let pending = Arc::new(Mutex::new(None::<Template>));
    let weak = Arc::downgrade(&pending);
    let worker = std::thread::Builder::new()
        .name("live-messagebox".into())
        .spawn(move || {
            let mut last = String::new();
            while weak.strong_count() > 0 {
                let mut raw = String::new();
                if let Ok(file) = std::fs::File::open(&path)
                    && file.take(65537).read_to_string(&mut raw).is_ok()
                    && raw != last
                {
                    if let Some(next) = (raw.len() <= 65536)
                        .then(|| Template::parse(&raw))
                        .flatten()
                    {
                        let Some(slot) = weak.upgrade() else { break };
                        if let Ok(mut p) = slot.lock() {
                            *p = Some(next);
                        }
                    } else {
                        eprintln!("Invalid messagebox.otui, keeping current template");
                    }
                    last = raw;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    if worker.is_ok() {
        app.add_systems(
            PreUpdate,
            (move |mut layout: ResMut<Template>, mut state: ResMut<super::State>| {
                if let Ok(mut p) = pending.try_lock()
                    && let Some(next) = p.take()
                    && *layout != next
                {
                    *layout = next;
                    state.rendered = None;
                }
            })
            .before(super::close_requests),
        );
    }
}
#[test]
fn messagebox_reads_original_and_rejects_bad_actions() -> Result<(), Box<dyn std::error::Error>> {
    let base = Template::default();
    assert_eq!(Template::parse(DEFAULT).as_ref(), Some(&base));
    assert_eq!(base.top, 32.);
    assert_eq!(
        Template::parse(DEFAULT.split("// Native").next().ok_or("bundled layout")?),
        Some(base)
    );
    assert!(Template::parse(&DEFAULT.replace("id: logout", "id: cancel")).is_none());
    assert!(Template::parse(&DEFAULT.replace("width: 80", "width: 0")).is_none());
    assert_eq!(
        Template::parse(&DEFAULT.replace("width: 90", "width: 112"))
            .ok_or("changed width")?
            .buttons[1]
            .1,
        112.
    );
    Ok(())
}
