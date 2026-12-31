#[path = "tibia_codes.rs"]
mod tibia_codes;
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::wheel_allocation::presets::PresetBook;
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::sync::mpsc::UnboundedSender;
#[cfg(all(bevy_shell, any(test, feature = "test-support")))]
type TestPath = Box<dyn FnOnce() -> std::path::PathBuf>;

#[cfg(all(bevy_shell, any(test, feature = "test-support")))]
thread_local! {
    pub(in crate::play) static TEST_PATH: std::cell::RefCell<Option<TestPath>> = const { std::cell::RefCell::new(None) };
}

/// The one file of all characters, from before each had its own.
fn shared_path() -> Result<std::path::PathBuf, String> {
    #[cfg(all(bevy_shell, any(test, feature = "test-support")))]
    if let Some(resolve) = TEST_PATH.take() {
        return Ok(resolve());
    }
    Ok(crate::native_login::settings_path()?.with_file_name("wheel-presets.json"))
}

/// The presets of the character in play; the shared file while no character is known.
fn path(character: Option<[u8; 16]>) -> Result<std::path::PathBuf, String> {
    let shared = shared_path()?;
    let Some(character) = character else {
        return Ok(shared);
    };
    let own = shared.with_extension(format!("{:032x}.json", u128::from_be_bytes(character)));
    adopt(&shared, &own).map_err(|_| tr!("Cannot save presets").to_owned())?;
    Ok(own)
}

/// A character without a file starts with the presets of the shared one, which stays as it is
/// for the other characters.
fn adopt(shared: &Path, own: &Path) -> std::io::Result<()> {
    if own.exists() || !shared.exists() {
        return Ok(());
    }
    let _lock = crate::atomic_file::lock(own)?;
    if own.exists() {
        return Ok(());
    }
    crate::atomic_file::replace(own, &std::fs::read(shared)?, true)
}

#[cfg(bevy_shell)]
pub(in crate::play) fn submit_named(
    shared: &Arc<Mutex<Mailbox>>,
    mut mailbox: MutexGuard<'_, Mailbox>,
    action: usize,
    selected: String,
    load: Option<Load>,
) -> bool {
    match path(mailbox.wheel_character) {
        Ok(path) => {
            let mut write = PresetWrite::new(&mailbox, action, selected, path);
            if let Some(load) = &load {
                write.snapshot.preset_fields.clone_from(&load.written);
            }
            write.load = load;
            submit_shared(shared, mailbox, write, true);
            true
        }
        Err(message) => {
            mailbox.wheel.preset_feedback = message;
            false
        }
    }
}

/// The preset that becomes the draft once the write before it succeeded; until then, and when
/// the write fails, the draft stays as it is.
#[cfg(bevy_shell)]
#[derive(Debug)]
pub(in crate::play) struct Load {
    pub name: String,
    pub code: String,
    /// The name and the code the write takes; the fields of the window stay.
    pub written: [String; 2],
    /// The draft the player gave up. One changed since then stays.
    pub draft: [u16; 36],
}

