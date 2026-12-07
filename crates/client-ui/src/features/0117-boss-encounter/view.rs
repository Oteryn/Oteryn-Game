use super::BossEncounterPanel;
use std::{borrow::Cow, fmt::Write};

pub fn catalogue_boss_name<'a>(panel: &'a BossEncounterPanel, key: &str) -> Option<&'a str> {
    let name = panel.boss_names.get(key).or_else(|| {
        let room = key.strip_prefix("oteryn:boss.")?;
        panel
            .boss_names
            .get(&format!("oteryn:creature.{room}"))
            .or_else(|| {
                let soul_war_room = oteryn_client_runtime::boss_encounter::soul_war_room_key;
                if soul_war_room(key).is_some() {
                    panel.boss_names.iter().find_map(|(creature, name)| {
                        (soul_war_room(creature) == Some(key)).then_some(name)
                    })
                } else {
                    None
                }
            })
    })?;
    (!name.trim().is_empty()).then_some(name.as_str())
}

/// Use the server display name when known, and a readable label derived from the key otherwise.
pub fn boss_label<'a>(panel: &'a BossEncounterPanel, key: &str) -> Cow<'a, str> {
    if let Some(name) = catalogue_boss_name(panel, key) {
        return Cow::Borrowed(name);
    }
    let label = key.rsplit([':', '.', '/']).next().unwrap_or(key);
    let mut fallback = String::new();
    for word in label.split(['_', '-']).filter(|word| !word.is_empty()) {
        if !fallback.is_empty() {
            fallback.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            fallback.extend(first.to_uppercase());
            fallback.push_str(chars.as_str());
        }
    }
    if fallback.is_empty() {
        Cow::Borrowed(tr!("Unknown boss"))
    } else {
        Cow::Owned(fallback)
    }
}

#[must_use]
pub fn panel_text(panel: &BossEncounterPanel) -> String {
    let mut text = String::from(tr!("Boss encounter / Bosstiary (Ctrl+Shift+J)\n"));
    if let Some(page) = &panel.snapshot {
        let _ = lwriteln!(
            text,
            "Boss points: {}\nServer time: {}",
            page.points,
            page.now
        );
        if let Some(taints) = page.taints {
            let _ = lwriteln!(text, "Soul War taints: {}", taints.soul_war);
            let _ = lwriteln!(
                text,
                "Rotten Blood taints: {}; final taint: {}",
                taints.rotten_blood,
                if taints.rotten_blood_final {
                    "yes"
                } else {
                    "no"
                }
            );
            text.push_str(tr!("Rotten Blood bosses defeated:"));
            for (index, name) in [
                tr!("Ichgahal"),
                tr!("Murcion"),
                tr!("Vemiath"),
                tr!("Chagorz"),
            ]
            .iter()
            .enumerate()
            {
                if taints.rotten_blood_flags & (1 << index) != 0 {
                    let _ = write!(text, " {name}");
                }
            }
            if taints.rotten_blood_flags == 0 {
                text.push_str(" none");
            }
            text.push('\n');
        }
        if page.cooldowns.is_empty() && page.progress.is_empty() {
            text.push_str(tr!("No boss records on this page\n"));
        }
        if page.cooldown_next.is_some() || page.progress_next.is_some() {
            text.push_str(tr!("More records: Next page\n"));
        }
    } else {
        text.push_str(tr!("No server snapshot loaded\n"));
    }
    text.push_str(&super::browser_text(panel));
    if let Some((unlocked, selected)) = panel.hazard {
        let gauge: String = (1..=12)
            .map(|level| {
                if level <= selected {
                    '■'
                } else if level <= unlocked {
                    '□'
                } else {
                    '×'
                }
            })
            .collect();
        let _ = lwriteln!(
            text,
            "\nHazard [{gauge}]\nSelected level {selected} of {unlocked} unlocked",
            gauge = gauge,
            selected = selected,
            unlocked = unlocked
        );
        if panel.fields[0].is_empty() {
            text.push_str("Choose a boss from the browser before entering.\n");
        } else {
            let _ = writeln!(text, "Enter {} at hazard {selected}", panel.fields[0]);
        }
        text.push_str(tr!("Use Lower/Raise hazard to choose an unlocked level, then Enter for the selected boss.\nEntry and cooldown eligibility are confirmed by the server.\n"));
    } else {
        text.push_str(tr!(
            "Query hazard to load unlocked levels before choosing an encounter.\n"
        ));
    }
    if let Some(slots) = &panel.slots {
        for (index, boss) in slots.bosses.iter().enumerate() {
            let state = if slots.unlocked & (1 << index) == 0 {
                tr!("Locked")
            } else if boss.is_empty() {
                tr!("Empty")
            } else {
                boss
            };
            let _ = lwriteln!(text, "Slot {}: {state}", index + 1, state = state);
        }
        let _ = lwriteln!(
            text,
            "Confirmed bonus: {} | Points: {} | Removal fee: {} gold | Ready at: {}",
            slots.bonus,
            slots.points,
            slots.remove_fee,
            slots.ready_at_ms
        );
    }
    text.push_str(&super::slot_text(panel));
    let _ = writeln!(text, "{}", panel.summary);
    if panel.pending {
        text.push_str(tr!("Waiting for the server\n"));
    }
    if let Some(feedback) = panel.feedback {
        let _ = writeln!(text, "{feedback}");
    }
    text
}

/// A countdown is presentation only; refreshing confirms availability with the server.
pub fn cooldown_text(panel: &BossEncounterPanel, elapsed_ms: u64) -> String {
    let mut out = String::from(tr!("Boss cooldown tracker — Ctrl+Alt+Shift+J\r\n"));
    if !panel.selected {
        out.push_str(tr!("Feature unavailable in this session\r\n"));
        return out;
    }
    if let Some(snapshot) = &panel.snapshot {
        if snapshot.cooldowns.is_empty() {
            out.push_str(tr!("No cooldown records on this page\r\n"));
        }
        let mut cooldowns: Vec<_> = snapshot.cooldowns.iter().collect();
        cooldowns.sort_by(|(a_key, a_deadline), (b_key, b_deadline)| {
            a_deadline.cmp(b_deadline).then_with(|| a_key.cmp(b_key))
        });
        for (key, deadline) in cooldowns {
            let key = boss_label(panel, key);
            let remaining = deadline
                .saturating_sub(snapshot.now)
                .saturating_sub(elapsed_ms);
            if remaining == 0 {
                let _ = lwrite!(out, "{key}: Ready — refresh to confirm\r\n", key = key);
            } else {
                let _ = lwrite!(
                    out,
                    "{key}: {remaining} ms remaining\r\n",
                    key = key,
                    remaining = remaining
                );
            }
        }
        if snapshot.cooldown_next.is_some() || snapshot.progress_next.is_some() {
            out.push_str(tr!("More records available: Next page\r\n"));
        }
    } else {
        out.push_str(tr!("Refresh to load server cooldowns\r\n"));
    }
    if panel.pending {
        out.push_str(tr!("Waiting for the server\r\n"));
    }
    if let Some(feedback) = panel.feedback {
        out.push_str(feedback);
    }
    out
}
