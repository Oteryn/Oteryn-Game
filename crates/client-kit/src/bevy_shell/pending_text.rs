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
    app.init_resource::<FailedPastes>().add_systems(
        PostUpdate,
        (forget, apply_pastes.run_if(pasting))
            .chain()
            .in_set(EditableTextSystems)
            .before(apply_text_edits),
    );
}

fn forget(mut failed: ResMut<FailedPastes>) {
    failed.0.clear();
}

fn pastes(text: &EditableText) -> bool {
    text.pending_paste.is_some() || text.pending_edits.contains(&TextEdit::Paste)
}

fn pasting(fields: Query<&EditableText>) -> bool {
    fields.iter().any(pastes)
}

/// Applies the edits of each field that pastes, one paste at a time: the filter of a field can not
/// be asked, so only the text right before and right after a paste tells whether it was taken.
fn apply_pastes(world: &mut World) {
    let mut fields = world.query::<(Entity, &mut EditableText)>();
    // Taken from every field first, so that no step for one field applies the paste of another.
    let queued: Vec<_> = fields
        .iter_mut(world)
        .filter(|(_, text)| pastes(text))
        .map(|(field, mut text)| {
            let edits = std::mem::take(&mut text.pending_edits);
            (field, text.pending_paste.take(), edits)
        })
        .collect();
    for (field, carried, edits) in queued {
        if refuses(world, field, carried, edits) {
            world.resource_mut::<FailedPastes>().0.push(field);
        }
    }
}

/// Applies the edits up to the last paste and leaves the rest to Bevy. Returns whether a paste
/// was refused.
fn refuses(
    world: &mut World,
    field: Entity,
    carried: Option<ClipboardRead>,
    edits: Vec<TextEdit>,
) -> bool {
    let mut refused = false;
    let mut read = carried;
    let mut edits = edits.into_iter();
    loop {
        if let Some(read) = read.take() {
            match paste(world, field, read) {
                Some(taken) => refused |= !taken,
                // The edits behind it wait with it.
                None => break,
            }
        }
        match edits.next() {
            None => break,
            Some(TextEdit::Paste) => {
                // A copy or cut before the paste fills the clipboard first.
                if apply_queued(world, field)
                    && let Some(mut clipboard) = world.get_resource_mut::<Clipboard>()
                {
                    read = Some(clipboard.fetch_text());
                } else {
                    queue(world, field, TextEdit::Paste);
                    break;
                }
            }
            Some(edit) => queue(world, field, edit),
        }
    }
    for edit in edits {
        queue(world, field, edit);
    }
    refused
}

fn queue(world: &mut World, field: Entity, edit: TextEdit) {
    if let Some(mut text) = world.get_mut::<EditableText>(field) {
        text.queue_edit(edit);
    }
}

/// Whether the field has applied all that is queued for it.
fn apply_queued(world: &mut World, field: Entity) -> bool {
    world
        .get::<EditableText>(field)
        .is_none_or(|text| text.pending_edits.is_empty())
        || world.run_system_cached(apply_text_edits).is_ok()
}

/// Pastes into a field without queued edits. Returns whether the field took the text, or `None`
/// while the clipboard has not answered.
fn paste(world: &mut World, field: Entity, mut read: ClipboardRead) -> Option<bool> {
    let result = read.poll_result();
    let mut text = world.get_mut::<EditableText>(field)?;
    let pasted = match &result {
        None => {
            text.pending_paste = Some(read);
            return None;
        }
        Some(Err(_)) => return Some(false),
        Some(Ok(pasted)) => pasted.clone(),
    };
    let before = text.value().to_string();
    // The same text pasted over itself changes nothing either.
    let same = text.editor().selected_text() == Some(pasted.as_str());
    text.pending_paste = result.map(ClipboardRead::Ready);
    world.run_system_cached(apply_text_edits).ok()?;
    let text = world.get::<EditableText>(field)?;
    Some(pasted.is_empty() || same || text.value().to_string() != before)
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