#[cfg(bevy_shell)]
impl Load {
    fn apply(self, panel: &mut oteryn_client_ui::wheel_allocation::WheelPanel) {
        if panel.points != self.draft {
            return;
        }
        match panel.load_named_build(&self.code) {
            Ok(()) => {
                panel.diagram.reset_requested = false;
                panel.feedback = None;
                panel.preset_fields[0] = self.name;
            }
            Err(reason) => panel.preset_feedback = reason.into(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn submit(mailbox: &mut Mailbox, action: usize, path: &Path) {
    submit_at(mailbox, action, "", path);
}
fn submit_at(mailbox: &mut Mailbox, action: usize, selected: &str, path: &Path) {
    submit_panel(&mut mailbox.wheel, action, selected, path);
}

fn submit_panel(
    panel: &mut oteryn_client_ui::wheel_allocation::WheelPanel,
    action: usize,
    selected: &str,
    path: &Path,
) -> bool {
    let result: Result<(), &str> = (|| {
        match action {
            0 => {
                let book = update_book(path, |book| {
                    book.insert(&panel.preset_fields[0], &panel.named_build_code())?;
                    Ok(())
                })?;
                panel.preset_fields[0] = panel.preset_fields[0].trim().into();
                panel.preset_book = book;
                // The preset now wants the gems that lie in the vessels.
                panel.preset_vessels = panel
                    .vessel_board
                    .as_ref()
                    .filter(|board| panel.atelier_v2 && matches!(board.slots.len(), 8 | 12))
                    .map(|board| board.slots.iter().map(|slot| slot.gem).collect());
            }
            1 => {
                let code = panel
                    .preset_book
                    .named_code(panel.preset_fields[0].trim())
                    .ok_or(tr!("Select a saved preset name"))?;
                panel.load_named_build(&code)?;
                panel.diagram.reset_requested = false;
            }
            2 => {
                let book = update_book(path, |book| {
                    if book.remove(panel.preset_fields[0].trim()).is_none() {
                        return Err(tr!("Select a saved preset name"));
                    }
                    Ok(())
                })?;
                panel.preset_book = book;
                panel.preset_fields[0].clear();
            }
            3 => panel.preset_fields[1] = panel.build_code(),
            4 => {
                panel.preset_fields[1] =
                    panel.build_code().replacen("OW1:", "oteryn://wheel/v1/", 1)
            }
            5 => {
                let code = panel.preset_fields[1].trim().to_owned();
                import(panel, &code)?;
                panel.diagram.reset_requested = false;
            }
            // A new preset with the code of the second field; 9 replaces the preset's code.
            8 | 9 => {
                let [name, code] = panel.preset_fields.clone();
                let book = update_book(path, |book| {
                    if action == 8 && book.0.contains_key(name.trim()) {
                        return Err("A preset with that name already exists");
                    }
                    book.insert(&name, &code)
                })?;
                panel.preset_book = book;
            }
            7 => panel.preset_fields[1] = tibia_codes::export(panel)?,
            6 => {
                let name = panel.preset_fields[0].trim();
                let book = update_book(path, |book| {
                    if name != selected && book.0.contains_key(name) {
                        return Err("A preset with that name already exists");
                    }
                    let code = book.remove(selected).ok_or("Select a saved preset name")?;
                    book.insert(name, &code)?;
                    Ok(())
                })?;
                panel.preset_fields[0] = name.into();
                panel.preset_book = book;
            }
            _ => return Err(tr!("Unknown preset action")),
        }
        Ok(())
    })();
    if action == 6 && result.is_err() {
        panel.preset_fields[0] = selected.into();
    }
    let success = result.is_ok();
    panel.preset_feedback = result.map_or_else(str::to_owned, |()| {
        tr!("Preset updated. Loaded points are proposals; Save Wheel submits them.").into()
    });
    success
}
fn import(
    panel: &mut oteryn_client_ui::wheel_allocation::WheelPanel,
    code: &str,
) -> Result<(), &'static str> {
    if ["K0", "S0", "M0", "D0", "P0", "K1", "S1", "M1", "D1", "P1"]
        .iter()
        .any(|p| code.starts_with(p))
    {
        tibia_codes::import(panel, code)
    } else {
        panel.import_build(code)
    }
}
/// The points of a build code or URL as this client writes them, without touching the draft.
#[cfg(bevy_shell)]
pub(in crate::play) fn points_code(
    panel: &oteryn_client_ui::wheel_allocation::WheelPanel,
    code: &str,
) -> Result<String, &'static str> {
    let mut copy = panel.clone();
    import(&mut copy, code.trim())?;
    Ok(copy.build_code())
}
/// Whether the code is one of Tibia for a character of another vocation.
#[cfg(bevy_shell)]
pub(in crate::play) fn other_vocation(
    panel: &oteryn_client_ui::wheel_allocation::WheelPanel,
    code: &str,
) -> bool {
    points_code(panel, code) == Err(tibia_codes::OTHER_VOCATION)
}
fn update_book(
    path: &Path,
    edit: impl FnOnce(&mut PresetBook) -> Result<(), &'static str>,
) -> Result<PresetBook, &'static str> {
    let error = || tr!("Cannot save presets");
    let _lock = crate::atomic_file::lock(path).map_err(|_| error())?;
    let mut book = match PresetBook::load(path) {
        // The book API returns display text. These errors represent I/O or a future schema.
        Err(message)
            if [tr!("Cannot inspect presets"), tr!("Cannot read presets")].contains(&message) =>
        {
            return Err(message);
        }
        Err(message) if message == tr!("Unsupported preset version") => {
            // load has already bounded and decoded this document under the same lock.
            let bytes = std::fs::read(path).map_err(|_| error())?;
            let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| error())?;
            if value.get("version").is_some() {
                return Err(message);
            }
            crate::atomic_file::preserve_malformed(path).map_err(|_| error())?;
            PresetBook::default()
        }
        Err(_) => {
            crate::atomic_file::preserve_malformed(path).map_err(|_| error())?;
            PresetBook::default()
        }
        Ok(book) => book,
    };
    edit(&mut book)?;
    let bytes = book.encoded()?;
    crate::atomic_file::replace(path, &bytes, true).map_err(|_| error())?;
    Ok(book)
}

