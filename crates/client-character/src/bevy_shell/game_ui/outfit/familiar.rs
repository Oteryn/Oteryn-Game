//! Owned familiar choices and their server-confirmed selection.
use super::*;
use crate::play::PlayLink;
use oteryn_session::familiar::{Change, View};

#[derive(Clone)]
pub enum Control {
    Pick(String),
    Reload,
}

#[derive(Default)]
pub struct Editor {
    pub(super) enabled: bool,
    /// OK was pressed: the outfit follows once the server has answered the familiar.
    confirming: bool,
    requested: bool,
    pending: bool,
    view: Option<View>,
    draft: Option<String>,
    /// The familiar of an applied preset, until the owned ones are known.
    wanted: Option<String>,
    error: Option<&'static str>,
}

impl State {
    /// OK: a changed familiar is saved first, because both writes share one revision.
    pub(super) fn confirm(&mut self, link: &PlayLink) {
        if self.familiar.confirming {
            return;
        }
        if self.familiar.enabled && self.familiar.wanted.is_some() {
            // The familiar of the preset waits for the owned ones, and a refused read is repeated.
            self.familiar.requested &= self.familiar.pending;
            self.familiar.error = None;
            self.familiar.confirming = true;
            self.dirty = true;
            return;
        }
        if let Some(change) = self.familiar.change()
            && link.familiar_request(Some(change))
        {
            self.familiar.pending = true;
            self.familiar.confirming = true;
            self.dirty = true;
            return;
        }
        presets::accept(link, self.preset_riding);
    }

    pub(super) fn refresh_familiar(&mut self, link: &PlayLink) {
        let enabled = link.familiar_selected();
        if !enabled {
            if self.familiar.enabled {
                self.familiar = Editor::default();
                self.preview_familiar(None);
                self.dirty = true;
            }
            return;
        }
        self.dirty |= !self.familiar.enabled;
        self.familiar.enabled = true;
        if !self.familiar.requested && link.familiar_request(None) {
            self.familiar.requested = true;
            self.familiar.pending = true;
            self.dirty = true;
        }
        if self.familiar.requested
            && let Some(reply) = link.familiar_reply()
        {
            self.familiar.pending = false;
            let confirming = std::mem::take(&mut self.familiar.confirming);
            match reply {
                Ok(view) => {
                    let look = view.selected.as_ref().map(|choice| choice.look_type);
                    self.familiar.draft = view.selected.as_ref().map(|choice| choice.key.clone());
                    self.familiar.view = Some(view);
                    self.preview_familiar(look);
                    if let Some(key) = self.familiar.wanted.take() {
                        self.want_familiar(Some(&key));
                    }
                    if confirming {
                        self.confirm(link);
                    }
                }
                Err(message) => {
                    self.familiar.error = Some(message);
                    self.familiar.view = None;
                    self.familiar.draft = None;
                    if confirming {
                        // Told once; the next OK saves the outfit without the familiar.
                        self.familiar.wanted = None;
                    }
                    self.preview_familiar(None);
                }
            }
            self.dirty = true;
        }
    }

    /// Takes over the familiar of a preset, if this character owns it.
    pub(super) fn want_familiar(&mut self, key: Option<&str>) {
        self.familiar.wanted = None;
        let Some(key) = key else { return };
        let Some(view) = &self.familiar.view else {
            self.familiar.wanted = Some(key.to_owned());
            return;
        };
        let look = view
            .choices
            .iter()
            .find(|choice| choice.key == key)
            .map(|choice| choice.look_type);
        if look.is_some() {
            self.familiar.draft = Some(key.to_owned());
            self.preview_familiar(look);
        }
    }

    pub(super) fn preview_familiar(&mut self, look: Option<u32>) {
        self.gallery.set_familiar(look);
        self.playback.layers.familiar = look;
    }
}

impl Editor {
    pub(super) fn confirming(&self) -> bool {
        self.confirming
    }
    /// Why the familiar was refused; the outfit was not sent then.
    pub(super) fn error(&self) -> Option<&'static str> {
        self.error
    }
    /// The name in the window's familiar row.
    pub(super) fn chosen(&self) -> Option<String> {
        self.draft.as_deref().map(appearance_name)
    }
    /// The chosen familiar, or the one of an applied preset until the owned ones are known.
    pub(super) fn kept(&self) -> Option<&str> {
        self.draft.as_deref().or(self.wanted.as_deref())
    }
    /// Whether the server has said which familiars are owned.
    pub(super) fn known(&self) -> bool {
        self.view.is_some()
    }
    /// Whether another owned familiar than the one of a preset is chosen.
    pub(super) fn left(&self, key: &str) -> bool {
        self.view
            .as_ref()
            .is_some_and(|view| view.choices.iter().any(|choice| choice.key == key))
            && self.draft.as_deref() != Some(key)
    }
    fn change(&self) -> Option<Change> {
        let view = self.view.as_ref()?;
        let key = self.draft.as_ref()?;
        if view
            .selected
            .as_ref()
            .is_some_and(|choice| &choice.key == key)
        {
            return None;
        }
        Some(Change {
            root_revision: view.root_revision,
            key: key.clone(),
        })
    }
}

pub fn activate(control: &Control, link: &PlayLink, state: &mut State) {
    let editor = &mut state.familiar;
    if !editor.enabled || editor.pending || !link.appearance_panel().open {
        return;
    }
    match control {
        Control::Pick(key) => {
            let Some(choice) = editor
                .view
                .as_ref()
                .and_then(|view| view.choices.iter().find(|choice| &choice.key == key))
            else {
                return;
            };
            let look = choice.look_type;
            editor.draft = Some(key.clone());
            editor.wanted = None;
            state.preview_familiar(Some(look));
        }
        Control::Reload => {
            editor.requested = false;
            editor.error = None;
        }
    }
    state.dirty = true;
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    generation: u64,
    editor: &Editor,
    search: &str,
) {
    if !editor.enabled {
        return;
    }
    let status = if let Some(error) = editor.error {
        error
    } else if editor.pending && editor.view.is_some() {
        "Saving familiar…"
    } else if editor.pending || !editor.requested {
        "Loading owned familiars…"
    } else if editor
        .view
        .as_ref()
        .is_some_and(|view| view.choices.is_empty())
    {
        "No owned familiars"
    } else {
        "Owned familiars"
    };
    let title = commands
        .spawn(source::button_caption(caption(status), skin.font.clone()))
        .id();
    commands.entity(root).add_child(title);

    if let Some(view) = &editor.view {
        for choice in view
            .choices
            .iter()
            .filter(|choice| search::matches(&choice.key, search))
        {
            let label = if view.selected.as_ref() == Some(choice) {
                format!("{} ({})", appearance_name(&choice.key), caption("saved"))
            } else if editor.draft.as_ref() == Some(&choice.key) {
                format!("{} ({})", appearance_name(&choice.key), caption("selected"))
            } else {
                appearance_name(&choice.key)
            };
            let row = button(
                commands,
                skin,
                root,
                generation,
                Kind::Familiar(Control::Pick(choice.key.clone())),
                &label,
            );
            picture(commands, row, Some(choice.look_type));
        }
    } else if editor.error.is_some() {
        button(
            commands,
            skin,
            root,
            generation,
            Kind::Familiar(Control::Reload),
            "Reload familiars",
        );
    }
}
