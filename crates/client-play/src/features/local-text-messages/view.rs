#[cfg(bevy_shell)]
#[derive(Debug, Clone)]
pub struct LookMessage {
    pub receipt: u64,
    pub text: String,
}

#[cfg(bevy_shell)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Boosted,
    Hotkey,
    OfflineTraining,
    Private,
    System,
    Store,
}
#[cfg(bevy_shell)]
impl NoticeKind {
    pub fn visible(self, preferences: &crate::play::ReferencePreferences) -> bool {
        let p = preferences.game_window;
        match self {
            Self::Boosted => p.boosted_messages,
            Self::Hotkey => p.hotkey_messages,
            Self::OfflineTraining => p.offline_training_messages,
            Self::System => true,
            Self::Private => p.private_messages,
            Self::Store => p.store_messages,
        }
    }
}
/// The kind of a system line of the server: `login.lua` sends the boosted lines as
/// `MESSAGE_BOOSTED_CREATURE`.
#[cfg(bevy_shell)]
pub(in crate::play) fn system_kind(text: &str) -> NoticeKind {
    if text.starts_with("Today's boosted ") {
        NoticeKind::Boosted
    } else {
        NoticeKind::System
    }
}
#[cfg(bevy_shell)]
#[derive(Debug)]
pub struct WindowNotice {
    pub kind: NoticeKind,
    pub text: String,
    private_receipt: Option<u64>,
}
#[cfg(bevy_shell)]
impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn window_notice(&mut self, kind: NoticeKind, text: String) {
        // Each category contributes at most its newest notice between frames.
        self.window_notices.retain(|notice| notice.kind != kind);
        let private_receipt = (kind == NoticeKind::Private).then(|| {
            self.chat
                .received
                .wrapping_add(self.chat.pending_lines)
                .wrapping_add(1)
        });
        self.window_notices.push_back(WindowNotice {
            kind,
            text,
            private_receipt,
        });
    }
}
#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    /// Keeps a status line that the game window shows for the Server Log.
    pub fn record_status(&self, text: &str) {
        record_status(&mut crate::play::mailbox::lock(&self.mailbox), text);
    }

    /// A status line for the player over the game window.
    pub(in crate::play) fn system_notice(&self, message: String) {
        crate::play::mailbox::lock(&self.mailbox).window_notice(NoticeKind::System, message);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_window_notices(&self) -> std::collections::VecDeque<WindowNotice> {
        std::mem::take(&mut crate::play::mailbox::lock(&self.mailbox).window_notices)
    }
    pub fn take_screen_notices(
        &self,
        cursor: &mut Option<(u64, u64)>,
    ) -> (bool, std::collections::VecDeque<WindowNotice>) {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        let mut notices = std::mem::take(&mut mailbox.window_notices);
        let panel = &mailbox.chat;
        let previous = cursor.replace((panel.scope, panel.received));
        let reset = previous.is_none_or(|(scope, _)| scope != panel.scope);
        let received = previous
            .filter(|(scope, _)| *scope == panel.scope)
            .map_or(0, |(_, n)| n);
        let count = usize::try_from(panel.received.wrapping_sub(received)).unwrap_or(usize::MAX);
        let Some(receipt) = notices.iter().find_map(|notice| notice.private_receipt) else {
            return (reset, notices);
        };
        // Only a published receipt can be classified by the transcript's recipient metadata.
        let ahead = receipt.wrapping_sub(panel.received);
        if count == 0 || (1..=panel.pending_lines).contains(&ahead) {
            return (reset, notices);
        }
        let start = panel.lines.len().saturating_sub(count);
        let latest = panel.lines[start..]
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, line)| {
                if let oteryn_session::ChatLine::Private { speaker_name, text } = line
                    && panel
                        .recipients
                        .get(start + index)
                        .is_none_or(Option::is_none)
                    && !speaker_name.eq_ignore_ascii_case(&mailbox.party.own_character_name)
                    && panel.console.communication.visible(line)
                {
                    Some(format!("{speaker_name}: {text}"))
                } else {
                    None
                }
            });
        // Published history carries recipient metadata for the sender’s own echoes.
        notices.retain_mut(|notice| {
            if notice.kind != NoticeKind::Private {
                return true;
            }
            if let Some(text) = &latest {
                notice.text.clone_from(text);
                return true;
            }
            false
        });
        (reset, notices)
    }
    pub fn look_message(&self) -> Option<LookMessage> {
        crate::play::mailbox::lock(&self.mailbox)
            .screen_look
            .clone()
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayView {
    pub fn screen_message_controls(&self) -> (bool, bool, u64, u64) {
        let center =
            crate::play::feature_local_game_notifications::state::lock(&self.game_notifications.0);
        (
            center.banners_enabled,
            center.popups_enabled,
            self.game_notifications
                .0
                .screen_dismissals
                .load(std::sync::atomic::Ordering::Relaxed),
            self.message_namespace,
        )
    }
}

/// Keeps the answer to a use or a look for the Server Log. A refused look is a status line, not
/// something the player saw.
#[cfg(bevy_shell)]
pub(in crate::play) fn record_answer(
    mailbox: &mut crate::play::mailbox::Mailbox,
    action: oteryn_client_runtime::world_interaction::Action,
    text: &str,
) {
    let Some(told) = oteryn_client_ui::item_use::view::spoken(text) else {
        return;
    };
    if action == oteryn_client_runtime::world_interaction::Action::Look && told == text {
        record_look(mailbox, action, text);
        return;
    }
    record_status(mailbox, &oteryn_client_ui::localization::feedback(told));
}

/// A status line of the game window is also a line of the Server Log.
#[cfg(bevy_shell)]
fn record_status(mailbox: &mut crate::play::mailbox::Mailbox, text: &str) {
    let received = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    mailbox
        .chat
        .console
        .notices
        .push(oteryn_client_ui::chat::NoticeClass::Status, text, received);
}

#[cfg(bevy_shell)]
pub(in crate::play) fn record_look(
    mailbox: &mut crate::play::mailbox::Mailbox,
    action: oteryn_client_runtime::world_interaction::Action,
    text: &str,
) {
    if action != oteryn_client_runtime::world_interaction::Action::Look {
        return;
    }
    mailbox.look_receipt = mailbox.look_receipt.saturating_add(1);
    mailbox.screen_look = Some(LookMessage {
        receipt: mailbox.look_receipt,
        text: text.into(),
    });
    let received = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    mailbox
        .chat
        .console
        .notices
        .push(oteryn_client_ui::chat::NoticeClass::Look, text, received);
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
mod tests;

#[cfg(bevy_shell)]
#[derive(Debug, Default)]
pub(in crate::play) struct LootMessage {
    receipt: u64,
    items: Vec<oteryn_session::analyser_transport::AnalyserItemCount>,
    gold: u64,
    presented: bool,
    market_prices: std::collections::BTreeMap<u32, u64>,
}

#[cfg(bevy_shell)]
impl LootMessage {
    pub(in crate::play) fn record(
        &mut self,
        items: &[oteryn_session::analyser_transport::AnalyserItemCount],
        gold: u64,
    ) {
        self.receipt = self.receipt.wrapping_add(1);
        if std::mem::take(&mut self.presented) {
            self.items.clear();
            self.gold = 0;
        }
        use oteryn_session::analyser_transport::{
            MAX_ANALYSER_BATCH_FACTS, MAX_ANALYSER_LOOT_ITEMS,
        };
        let limit = MAX_ANALYSER_BATCH_FACTS * MAX_ANALYSER_LOOT_ITEMS;
        let surplus = (self.items.len() + items.len()).saturating_sub(limit);
        self.items.drain(..surplus.min(self.items.len()));
        self.items.extend_from_slice(items);
        if items.is_empty() {
            self.gold = self.gold.saturating_add(gold);
        }
    }
    pub(in crate::play) fn market_price(&mut self, id: u32, price: Option<u64>) {
        if let Some(price) = price {
            if self.market_prices.len() >= oteryn_client_ui::analyser::tracking::MAX_RECENT
                && !self.market_prices.contains_key(&id)
            {
                self.market_prices.pop_first();
            }
            self.market_prices.insert(id, price);
        } else {
            self.market_prices.remove(&id);
        }
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub fn loot_receipt(&self) -> u64 {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        mailbox.screen_loot.presented = true;
        mailbox.screen_loot.receipt
    }
    pub fn loot_values(&self) -> Vec<(String, u64)> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let mut values = Vec::new();
        for item in &mailbox.screen_loot.items {
            let id = item.item_type.get();
            let info = mailbox.analyser.item_info.get(&id);
            // A partial receipt is not a label. Wait for the item catalogue or
            // the authoritative corpse report rather than painting "14 × Item".
            let Some(name) = info.map(|info| info.name.trim()).filter(|name| {
                !name.is_empty()
                    && !name.starts_with('#')
                    && !name.eq_ignore_ascii_case("item")
                    && !name.eq_ignore_ascii_case("przedmiot")
            }) else {
                return Vec::new();
            };
            let worth = mailbox
                .analyser
                .loot_prices
                .get(&id)
                .copied()
                .or_else(|| info.map(|i| i.coin_worth).filter(|n| *n > 0))
                .or_else(|| mailbox.screen_loot.market_prices.get(&id).copied())
                .or_else(|| {
                    mailbox
                        .npc_shop
                        .live
                        .window
                        .offers
                        .iter()
                        .filter(|offer| {
                            offer.item_definition_ref == id
                                && offer.side == oteryn_session::NpcTradeSide::Sell
                        })
                        .map(|offer| u64::from(offer.unit_price))
                        .max()
                })
                .unwrap_or(0);
            let item_label = format!("{} × {name}", item.count);
            let item_label = if oteryn_client_ui::localization::current()
                == oteryn_client_ui::localization::Language::Pl
            {
                polish_loot_item(&item_label)
            } else {
                item_label
            };
            values.push((item_label, worth));
        }
        if mailbox.screen_loot.gold > 0 {
            let gold = mailbox.screen_loot.gold;
            let name = if oteryn_client_ui::localization::current()
                == oteryn_client_ui::localization::Language::Pl
            {
                polish_loot_item(&format!("{gold} gold coins"))
            } else {
                format!("{gold} gold")
            };
            values.push((name, 1));
        }
        values
    }
}

/// The source and the items of a personal loot report ("Loot of a rat: 3 gold coins.").
pub(in crate::play) fn loot_report(text: &str) -> Option<(&str, &str)> {
    text.strip_prefix("Loot of ")?
        .split_once(": ")
        .filter(|(source, items)| !source.is_empty() && !items.is_empty())
}

/// The server cuts a report that is too long for one status text after a comma; the next status
/// text goes on with the items.
pub fn loot_continues(text: &str) -> bool {
    text.ends_with(',')
}

/// Match only the personal server report grammar. Player speech and unknown
/// canonical item names must not be rewritten by generic substring matches.
#[cfg(bevy_shell)]
pub fn localized_loot(text: &str) -> Option<String> {
    let (source, items) = loot_report(text)?;
    if oteryn_client_ui::localization::current() != oteryn_client_ui::localization::Language::Pl {
        return Some(text.to_owned());
    }
    let source = source
        .strip_prefix("a ")
        .or_else(|| source.strip_prefix("an "))
        .unwrap_or(source);
    Some(format!("Łup ({source}): {}", polish_loot_items(items)))
}

/// The items of a further part of a cut report ("an ice rapier.").
#[cfg(bevy_shell)]
pub fn localized_loot_items(items: &str) -> String {
    if oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl {
        polish_loot_items(items)
    } else {
        items.to_owned()
    }
}

#[cfg(bevy_shell)]
fn polish_loot_items(items: &str) -> String {
    let list = items.trim_end_matches(['.', ',']);
    let names = list
        .split(", ")
        .map(polish_loot_item)
        .collect::<Vec<_>>()
        .join(", ");
    format!("{names}{}", &items[list.len()..])
}

#[cfg(bevy_shell)]
fn polish_loot_item(item: &str) -> String {
    if item == "nothing" {
        return "brak".into();
    }
    let (count, name) = match item.split_once(' ') {
        Some(("a" | "an", name)) => (None, name),
        Some((n, name)) if n.parse::<u64>().is_ok() => {
            (Some(n), name.strip_prefix("× ").unwrap_or(name))
        }
        _ => (None, item),
    };
    let forms = match name.to_ascii_lowercase().as_str() {
        "bone" | "bones" => ["kość", "kości", "kości"],
        "dagger" | "daggers" => ["sztylet", "sztylety", "sztyletów"],
        "short sword" | "short swords" => ["krótki miecz", "krótkie miecze", "krótkich mieczy"],
        "leather helmet" | "leather helmets" => {
            ["skórzany hełm", "skórzane hełmy", "skórzanych hełmów"]
        }
        "leather armor" | "leather armors" | "leather armour" | "leather armours" => {
            ["skórzana zbroja", "skórzane zbroje", "skórzanych zbroi"]
        }
        "simple arrow" | "simple arrows" => ["prosta strzała", "proste strzały", "prostych strzał"],
        "arrow" | "arrows" => ["strzała", "strzały", "strzał"],
        "gold coin" | "gold coins" => ["złota moneta", "złote monety", "złotych monet"],
        "platinum coin" | "platinum coins" => {
            ["platynowa moneta", "platynowe monety", "platynowych monet"]
        }
        "crystal coin" | "crystal coins" => [
            "kryształowa moneta",
            "kryształowe monety",
            "kryształowych monet",
        ],
        _ => return item.to_owned(),
    };
    let Some(n) = count else {
        return forms[0].to_owned();
    };
    let value = n.parse::<u64>().unwrap_or_default();
    let form = if value == 1 {
        0
    } else if (2..=4).contains(&(value % 10)) && !(12..=14).contains(&(value % 100)) {
        1
    } else {
        2
    };
    format!("{n} {}", forms[form])
}