#[derive(Debug)]
pub(in crate::play) struct PresetWrite {
    snapshot: oteryn_client_ui::wheel_allocation::WheelPanel,
    action: usize,
    selected: String,
    path: std::path::PathBuf,
    #[cfg(bevy_shell)]
    load: Option<Load>,
}

impl PresetWrite {
    fn new(mailbox: &Mailbox, action: usize, selected: String, path: std::path::PathBuf) -> Self {
        Self {
            snapshot: mailbox.wheel.clone(),
            action,
            selected,
            path,
            #[cfg(bevy_shell)]
            load: None,
        }
    }
}

fn submit_shared(
    shared: &Arc<Mutex<Mailbox>>,
    mut mailbox: MutexGuard<'_, Mailbox>,
    mut write: PresetWrite,
    background: bool,
) {
    if !matches!(write.action, 0 | 2 | 6 | 8 | 9) {
        submit_at(&mut mailbox, write.action, &write.selected, &write.path);
        return;
    }
    if let Some(queue) = &mut mailbox.wheel_preset_writes {
        queue.push_back(write);
        return;
    }
    mailbox.wheel_preset_writes = Some(Default::default());
    drop(mailbox);

    let shared = shared.clone();
    let job = move || loop {
        let field = write.snapshot.preset_fields[0].clone();
        let success = submit_panel(
            &mut write.snapshot,
            write.action,
            &write.selected,
            &write.path,
        );
        let mut mailbox = lock(&shared);
        if success {
            mailbox.wheel.preset_book = write.snapshot.preset_book;
            if write.action == 0 && mailbox.wheel.preset_fields[0] == field {
                mailbox.wheel.preset_vessels = write.snapshot.preset_vessels;
            }
        }
        mailbox.wheel.preset_feedback = write.snapshot.preset_feedback;
        if mailbox.wheel.preset_fields[0] == field {
            mailbox.wheel.preset_fields[0] = write.snapshot.preset_fields[0].clone();
        }
        #[cfg(bevy_shell)]
        if success && let Some(load) = write.load.take() {
            load.apply(&mut mailbox.wheel);
        }
        match mailbox
            .wheel_preset_writes
            .as_mut()
            .and_then(|queue| queue.pop_front())
        {
            Some(next) => write = next,
            None => {
                mailbox.wheel_preset_writes = None;
                return;
            }
        }
    };
    #[cfg(bevy_shell)]
    if background {
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
        })
        .spawn(async move { job() })
        .detach();
        return;
    }
    #[cfg(not(bevy_shell))]
    let _ = background;
    job();
}

impl PlayLink {
    pub fn wheel_presets_request(&self, action: usize) {
        let character = lock(&self.mailbox).wheel_character;
        match path(character) {
            Ok(path) => {
                let mailbox = lock(&self.mailbox);
                let write = PresetWrite::new(&mailbox, action, String::new(), path);
                submit_shared(&self.mailbox, mailbox, write, cfg!(bevy_shell));
            }
            Err(message) => lock(&self.mailbox).wheel.preset_feedback = message,
        }
    }

    /// The character whose Wheel presets this session shows and saves.
    pub fn use_wheel_presets_of(&self, character: [u8; 16]) {
        lock(&self.mailbox).wheel_character = Some(character);
    }

