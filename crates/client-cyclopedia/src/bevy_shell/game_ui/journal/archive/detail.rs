//! The information table of the chosen spell.
use super::{super::labels::caption, Spell};
use crate::play::feature_0287_actor_spell_catalog::view::{SPELLBOOK_GROUPS, SPELLBOOK_VOCATIONS};
use oteryn_client_ui::server_info::SpellInfo;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Detail {
    /// The place in the sheet of spell pictures.
    pub icon: Option<u8>,
    pub name: String,
    pub words: String,
    /// Captions and values in OTClient's order, then what only this server sends.
    pub rows: Vec<(&'static str, String)>,
    pub note: String,
}

impl Detail {
    pub fn of(spell: &Spell, info: Option<&SpellInfo>) -> Self {
        let entry = &spell.entry;
        let mut rows = Vec::new();
        let vocations = vocations(spell.vocations);
        if !vocations.is_empty() {
            rows.push(("Vocation", vocations));
        }
        if !entry.cooldown_groups.is_empty() {
            let groups: Vec<_> = entry
                .cooldown_groups
                .iter()
                .map(|group| {
                    let name = usize::try_from(*group)
                        .ok()
                        .filter(|group| *group > 0)
                        .and_then(|group| SPELLBOOK_GROUPS.get(group));
                    caption(name.copied().unwrap_or("Other"))
                })
                .collect();
            rows.push(("Group", groups.join(", ")));
        }
        let kind = if entry.rune_item.is_some() {
            "Rune"
        } else {
            "Instant"
        };
        rows.push(("Type", caption(kind).to_owned()));
        if let Some(info) = info {
            let times: Vec<_> = std::iter::once(info.cooldown_ms)
                .chain(info.group_cooldowns_ms.iter().map(|(_, time)| *time))
                .map(seconds)
                .collect();
            rows.push(("Cooldown", times.join(" / ")));
        }
        rows.push(("Level", entry.level.to_string()));
        rows.push((
            "Mana / Soul",
            format!(
                "{}{} / {}",
                entry.mana,
                if entry.mana_percent { "%" } else { "" },
                entry.soul
            ),
        ));
        if spell.magic_level > 0 {
            rows.push(("Magic level", spell.magic_level.to_string()));
        }
        if let Some(premium) = spell.premium {
            rows.push(("Premium", yes_no(premium)));
        }
        rows.push(("Learned", yes_no(entry.learned)));
        rows.push(("Available now", yes_no(entry.available)));
        Self {
            icon: crate::spell::catalogue_icon_cell(entry),
            name: entry.name.clone(),
            words: entry.words.clone(),
            rows,
            note: info
                .and_then(|info| info.description.clone())
                .unwrap_or_default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn text(&self) -> String {
        let mut text = format!("{}\n'{}'", self.name, self.words);
        for (title, value) in &self.rows {
            text.push_str(&format!("\n{}: {value}", caption(title)));
        }
        format!("{text}\n{}", self.note)
    }
}

fn yes_no(flag: bool) -> String {
    caption(if flag { "yes" } else { "no" }).to_owned()
}

fn seconds(time: u64) -> String {
    if time.is_multiple_of(1000) {
        format!("{}s", time / 1000)
    } else {
        format!("{}.{}s", time / 1000, time % 1000 / 100)
    }
}

/// The names of the server's vocation bits; a promotion is left out beside its own base.
fn vocations(bits: u16) -> String {
    let has = |place: usize| bits & (1 << place) != 0;
    SPELLBOOK_VOCATIONS
        .iter()
        .skip(1)
        .enumerate()
        .filter(|(place, _)| has(*place) && !(*place >= 2 && place % 2 == 0 && has(place - 1)))
        .map(|(_, name)| caption(name))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
#[test]
fn a_promotion_is_named_only_without_its_base() {
    assert_eq!(vocations(0b11 << 1), "Druid");
    assert_eq!(vocations(1 << 6), "Elite Knight");
    assert_eq!(vocations(0b1_1001), "Untrained, Sorcerer");
}
