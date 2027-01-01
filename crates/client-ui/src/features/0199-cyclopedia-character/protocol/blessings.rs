//! Self-only blessing details with a legacy ownership query when capability 503 is absent.
use super::{CyclopediaCharacterPanel, decode_store};
use oteryn_client_runtime::{
    cyclopedia_character::{CharacterTab, MAX_TAB_RESULT_BYTES, StoreSummary},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlessingsPanel {
    pub open: bool,
    pub details_selected: bool,
    pub details: Option<oteryn_client_runtime::cyclopedia_character::blessings_dialog::Snapshot>,
    pub(in crate::cyclopedia_character) details_pending: bool,
    ordinary_stale: bool,
    pub holdings_selected: bool,
    pub extended_holdings: Option<BlessingHoldings>,
    holdings_feedback: Option<&'static str>,
    pub pending: bool,
    pub snapshot: Option<StoreSummary>,
    pub feedback: Option<&'static str>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlessingHoldings {
    active: Vec<String>,
    rows: Vec<oteryn_client_runtime::cyclopedia_character::blessings_dialog::Holding>,
}

fn blessing_label(key: &str) -> String {
    key.strip_prefix("oteryn:blessing.")
        .unwrap_or(key)
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect::<String>()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}
impl BlessingsPanel {
    pub fn holdings(&self) -> Option<&[String]> {
        self.extended_holdings
            .as_ref()
            .map(|s| s.active.as_slice())
            .or_else(|| self.ordinary_holdings().filter(|_| !self.ordinary_stale))
    }

    /// How many of this blessing the character holds and has bought in the Store, when the
    /// server says so.
    pub fn copies(&self, key: &str) -> Option<(u8, u8)> {
        let rows = &self.extended_holdings.as_ref()?.rows;
        let row = rows.iter().find(|row| row.key == key);
        Some(row.map_or((0, 0), |row| (u8::from(row.held), row.store_copies)))
    }

    /// The server told which blessings are held, but not how many were bought in the Store.
    pub fn copies_refused(&self) -> bool {
        self.holdings_feedback.is_some()
    }

    /// The name of each blessing and how many were bought in the Store, once the server says so.
    pub fn store_copies(&self) -> Vec<(String, u8)> {
        self.extended_holdings
            .iter()
            .flat_map(|holdings| &holdings.rows)
            .map(|row| (blessing_label(&row.key), row.store_copies))
            .collect()
    }

    fn ordinary_holdings(&self) -> Option<&[String]> {
        self.details
            .as_ref()
            .map(|s| s.blessings.as_slice())
            .or_else(|| self.snapshot.as_ref().map(|s| s.blessings.as_slice()))
    }

    pub fn current_details(
        &self,
    ) -> Option<&oteryn_client_runtime::cyclopedia_character::blessings_dialog::Snapshot> {
        self.details.as_ref().filter(|_| !self.ordinary_stale)
    }

    pub fn text(&self) -> String {
        let mut text = String::from("Blessings / death protection\r\nCtrl+Alt+Shift+F12\r\n\r\n");
        if let Some(holdings) = self.holdings() {
            text.push_str(&format!("Owned blessings: {}\r\n", holdings.len()));
            if holdings.is_empty() {
                text.push_str("No blessings owned\r\n");
            }
            for key in holdings {
                let label = blessing_label(key);
                text.push_str(&format!("Owned: {label}\r\n"));
            }
            if self.current_details().is_none() {
                text.push_str("Loss percentages are unavailable; ownership does not imply full protection.\r\n");
            }
        } else if let Some(previous) = self.ordinary_holdings() {
            text.push_str("Current blessing ownership is unavailable. Last known blessings:\r\n");
            for key in previous {
                text.push_str(&format!("{}\r\n", blessing_label(key)));
            }
        } else {
            text.push_str("No server blessing state loaded\r\n");
        }
        if let Some(holdings) = &self.extended_holdings {
            for row in &holdings.rows {
                let label = blessing_label(&row.key);
                text.push_str(&format!("{label} · Store copies: {}\r\n", row.store_copies));
            }
        }
        if let Some(feedback) = self.holdings_feedback {
            text.push_str(feedback);
            text.push_str("\r\n");
        }
        if let Some(details) = self.current_details() {
            text.push_str(&format!(
                "Experience loss protection: {}%\r\nSkill/magic progress protection: {}%\r\n",
                details.experience_protection_percent, details.skill_protection_percent
            ));
            for (heading, body) in super::super::protection_cards(&details.forecast) {
                text.push_str(&format!("{heading}\r\n{body}\r\n"));
            }
            text.push_str(super::super::PROTECTION_NOTE);
            text.push_str("\r\nBlessing history (latest 20 recorded events, UTC)\r\n");
            if details.history.is_empty() {
                text.push_str("No recorded blessing events\r\n");
            }
            for entry in &details.history {
                let date = crate::house::format_ownership_date(entry.at_unix_ms as i64);
                text.push_str(&format!(
                    "{date} · {}: {}\r\n",
                    if entry.acquired {
                        "Acquired"
                    } else {
                        "Consumed on death"
                    },
                    entry
                        .blessings
                        .iter()
                        .map(|key| blessing_label(key))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        if self.pending {
            text.push_str(tr!("Waiting for the server\r\n"));
        }
        if let Some(feedback) = self.feedback {
            text.push_str(feedback);
        }
        text
    }
}
pub fn request_blessings(p: &mut CyclopediaCharacterPanel) -> Option<FeatureCommand> {
    if !p.selected || p.request_pending() {
        return None;
    }
    p.blessings.pending = true;
    p.blessings.details_pending = p.blessings.details_selected;
    p.blessings.feedback = None;
    Some(FeatureCommand {
        capability: 199,
        kind: 388,
        payload: if p.blessings.details_selected {
            vec![oteryn_client_runtime::cyclopedia_character::blessings_dialog::SELECTOR]
        } else {
            vec![CharacterTab::StoreSummary as u8, 0, 0, 20]
        },
    })
}
pub(super) fn apply(panel: &mut BlessingsPanel, result: &GatedCommandResult) -> bool {
    apply_reply(panel, panel.details_pending, result)
}

pub(in crate::cyclopedia_character) fn apply_reply(
    panel: &mut BlessingsPanel,
    details: bool,
    result: &GatedCommandResult,
) -> bool {
    panel.pending = false;
    panel.details_pending = false;
    panel.ordinary_stale = true;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = Some("The server refused the blessings query");
        return false;
    }
    if details {
        let Some(details) = crate::blessings_dialog::decode(&result.payload) else {
            panel.feedback = Some("Invalid blessings reply; refresh to retry");
            return false;
        };
        panel.details = Some(details);
        panel.snapshot = None;
        panel.ordinary_stale = false;
        panel.feedback = None;
        return true;
    }
    let Some(snapshot) = (result.payload.len() <= MAX_TAB_RESULT_BYTES)
        .then(|| decode_store(&result.payload))
        .flatten()
    else {
        panel.feedback = Some("Invalid blessings reply; refresh to retry");
        return false;
    };
    panel.snapshot = Some(snapshot);
    panel.details = None;
    panel.ordinary_stale = false;
    panel.feedback = None;
    true
}

pub fn apply_blessing_holdings(panel: &mut BlessingsPanel, result: &GatedCommandResult) {
    if !panel.pending || !panel.holdings_selected {
        return;
    }
    apply_holdings_reply(panel, result);
}

pub(in crate::cyclopedia_character) fn apply_holdings_reply(
    panel: &mut BlessingsPanel,
    result: &GatedCommandResult,
) {
    // A failed refresh must leave ownership to the ordinary blessings reply.
    panel.extended_holdings = None;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.holdings_feedback = Some("The server refused the blessing holdings query");
        return;
    }
    let Some(rows) = oteryn_client_runtime::cyclopedia_character::blessings_dialog::decode_holdings(
        &result.payload,
    ) else {
        panel.holdings_feedback = Some("Invalid blessing holdings reply; refresh to retry");
        return;
    };
    let active = rows
        .iter()
        .filter(|row| row.held)
        .map(|row| row.key.clone())
        .collect();
    panel.extended_holdings = Some(BlessingHoldings { active, rows });
    panel.holdings_feedback = None;
}