    pub fn wheel_presets_open(&self) {
        open_shared(&self.mailbox, &self.commands);
    }
}
pub(in crate::play) fn window_open(mailbox: &Mailbox) -> bool {
    mailbox.wheel.presets_open && !mailbox.wheel_shutdown
}
pub(in crate::play) fn open_shared(
    shared: &Arc<Mutex<Mailbox>>,
    commands: &UnboundedSender<PlayCommand>,
) {
    let character = {
        let mailbox = lock(shared);
        if mailbox.wheel_shutdown || window_open(&mailbox) {
            return;
        }
        mailbox.wheel_character
    };
    let loaded = path(character).and_then(|path| PresetBook::load(&path).map_err(str::to_owned));
    {
        let mut mailbox = lock(shared);
        match loaded {
            Ok(book) => mailbox.wheel.preset_book = book,
            Err(message) => mailbox.wheel.preset_feedback = message,
        }
    }
    let _ = commands;
    lock(shared).wheel.presets_open = true;
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_n02.rs"]
mod e2e_n02;

#[cfg(any(test, feature = "test-support"))]
mod management_tests {
    use super::*;

    #[test]
    fn each_character_keeps_its_own_presets_and_starts_with_the_shared_ones()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let shared = root.path().join("wheel-presets.json");
        let (link, _, _) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        mailbox.wheel.preset_fields[0] = "Old".into();
        submit_at(&mut mailbox, 0, "", &shared);
        let before = std::fs::read(&shared)?;

        let own = |name: &str| shared.with_extension(format!("{name}.json"));
        let (first, second) = (own("first"), own("second"));
        adopt(&shared, &first)?;
        mailbox.wheel.preset_fields[0] = "Mine".into();
        submit_at(&mut mailbox, 0, "", &first);
        mailbox.wheel.preset_fields[0] = "Old".into();
        submit_at(&mut mailbox, 2, "", &first);
        // A later start does not bring a deleted preset back.
        adopt(&shared, &first)?;
        adopt(&shared, &second)?;
        let names = |path: &Path| -> Result<Vec<String>, &'static str> {
            Ok(PresetBook::load(path)?.0.into_keys().collect())
        };
        assert_eq!(names(&first)?, ["Mine"]);
        assert_eq!(names(&second)?, ["Old"]);
        assert_eq!(std::fs::read(&shared)?, before);
        Ok(())
    }

    #[test]
    fn review_3376_malformed_wheel_book_is_recovered_on_save()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("wheel.json");
        std::fs::write(&path, b"{")?;
        let (link, _, _) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        mailbox.wheel.preset_fields[0] = "Recovered".into();
        submit_at(&mut mailbox, 0, "", &path);
        assert!(PresetBook::load(&path).is_ok_and(|book| book.0.contains_key("Recovered")));
        Ok(())
    }

    #[test]
    fn c2d_versionless_wheel_book_is_recovered_on_save() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("wheel.json");
        std::fs::write(&path, b"{}")?;
        let (link, _, _) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        mailbox.wheel.preset_fields[0] = "Recovered".into();
        submit_at(&mut mailbox, 0, "", &path);
        assert!(PresetBook::load(&path).is_ok_and(|book| book.0.contains_key("Recovered")));
        assert_eq!(
            std::fs::read(path.with_added_extension("malformed"))?,
            b"{}"
        );
        Ok(())
    }

    #[test]
    fn wheel_presets_create_rename_delete_are_durable_and_collision_safe()
    -> Result<(), Box<dyn std::error::Error>> {
        let (link, _commands, _outbox) = crate::play::play_channel();
        let mut m = lock(&link.mailbox);
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("oteryn-gap38.json");
        m.wheel.points[14] = 7;
        m.wheel.preset_fields[0] = "Hunting".into();
        submit_at(&mut m, 0, "", &path);
        let code = m.wheel.build_code();
        assert_eq!(PresetBook::load(&path)?.0.get("Hunting"), Some(&code));
        m.wheel.points[14] = 9;
        m.wheel.preset_fields[0] = "Other".into();
        submit_at(&mut m, 0, "", &path);
        let before = m.wheel.preset_book.clone();
        submit_at(&mut m, 6, "Hunting", &path);
        assert_eq!(
            m.wheel.preset_feedback,
            "A preset with that name already exists"
        );
        assert_eq!(m.wheel.preset_book, before);
        assert_eq!(PresetBook::load(&path)?, before);
        m.wheel.preset_fields[0] = "  Bosses  ".into();
        submit_at(&mut m, 6, "Hunting", &path);
        assert_eq!(m.wheel.preset_fields[0], "Bosses");
        let loaded = PresetBook::load(&path)?;
        assert!(!loaded.0.contains_key("Hunting"));
        assert_eq!(loaded.0.get("Bosses"), Some(&code));
        assert_eq!(m.wheel.points[14], 9, "rename keeps the saved allocation");
        m.wheel.preset_fields[0] = " ".into();
        submit_at(&mut m, 6, "Bosses", &path);
        assert_eq!(m.wheel.preset_book, loaded);
        m.wheel.preset_fields[0] = "Failed write".into();
        submit_at(&mut m, 6, "Bosses", &path.join("not-a-directory"));
        assert_eq!(m.wheel.preset_book, loaded);
        assert_eq!(PresetBook::load(&path)?, loaded);
        m.wheel.preset_fields[0] = "Bosses".into();
        submit_at(&mut m, 2, "", &path);
        assert!(!PresetBook::load(&path)?.0.contains_key("Bosses"));
        std::fs::remove_file(path)?;
        Ok(())
    }
}
