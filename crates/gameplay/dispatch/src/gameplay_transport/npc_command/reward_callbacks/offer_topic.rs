//! Source offers can explicitly restart a prompt from any conversation topic.
use super::{ComposedFreshAdmission, GameSessionId};
use super::{Offer, quest_dialogue::Context};

impl Offer {
    pub(in crate::gameplay_transport::npc_command) fn cyclops_service_message(text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        SMITH_SERVICES
            .cyclops_services
            .iter()
            .any(|word| super::crystal_keyword(&lower, word))
    }

    pub(super) fn matches_topic(&self, current: u16) -> bool {
        self.exclude_topic != Some(current) && (self.any_topic || self.topic == current)
    }
}

pub(super) const CYCLOPS: &str = crate::gameplay_transport::npc_command::A_SWEATY_CYCLOPS;

/// Crystal checks the unlocked smithing branches before the amulet service.
pub(super) fn keyword(text: &str, unlocked: bool) -> &str {
    SMITH_SERVICES
        .cyclops_services
        .into_iter()
        .find(|word| {
            (unlocked || SMITH_SERVICES.always.contains(word)) && super::crystal_keyword(text, word)
        })
        .unwrap_or(text)
}

pub(super) fn waiting_reply(remaining: i64) -> String {
    let mut parts = Vec::new();
    for (value, unit) in [
        (remaining / 3600, "hour"),
        (remaining % 3600 / 60, "minute"),
    ] {
        if value > 0 {
            let plural = if value == 1 { "" } else { "s" };
            parts.push(format!("{value} {unit}{plural}"));
        }
    }
    let time = if parts.is_empty() {
        SMITH_SERVICES.short_time.into()
    } else {
        parts.join(" and ")
    };
    SMITH_SERVICES.reply.replace("{time}", &time)
}

/// An admitted service entering at topic zero supersedes the previous quote.
pub(super) fn retire_cyclops_offer(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    context: &Context,
    text: &str,
) -> Option<()> {
    if context.2 != CYCLOPS {
        return Some(());
    }
    if matches!(
        text,
        "forge royal steel"
            | "dragon slayer trial"
            | "dragon slayer report"
            | "forging friendship"
            | "deliver skirts"
    ) {
        let mut sessions = admission.states.npc_conversations.sessions.lock().ok()?;
        let state = &mut sessions.get_mut(&session)?.quest_dialogue;
        if !state.retire_for_source(context) {
            return None;
        }
    }
    Some(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SmithServices<'a> {
    cyclops_services: [&'a str; 8],
    always: [&'a str; 4],
    reply: &'a str,
    short_time: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static SMITH_SERVICES: std::sync::LazyLock<SmithServices<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/npcs/cyclops-services.json"
        ))
        .expect("invalid cyclops-services content")
    });

#[test]
fn loads_smith_services() {
    assert!(
        SMITH_SERVICES
            .always
            .iter()
            .all(|word| SMITH_SERVICES.cyclops_services.contains(word))
    );
}
