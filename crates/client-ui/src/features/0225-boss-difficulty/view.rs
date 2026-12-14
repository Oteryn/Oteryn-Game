use super::BossDifficultyPanel;
use oteryn_client_runtime::boss_difficulty::{Refusal, Reply};
#[must_use]
pub fn panel_text(p: &BossDifficultyPanel) -> String {
    let state = match &p.reply {
        Some(Reply::Window {
            boss_key,
            content_revision,
            selected_difficulty,
            unlocked_max: 0,
            ..
        }) => lfmt!(
            "Boss: {boss_key}\nRevision: {content_revision}\nSelected difficulty: {selected_difficulty}",
            boss_key = boss_key,
            content_revision = content_revision,
            selected_difficulty = selected_difficulty
        ),
        Some(Reply::Window {
            boss_key,
            content_revision,
            selected_difficulty,
            personal_highest,
            unlocked_max,
            maximum_difficulty,
            ..
        }) => lfmt!(
            "Boss: {boss_key}\nRevision: {content_revision}\nSelected difficulty: {selected_difficulty}\nPersonal highest: {personal_highest}\nUnlocked difficulty: {unlocked_max} / {maximum_difficulty}",
            boss_key = boss_key,
            content_revision = content_revision,
            selected_difficulty = selected_difficulty,
            personal_highest = personal_highest,
            unlocked_max = unlocked_max,
            maximum_difficulty = maximum_difficulty
        ),
        Some(Reply::Closed { .. }) => tr!("Difficulty window closed by server").into(),
        Some(Reply::Refused { reason, .. }) => refusal_text(*reason).into(),
        None => tr!("Enter a boss id and open its server window").into(),
    };
    let state = match &p.pity {
        Some(pity) => format!(
            "{state}\n{}",
            crate::boss_difficulty_pity::tracker_text(pity)
        ),
        None => state,
    };
    match p.feedback {
        Some(f) => format!("{state}\n{f}"),
        None => state,
    }
}

pub(super) fn refusal_text(reason: Refusal) -> &'static str {
    match reason {
        Refusal::NoAcceptedProfile => {
            tr!("Your character has no accepted boss difficulty profile")
        }
        Refusal::ContextClosed => tr!("This boss difficulty window is already closed"),
        Refusal::ContextMissing => tr!("Open a new boss difficulty window first"),
        Refusal::ContentChanged => {
            tr!("Boss content changed. Open the difficulty window again")
        }
        Refusal::BossUnavailable => tr!("This boss is unavailable for difficulty selection"),
        Refusal::ReplayConflict => {
            tr!("This action conflicts with an earlier difficulty request")
        }
        Refusal::DifficultyLocked => tr!("You have not unlocked this difficulty"),
        Refusal::AdmissionRefused => tr!("You could not enter the boss encounter"),
    }
}
