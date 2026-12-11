use super::DeathProtection;
pub fn notice(value: &DeathProtection) -> String {
    let names: Vec<String> = value
        .consumed
        .iter()
        .map(|key| {
            key.strip_prefix("oteryn:blessing.")
                .unwrap_or(key)
                .split('_')
                .map(|word| {
                    let mut chars = word.chars();
                    chars.next().map_or_else(String::new, |first| {
                        first.to_uppercase().chain(chars).collect()
                    })
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    lfmt!(
        "Death — consumed: {}",
        if names.is_empty() {
            tr!("No blessings or Twist of Fate").into()
        } else {
            names.join(", ")
        }
    )
}

pub fn receipt_notice(
    value: &DeathProtection,
    report: Option<(oteryn_client_runtime::death_protection::DeathType, u64)>,
    occurrence: Option<oteryn_client_runtime::death_protection::DeathOccurrence>,
) -> String {
    use oteryn_client_runtime::death_protection::{DeathType, FinalBlowKind};
    use std::fmt::Write;

    let mut text = notice(value);
    if let Some((kind, experience)) = report {
        let kind = match kind {
            DeathType::Unknown => tr!("Unknown"),
            DeathType::Pve => tr!("PvE"),
            DeathType::Pvp => tr!("PvP"),
        };
        let _ = write!(
            text,
            "\n{}\n{}",
            lfmt!("Death type: {}", kind),
            lfmt!("Experience lost: {}", experience)
        );
    }
    if let Some(occurrence) = occurrence {
        let kind = match occurrence.final_blow {
            FinalBlowKind::Unattributed => tr!("Unattributed"),
            FinalBlowKind::Environment => tr!("Environment"),
            FinalBlowKind::Creature => tr!("Creature"),
            FinalBlowKind::Player => tr!("Player"),
        };
        let _ = write!(text, "\n{}", lfmt!("Final blow: {}", kind));
    }
    text
}
