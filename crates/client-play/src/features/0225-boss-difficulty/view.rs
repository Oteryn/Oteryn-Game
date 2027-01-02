use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::boss_difficulty::BossDifficultyPanel;

fn context_text(panel: &BossDifficultyPanel) -> String {
    panel
        .context
        .map(|id| id.iter().map(|byte| format!("{byte:02x}")).collect())
        .unwrap_or_default()
}
impl PlayLink {
    #[must_use]
    pub fn boss_difficulty_panel(&self) -> BossDifficultyPanel {
        lock(&self.mailbox).boss_difficulty.clone()
    }
}
#[path = "native.rs"]
pub(in crate::play) mod native;

/// Boss difficulty selection for the shared frontend; the difficulty list is a number field.
pub(in crate::play) fn form(_link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use oteryn_client_ui::boss_difficulty::{Intent, panel_text};
    crate::play::feature_0115_mail::view::form::Form {
        title: tr!("Boss difficulty"),
        labels: &["Boss id", "Server context (automatic)", "Difficulty"],
        buttons: &["Open", "Preview", "Start", "Cancel"],
        snapshot: |mailbox| {
            let panel = &mailbox.boss_difficulty;
            let levels = native::difficulty_levels(panel.reply.as_ref());
            let text = format!(
                "Difficulty {}-{}\n{}",
                levels.start(),
                levels.end(),
                panel_text(panel)
            );
            (
                panel.open,
                panel.pending,
                vec![
                    panel.boss_key.clone(),
                    context_text(panel),
                    panel.difficulty.to_string(),
                ],
                text,
            )
        },
        set_open: |mailbox, value| mailbox.boss_difficulty.open = value,
        submit: |mailbox, commands, action, values| {
            use crate::play::feature_0115_mail::view::form::field;
            let intent = match action {
                0 => Intent::Open,
                1 => Intent::Preview,
                2 => Intent::Start,
                3 => Intent::Cancel,
                _ => return,
            };
            let panel = &mut mailbox.boss_difficulty;
            let context = context_text(panel);
            if let Some(command) = native::submit(
                panel,
                intent,
                field(&values, 0),
                &context,
                field(&values, 2),
            ) && commands
                .send(crate::combat_input::PlayCommand::Feature(command))
                .is_err()
            {
                mailbox.boss_difficulty.pending = false;
                mailbox.boss_difficulty.feedback = Some(tr!("The session has ended"));
            }
        },
    }
}
