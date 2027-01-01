//! Our own shaders as plain files: a `live-ui` build with `OTERYN_UI_DIR` follows an edit of
//! `<folder>/shaders/<name>` without a build or a restart.
//!
//! Bevy reports a mistake in the WGSL itself and leaves out what the shader draws until the next
//! edit. A shader that no longer fits its pipeline would end the client; see [`give_back`].
use super::{
    hints::outline,
    scene::weather,
    ui::live_file::{self, Reader},
};
use bevy::{asset::AssetPath, prelude::*, shader::Source};
use std::{
    path::Path,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

/// So long after the built-in shader is back an error may still be one of the edited shader.
const SETTLE: Duration = Duration::from_secs(2);

struct BuiltIn {
    name: &'static str,
    source: &'static str,
    /// What the material loads, so that an edit gets to the same handle.
    path: fn() -> AssetPath<'static>,
}

/// Every shader that can be edited, sorted by name.
const BUILT_IN: &[BuiltIn] = &[
    BuiltIn {
        name: "outline.wgsl",
        source: include_str!("hints/outline.wgsl"),
        path: outline::shader_path,
    },
    BuiltIn {
        name: "weather.wgsl",
        source: include_str!("scene/weather.wgsl"),
        path: weather::shader_path,
    },
];

struct Live {
    shader: &'static BuiltIn,
    handle: Handle<Shader>,
    /// The last valid content that is not in use yet.
    next: Arc<Mutex<Option<String>>>,
    edited: bool,
}

#[derive(Resource)]
pub struct LiveShaders {
    shaders: Vec<Live>,
    given_back: Option<Instant>,
}

/// The file of a shader, and where its content goes.
type Watched = (Reader<String>, Weak<Mutex<Option<String>>>);

/// An editor may empty the file just before it writes it.
fn read(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("the shader is empty".into());
    }
    Ok(raw.to_owned())
}

