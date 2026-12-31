//! Developer inspector. Source properties and callbacks remain data.
use super::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct File {
    nodes: Vec<Widget>,
    warnings: Vec<serde_json::Value>,
    unbound: usize,
    bound: usize,
}
#[derive(Deserialize)]
struct Widget {
    kind: String,
    path: Vec<String>,
    line: usize,
    parent: Option<usize>,
    rect: Option<[Option<i32>; 4]>,
    #[serde(flatten)]
    properties: BTreeMap<String, serde_json::Value>,
}
type Files = BTreeMap<String, File>;
fn parse(raw: &[u8]) -> Option<Files> {
    if raw.len() > 33554432 {
        return None;
    }
    let files: Files = serde_json::from_slice(raw).ok()?;
    if files.is_empty() || files.values().map(|f| f.nodes.len()).sum::<usize>() > 50000 {
        return None;
    }
    for f in files.values() {
        for (i, w) in f.nodes.iter().enumerate() {
            if w.parent.is_some_and(|p| p >= i) || w.line == 0 || w.kind.is_empty() {
                return None;
            }
        }
    }
    Some(files)
}

#[derive(Resource, Default)]
pub(super) struct Catalog {
    files: Files,
    index: usize,
    node: usize,
}
#[derive(Component)]
struct Info;
#[derive(Component)]
struct Step(pub isize, pub bool);
fn change(ev: On<Activate>, q: Query<&Step>, mut cat: ResMut<Catalog>) {
    let Ok(Step(delta, file)) = q.get(ev.entity) else {
        return;
    };
    let count = if *file {
        cat.files.len()
    } else {
        cat.files
            .values()
            .nth(cat.index)
            .map_or(0, |f| f.nodes.len())
    };
    if count == 0 {
        return;
    }
    let next = ((if *file { cat.index } else { cat.node }) as isize + delta)
        .rem_euclid(count as isize) as usize;
    if *file {
        cat.index = next;
        cat.node = 0;
    } else {
        cat.node = next;
    }
}
fn describe(cat: &Catalog) -> String {
    let Some((name, f)) = cat.files.iter().nth(cat.index) else {
        return "Katalog OTUI niedostępny".into();
    };
    let total: usize = cat.files.values().map(|f| f.nodes.len()).sum();
    let mut info = format!(
        "OTUI  {}/{}   /   {} elementów\n{}\nAkcje {} / {}   Ostrzeżenia {}",
        cat.index + 1,
        cat.files.len(),
        total,
        name,
        f.bound,
        f.bound + f.unbound,
        f.warnings.len()
    );
    if let Some(n) = f.nodes.get(cat.node) {
        let size = n
            .rect
            .map(|r| r.map(|v| v.map_or("?".into(), |x| x.to_string())).join(" "))
            .unwrap_or_else(|| "-".into());
        let properties = n
            .properties
            .get("effective")
            .and_then(|v| v.as_object())
            .map_or(0, |p| p.len());
        let tag = n.path.last().unwrap_or(&n.kind);
        info.push_str(&format!(
            "\n{}/{}  L{}  {}\nx y w h   {}    /    {} pól",
            cat.node + 1,
            f.nodes.len(),
            n.line,
            tag.chars().take(32).collect::<String>(),
            size,
            properties
        ));
    }
    info
}

pub(super) fn spawn(c: &mut Commands, parent: Entity, skin: &Skins) {
    c.spawn((
        ChildOf(parent),
        Info,
        source::text("", source::font(skin.font.clone(), false)),
        Node {
            width: percent(100.),
            ..default()
        },
    ));
    let row = c
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: px(4.),
                ..default()
            },
        ))
        .id();
    for (label, step, file) in [
        ("< Plik", -1, true),
        ("Plik >", 1, true),
        ("< Węzeł", -1, false),
        ("Węzeł >", 1, false),
    ] {
        let button = c
            .spawn((
                ChildOf(row),
                Step(step, file),
                source::button(skin.buttons.clone(), 70.),
            ))
            .observe(change)
            .id();
        c.spawn((
            ChildOf(button),
            source::button_caption(label, skin.font.clone()),
        ));
    }
}
pub(super) fn install(app: &mut App, path: PathBuf) {
    use std::{
        io::Read,
        sync::{Arc, Mutex},
        time::Duration,
    };
    let pending = Arc::new(Mutex::new(None::<Files>));
    let queue = Arc::downgrade(&pending);
    let _worker = std::thread::Builder::new()
        .name("live-otui-catalog".into())
        .spawn(move || {
            let mut last = None;
            while queue.strong_count() > 0 {
                if let Ok(meta) = fs::metadata(&path)
                    && let Ok(modified) = meta.modified()
                    && last != Some((modified, meta.len()))
                    && meta.len() <= 33554432
                    && let Ok(f) = fs::File::open(&path)
                {
                    let mut raw = Vec::new();
                    if f.take(33554433).read_to_end(&mut raw).is_ok() {
                        if let Some(files) = parse(&raw) {
                            let Some(q) = queue.upgrade() else { break };
                            if let Ok(mut slot) = q.lock() {
                                *slot = Some(files);
                            }
                        } else {
                            eprintln!("Invalid OTUI catalogue. Retaining last good version.");
                        }
                        last = Some((modified, meta.len()));
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    app.init_resource::<Catalog>().add_systems(
        Update,
        move |mut cat: ResMut<Catalog>, mut texts: Query<&mut Text, With<Info>>| {
            if let Ok(mut slot) = pending.try_lock()
                && let Some(files) = slot.take()
            {
                let name = cat.files.keys().nth(cat.index).cloned();
                cat.index = files
                    .keys()
                    .position(|k| Some(k) == name.as_ref())
                    .unwrap_or_default();
                if files
                    .values()
                    .nth(cat.index)
                    .is_none_or(|f| cat.node >= f.nodes.len())
                {
                    cat.node = 0;
                }
                cat.files = files;
            }
            for mut t in &mut texts {
                if cat.is_changed() || t.is_added() {
                    t.0 = describe(&cat);
                }
            }
        },
    );
}
#[test]
fn catalog_rejects_parent_cycles_and_preserves_partial_metrics() {
    let raw=br#"{"test.otui":{"nodes":[{"kind":"Label","line":3,"path":["tag"],"rect":[1,null,3,4],"parent":null}],"warnings":[],"unbound":1,"bound":2}}"#;
    let cat = Catalog {
        files: parse(raw).unwrap(),
        ..default()
    };
    assert!(describe(&cat).contains("1 ? 3 4"));
    assert!(
        parse(
            std::str::from_utf8(raw)
                .unwrap()
                .replace("\"parent\":null", "\"parent\":0")
                .as_bytes()
        )
        .is_none()
    );
}
