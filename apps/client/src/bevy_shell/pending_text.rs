//! One rule for whether a text field still has typed text on its way.
use bevy::text::{EditableText, TextEdit};

/// Whether typed text is still queued. A field that loses the focus queues an IME clear; that
/// is no typed text, so it must not refuse or disable the button that took the focus.
pub(super) fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(|edit| edit.is_destructive() && *edit != TextEdit::clear_ime_compose())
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
    const DRAFT: &str = "keeps the request and retries it; also counts edits of the draft";
    /// Files that may ask `is_destructive` themselves, how often, and why no click is lost.
    const ALLOWED: [(&str, usize, &str); 24] = [
        ("account_services/commerce.rs", 1, RETRIED),
        ("game_ui/analyser.rs", 1, RETRIED),
        ("game_ui/analyser/tracker.rs", 1, RETRIED),
        ("game_ui/chat/submission.rs", 1, RETRIED),
        ("game_ui/cyclopedia.rs", 1, DRAFT),
        ("game_ui/cyclopedia_items.rs", 2, RETRIED),
        ("game_ui/cyclopedia_map.rs", 1, RETRIED),
        ("game_ui/cyclopedia_tracker.rs", 1, RETRIED),
        ("game_ui/feature_dialogs/submission.rs", 1, RETRIED),
        ("game_ui/feature_forms.rs", 1, RETRIED),
        ("game_ui/highscores.rs", 1, RETRIED),
        ("game_ui/houses.rs", 1, RETRIED),
        ("game_ui/hud/vip/input.rs", 1, RETRIED),
        ("game_ui/inventory/amount/input.rs", 2, RETRIED),
        ("game_ui/journal/submission.rs", 1, RETRIED),
        ("game_ui/market/actions.rs", 1, RETRIED),
        ("game_ui/market/purchase.rs", 1, RETRIED),
        ("game_ui/minimap/markers.rs", 1, RETRIED),
        ("game_ui/npc_shop/submission.rs", 1, RETRIED),
        ("game_ui/party/rename.rs", 1, RETRIED),
        ("game_ui/stash.rs", 2, RETRIED),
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
        let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bevy_shell");
        let mut files = Vec::new();
        sources(&shell, &mut files)?;
        let mut found = BTreeMap::new();
        for file in files {
            let name = file
                .strip_prefix(&shell)?
                .to_string_lossy()
                .replace('\\', "/");
            let uses = std::fs::read_to_string(&file)?
                .matches("is_destructive")
                .count();
            if uses > 0 && name != "pending_text.rs" {
                found.insert(name, uses);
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