/// Writes the files that are missing.
fn follow(
    folder: &Path,
    load: impl Fn(AssetPath<'static>) -> Handle<Shader>,
) -> (LiveShaders, Vec<Watched>) {
    let (shaders, watched) = BUILT_IN
        .iter()
        .map(|shader| {
            let path = folder.join("shaders").join(shader.name);
            if let Err(error) = live_file::provide(&path, || shader.source.to_owned()) {
                warn!("Cannot write {}: {error}", path.display());
            }
            let next = Arc::new(Mutex::new(None));
            let watched = (Reader::new(path, read), Arc::downgrade(&next));
            let live = Live {
                shader,
                handle: load((shader.path)()),
                next,
                edited: false,
            };
            (live, watched)
        })
        .unzip();
    let live = LiveShaders {
        shaders,
        given_back: None,
    };
    (live, watched)
}

/// After the plugins that embed the shaders.
#[cfg(feature = "live-ui")]
pub fn install(app: &mut App) {
    let Some(folder) = live_file::own_folder() else {
        return;
    };
    // A client without a window has no shaders.
    if !app.world().contains_resource::<Assets<Shader>>() {
        return;
    }
    let Some(assets) = app.world().get_resource::<AssetServer>().cloned() else {
        return;
    };
    let (live, mut watched) = follow(&folder, |path| assets.load(path));
    let worker = std::thread::Builder::new()
        .name("live-shaders".into())
        .spawn(move || {
            while !watched.is_empty() {
                watched.retain_mut(|(reader, next)| {
                    let next = next.upgrade();
                    if let Some(next) = &next {
                        reader.deliver(next);
                    }
                    next.is_some()
                });
                std::thread::sleep(live_file::POLL);
            }
        });
    match worker {
        Ok(_) => {
            app.insert_resource(live).add_systems(PreUpdate, receive);
        }
        Err(error) => warn!("Cannot watch the shader files: {error}"),
    }
}

/// A changed asset makes Bevy build the pipelines of the shader again.
fn receive(mut live: ResMut<LiveShaders>, mut shaders: ResMut<Assets<Shader>>) {
    for one in &mut live.shaders {
        // The built-in shader would replace an edit that is there before it.
        let Some(used) = shaders.get(&one.handle) else {
            continue;
        };
        let next = one.next.try_lock().ok().and_then(|mut next| next.take());
        let Some(next) = next.filter(|next| used.source.as_str() != next) else {
            continue;
        };
        one.edited = next != one.shader.source;
        if let Some(mut shader) = shaders.get_mut(&one.handle) {
            shader.source = Source::Wgsl(next.into());
        }
    }
}

/// Bevy ends the client when an edited shader does not fit its pipeline, such as one with another
/// binding. Puts the built-in shaders back instead, until the next edit. `false`
/// when no edited shader can be the reason.
pub fn give_back(main: &mut World, now: Instant) -> bool {
    let Some(mut live) = main.remove_resource::<LiveShaders>() else {
        return false;
    };
    if let Some(mut shaders) = main.get_resource_mut::<Assets<Shader>>() {
        for one in live.shaders.iter_mut().filter(|one| one.edited) {
            warn!(
                "The edited shader {} does not work, the built-in one is back",
                one.shader.name
            );
            one.edited = false;
            live.given_back = Some(now);
            if let Some(mut shader) = shaders.get_mut(&one.handle) {
                shader.source = Source::Wgsl(one.shader.source.into());
            }
        }
    }
    let settling = live
        .given_back
        .is_some_and(|at| now.duration_since(at) <= SETTLE);
    main.insert_resource(live);
    settling
}

#[cfg(test)]
mod tests {
    use super::*;
    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// How often the shader assets were written.
    #[derive(Resource, Default)]
    struct Writes(usize);

    fn count(shaders: Res<Assets<Shader>>, mut writes: ResMut<Writes>) {
        writes.0 += usize::from(shaders.is_changed());
    }

    /// A client whose built-in shaders are loaded, and the files that it follows.
    fn client(folder: &Path) -> (App, Vec<Watched>) {
        let mut shaders = Assets::<Shader>::default();
        let handles: Vec<_> = BUILT_IN
            .iter()
            .map(|one| {
                let path = (one.path)();
                let shader = Shader::from_wgsl(one.source, path.to_string());
                (path, shaders.add(shader))
            })
            .collect();
        let (live, watched) = follow(folder, |path| {
            handles
                .iter()
                .find(|(known, _)| *known == path)
                .map(|(_, handle)| handle.clone())
                .unwrap_or_default()
        });
        let mut app = App::new();
        app.insert_resource(shaders)
            .insert_resource(live)
            .init_resource::<Writes>()
            .add_systems(Update, (receive, count).chain());
        app.update();
        (app, watched)
    }

    /// What the thread does, and then a frame. Gives the source in use and the number of writes.
    fn frame(app: &mut App, watched: &mut [Watched]) -> TestResult<(String, usize)> {
        for (reader, next) in watched {
            let next = next.upgrade().ok_or("the client is gone")?;
            reader.deliver(&next);
        }
        app.world_mut().resource_mut::<Writes>().0 = 0;
        app.update();
        let world = app.world();
        let live = world.resource::<LiveShaders>();
        let one = live.shaders.first().ok_or("no shader")?;
        let shader = world
            .resource::<Assets<Shader>>()
            .get(&one.handle)
            .ok_or("no asset")?;
        let source = shader.source.as_str().to_owned();
        Ok((source, world.resource::<Writes>().0))
    }

    #[test]
    fn a_missing_folder_gets_the_built_in_shaders_and_an_edited_file_stays() -> TestResult {
        let parent = tempfile::tempdir()?;
        let folder = parent.path().join("ui");
        drop(client(&folder));
        for one in BUILT_IN {
            let path = folder.join("shaders").join(one.name);
            assert_eq!(std::fs::read_to_string(&path)?, one.source);
            std::fs::write(&path, "// mine")?;
        }
        drop(client(&folder));
        for one in BUILT_IN {
            let path = folder.join("shaders").join(one.name);
            assert_eq!(std::fs::read_to_string(&path)?, "// mine");
        }
        Ok(())
    }

    #[test]
    fn only_a_changed_file_replaces_the_shader() -> TestResult {
        let folder = tempfile::tempdir()?;
        let (mut app, mut watched) = client(folder.path());
        let built_in = BUILT_IN.first().ok_or("no shader")?;
        let path = folder.path().join("shaders").join(built_in.name);
        let kept = (built_in.source.to_owned(), 0);
        assert_eq!(frame(&mut app, &mut watched)?, kept, "as it was written");
        assert_eq!(frame(&mut app, &mut watched)?, kept, "at rest");

        let edit = format!("{}// mine\n", built_in.source);
        std::fs::write(&path, &edit)?;
        assert_eq!(frame(&mut app, &mut watched)?, (edit.clone(), 1));
        assert_eq!(frame(&mut app, &mut watched)?, (edit.clone(), 0));

        std::fs::write(&path, "")?;
        assert_eq!(frame(&mut app, &mut watched)?, (edit.clone(), 0), "empty");
        std::fs::remove_file(&path)?;
        assert_eq!(frame(&mut app, &mut watched)?, (edit, 0), "gone");
        Ok(())
    }

    #[test]
    fn an_edit_waits_until_the_built_in_shader_is_loaded() -> TestResult {
        let folder = tempfile::tempdir()?;
        let (mut app, mut watched) = client(folder.path());
        let built_in = BUILT_IN.first().ok_or("no shader")?;
        std::fs::write(folder.path().join("shaders").join(built_in.name), "// mine")?;
        let live = app.world().resource::<LiveShaders>();
        let handle = live.shaders.first().ok_or("no shader")?.handle.clone();
        let shader = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .remove(&handle)
            .ok_or("no asset")?;
        assert!(frame(&mut app, &mut watched).is_err(), "still loading");
        app.world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(&handle, shader)?;
        assert_eq!(frame(&mut app, &mut watched)?.0, "// mine");
        Ok(())
    }

    #[test]
    fn an_edit_that_does_not_fit_gives_the_built_in_shader_back() -> TestResult {
        let folder = tempfile::tempdir()?;
        let (mut app, mut watched) = client(folder.path());
        let built_in = BUILT_IN.first().ok_or("no shader")?;
        let path = folder.path().join("shaders").join(built_in.name);
        let now = Instant::now();
        frame(&mut app, &mut watched)?;
        assert!(!give_back(app.world_mut(), now), "nothing was edited");

        std::fs::write(&path, "// wrong")?;
        assert_eq!(frame(&mut app, &mut watched)?.0, "// wrong");
        assert!(give_back(app.world_mut(), now));
        assert_eq!(frame(&mut app, &mut watched)?.0, built_in.source);
        // The edited pipeline may report more errors, but not for long.
        assert!(give_back(app.world_mut(), now + SETTLE));
        assert!(!give_back(app.world_mut(), now + SETTLE * 2));

        std::fs::write(&path, "// right")?;
        assert_eq!(frame(&mut app, &mut watched)?.0, "// right");
        Ok(())
    }
}
