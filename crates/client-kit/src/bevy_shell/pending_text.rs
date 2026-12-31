//! One rule for whether a text field still has typed text on its way, and which paste failed.
use crate::play::PlayLink;
use bevy::{
    clipboard::{Clipboard, ClipboardRead},
    prelude::*,
    text::{EditableText, EditableTextSystems, TextEdit, apply_text_edits},
};

/// Whether typed text is still queued. A field that loses the focus queues an IME clear; that
/// is no typed text, so it must not refuse or disable the button that took the focus.
pub fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(|edit| edit.is_destructive() && *edit != TextEdit::clear_ime_compose())
}

/// The fields whose last paste the clipboard or the field itself refused: a field takes no paste
/// that is too long for it or has a character it does not allow. Bevy drops such a paste like a
/// finished edit and keeps the text it should have replaced, so a request that waited for it must
/// not go.
#[derive(Resource, Default)]
pub struct FailedPastes(Vec<Entity>);
impl FailedPastes {
    pub fn contains(&self, field: Entity) -> bool {
        self.0.contains(&field)
    }
}

/// The pastes that Bevy applies in this frame, with the field as it was before.
#[derive(Resource, Default)]
struct Pastes(Vec<Pasted>);
struct Pasted {
    field: Entity,
    text: String,
    before: String,
    selected: Option<String>,
    /// Nothing else changes the text in this frame.
    alone: bool,
}
impl Pasted {
    fn new(field: Entity, text: String, editor: &EditableText) -> Self {
        let edited = editor.pending_edits.iter().any(|edit| {
            edit.is_destructive()
                && *edit != TextEdit::clear_ime_compose()
                && *edit != TextEdit::Paste
        });
        Self {
            field,
            text,
            before: editor.value().to_string(),
            selected: editor.editor().selected_text().map(str::to_owned),
            alone: !edited,
        }
    }

    /// Whether the field dropped the paste. The filter of a field can not be asked, so its text
    /// tells: a paste that was taken stands in it.
    fn refused(&self, after: &str) -> bool {
        if self.text.is_empty() {
            return false;
        }
        if self.alone {
            // The same text pasted over itself changes nothing either.
            return after == self.before
                && self.text != self.before
                && self.selected.as_ref() != Some(&self.text);
        }
        !after.contains(&self.text)
    }
}

/// Tells the player why nothing was sent.
pub fn paste_failed(link: &PlayLink) {
    link.local_persistence_notice(
        crate::bevy_shell::gameplay_dialogs::popup::context_caption(
            "Could not paste from the clipboard, so nothing was sent",
            "Nie udało się wkleić tekstu ze schowka, więc nic nie wysłano",
        )
        .into(),
    );
}

pub fn install(app: &mut App) {
    app.init_resource::<FailedPastes>()
        .init_resource::<Pastes>()
        .add_systems(
            PostUpdate,
            (
                watch.before(EditableTextSystems),
                refused.in_set(EditableTextSystems).after(apply_text_edits),
            ),
        );
}

/// Reads the paste ahead of Bevy and leaves the field as it was.
fn watch(
    mut failed: ResMut<FailedPastes>,
    mut pastes: ResMut<Pastes>,
    mut fields: Query<(Entity, &mut EditableText)>,
    mut clipboard: Option<ResMut<Clipboard>>,
) {
    failed.0.clear();
    pastes.0.clear();
    for (field, mut text) in &mut fields {
        if text.pending_paste.is_some() {
            let Some(mut read) = text.pending_paste.take() else {
                continue;
            };
            match read.poll_result() {
                Some(result) => {
                    match &result {
                        Ok(pasted) => pastes.0.push(Pasted::new(field, pasted.clone(), &text)),
                        Err(_) => failed.0.push(field),
                    }
                    text.pending_paste = Some(ClipboardRead::Ready(result));
                }
                None => {
                    text.pending_paste = Some(read);
                    continue;
                }
            }
        }
        // A copy or cut before the paste fills the clipboard first.
        let paste = text
            .pending_edits
            .iter()
            .find(|edit| matches!(edit, TextEdit::Copy | TextEdit::Cut | TextEdit::Paste));
        if matches!(paste, Some(TextEdit::Paste))
            && let Some(clipboard) = &mut clipboard
        {
            match clipboard.fetch_text().poll_result() {
                Some(Ok(pasted)) => pastes.0.push(Pasted::new(field, pasted, &text)),
                Some(Err(_)) => failed.0.push(field),
                None => {}
            }
        }
    }
}

/// Finds the pastes that the fields did not take, before anything reads the edited text.
fn refused(
    mut failed: ResMut<FailedPastes>,
    mut pastes: ResMut<Pastes>,
    fields: Query<&EditableText>,
) {
    for pasted in pastes.0.drain(..) {
        if let Ok(text) = fields.get(pasted.field)
            && text.pending_paste.is_none()
            && !text.pending_edits.contains(&TextEdit::Paste)
            && pasted.refused(&text.value().to_string())
        {
            failed.0.push(pasted.field);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const RETRIED: &str = "keeps the request and retries it, so the IME clear costs one frame";
    /// Files that may ask `is_destructive` themselves, how often, and why no click is lost.
    const ALLOWED: [(&str, usize, &str); 17] = [
        ("account_services/commerce.rs", 1, RETRIED),
        ("game_ui/analyser.rs", 1, RETRIED),
        ("game_ui/analyser/tracker.rs", 1, RETRIED),
        ("game_ui/chat/submission.rs", 1, RETRIED),
        ("game_ui/feature_dialogs/submission.rs", 1, RETRIED),
        ("game_ui/feature_forms.rs", 1, RETRIED),
        ("game_ui/hud/vip/input.rs", 1, RETRIED),
        ("game_ui/inventory/amount/input.rs", 2, RETRIED),
        ("game_ui/journal/submission.rs", 1, RETRIED),
        ("game_ui/minimap/markers.rs", 1, RETRIED),
        ("game_ui/npc_shop/submission.rs", 1, RETRIED),
        ("game_ui/party/rename.rs", 1, RETRIED),
        ("game_ui/stash.rs", 1, RETRIED),
        ("game_ui/stash/filters.rs", 1, RETRIED),
        ("game_ui/store/actions.rs", 1, RETRIED),
        ("game_ui/team_finder.rs", 1, RETRIED),
        ("login/submission.rs", 1, RETRIED),
    ];

    fn sources(folder: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                sources(&path, found)?;
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
        Ok(())
    }

    #[test]
    fn only_typed_text_counts_as_editing() {
        for (edit, expected) in [
            (TextEdit::Insert("a".into()), true),
            (TextEdit::Backspace, true),
            (TextEdit::Paste, true),
            (TextEdit::ImeCommit { value: "a".into() }, true),
            (TextEdit::clear_ime_compose(), false),
            (TextEdit::CollapseSelection, false),
        ] {
            let mut text = EditableText::new("");
            text.queue_edit(TextEdit::clear_ime_compose());
            text.queue_edit(edit.clone());
            assert_eq!(editing(&text), expected, "{edit:?}");
        }
    }

    #[test]
    fn fields_ask_the_shared_rule_whether_text_is_queued() -> TestResult {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut shells = vec![root.join("apps/client/src/bevy_shell")];
        for entry in std::fs::read_dir(root.join("crates"))? {
            let shell = entry?.path().join("src/bevy_shell");
            if shell.is_dir() {
                shells.push(shell);
            }
        }
        assert!(shells.len() > 7, "the client packages moved");
        let mut found = BTreeMap::new();
        for shell in shells {
            let mut files = Vec::new();
            sources(&shell, &mut files)?;
            for file in files {
                let name = file
                    .strip_prefix(&shell)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let uses = std::fs::read_to_string(&file)?
                    .matches("is_destructive")
                    .count();
                if uses > 0 && name != "pending_text.rs" {
                    *found.entry(name).or_default() += uses;
                }
            }
        }
        let allowed: BTreeMap<_, _> = ALLOWED
            .iter()
            .map(|(name, uses, _)| ((*name).to_owned(), *uses))
            .collect();
        assert_eq!(
            found, allowed,
            "use `pending_text::editing`; a plain `is_destructive` loses the click that ends \
             typing, unless the request is kept and retried: then list it with that reason"
        );
        Ok(())
    }
}
