//! W10/W11 Quest prerequisites consumed by the existing shared boss activity owner.
//!
//! This is not an admission authority. A qualified snapshot creates no Instance, lease,
//! cooldown, spawn or reward. The W02 owner must revalidate current participants and Quest
//! revisions inside its existing admission transaction before using the snapshot.
//!
//! Crystal 201189f: actions/bosses_levers/the_primal_manace.lua:6-12;
//! quests/soul_war/moveevent-soul_war_entrances.lua:18-32,60-82;
//! quests/rotten_blood_quest/movements_blood_entrance.lua:20-32.

use oteryn_gameplay_content::content::bosses::activity_template::{endgame_policy, primal};
use std::future::Future;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
pub enum QuestFamily {
    PrimalOrdeal,
    SoulWar,
    RottenBlood,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Encounter {
    boss_key: &'static str,
    family: QuestFamily,
    final_boss: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryRule {
    family: QuestFamily,
    final_boss: bool,
    lever: (u16, u16, i8),
}

impl EntryRule {
    fn retry_seconds(&self) -> u64 {
        u64::from(match self.family {
            QuestFamily::PrimalOrdeal => primal::COOLDOWN_SECONDS,
            _ if self.final_boss => endgame_policy::FINAL_RETRY_SECONDS,
            _ => endgame_policy::RETRY_SECONDS,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EndgameEntry {
    bosses: std::collections::HashMap<String, EntryRule>,
    aliases: std::collections::HashMap<String, String>,
}

// Invalid embedded data is a build defect. Never serve a partial catalogue.
#[allow(clippy::expect_used)]
static ENDGAME_ENTRY: std::sync::LazyLock<EndgameEntry> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/endgame-entry.json"
    ))
    .expect("invalid embedded EndgameEntry")
});

#[test]
fn loads_endgame_entry() {
    use oteryn_gameplay_content::content::bosses::activity_template::SOUL_WAR_FINAL_RETRY_SECONDS;
    assert!(
        ENDGAME_ENTRY
            .aliases
            .values()
            .all(|key| ENDGAME_ENTRY.bosses.contains_key(key))
    );
    assert!(ENDGAME_ENTRY.bosses.values().any(|row| {
        row.family == QuestFamily::SoulWar
            && row.final_boss
            && row.retry_seconds() == u64::from(SOUL_WAR_FINAL_RETRY_SECONDS)
    }));
}

impl Encounter {
    pub fn from_boss_key(key: &str) -> Option<Self> {
        // All phase aliases enter through the initial phase.
        let canonical = ENDGAME_ENTRY.aliases.get(key).map_or(key, String::as_str);
        let (boss_key, row) = ENDGAME_ENTRY.bosses.get_key_value(canonical)?;
        Some(Self {
            boss_key,
            family: row.family,
            final_boss: row.final_boss,
        })
    }

    pub const fn boss_key(self) -> &'static str {
        self.boss_key
    }
    pub const fn family(self) -> QuestFamily {
        self.family
    }
    pub const fn is_final(self) -> bool {
        self.final_boss
    }
}

/// Server-resolved current Quest facts; never accepted from a client packet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntryFacts {
    pub character: [u8; 16],
    pub character_revision: u64,
    pub level: u32,
    pub access: bool,
    pub chain_ready: bool,
}

/// Source-authored configuration forwarded to W02; this is not a local clock,
/// cooldown writer, lever admission proof or second encounter engine. The source
/// floor is the positive Tibia map floor, before native-coordinate conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceEntryPolicy {
    pub lever: (u16, u16, i8),
    pub retry_seconds: u64,
}

/// Pinned source lever and retry policy; this grants no room admission.
pub fn source_entry_policy(encounter: Encounter) -> Option<SourceEntryPolicy> {
    // Crystal 201189f quests/rotten_blood_quest/rotten_{ichgahal,vemiath}.lua:22
    // inherit boss_lever.lua:64 -> config.lua.dist:658 (20h). Murcion:6,30 and
    // Chagorz:6,31 explicitly use 20h. Bakragore:7,23 is the accepted 68h path
    // (PR2784 ANSWER6547488765); rotten_bakragore1.lua's duplicate 20h lever at
    // (33079,32398,15) has no qualified profile here.
    // Primal: actions/bosses_levers/the_primal_manace.lua:23, same default20h.
    // Soul: lib/quests/soul_war.lua:288-293 lever positions; 330,353,392,415,443
    // select20h (Greed's later392 overrides372); final452,471 starts purple/72h.
    // Current Wiki Soul War Quest/Spoiler revision 1134584 sets the final
    // retry to 68h, overriding the donors' 72h; phase timers are separate.
    let row = ENDGAME_ENTRY.bosses.get(encounter.boss_key)?;
    Some(SourceEntryPolicy {
        lever: row.lever,
        retry_seconds: row.retry_seconds(),
    })
}

/// Necessary Quest eligibility, not authority to enter an Instance.
#[derive(Debug, Eq, PartialEq)]
pub struct QualifiedEntry {
    encounter: Encounter,
    participants: Vec<EntryFacts>,
    source_policy: Option<SourceEntryPolicy>,
}
impl QualifiedEntry {
    pub const fn encounter(&self) -> Encounter {
        self.encounter
    }
    pub fn participants(&self) -> &[EntryFacts] {
        &self.participants
    }
    pub const fn source_policy(&self) -> Option<SourceEntryPolicy> {
        self.source_policy
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryRefusal {
    InvalidInput,
    Level,
    QuestAccess,
    BossChain,
    ContentUnavailable,
}

// Crystal 201189f data/libs/functions/boss_lever.lua:183-218 checks the full roster.
// The same failed prerequisite must retain its reason for a party member and
// the initiating player; the activity owner remains the admission authority.
impl From<EntryRefusal>
    for oteryn_gameplay_durability::durability::activity_handoff::ActivityRefusal
{
    fn from(reason: EntryRefusal) -> Self {
        match reason {
            EntryRefusal::InvalidInput => Self::InvalidInput,
            EntryRefusal::Level => Self::Level,
            EntryRefusal::QuestAccess | EntryRefusal::BossChain => Self::AuthorityRejected,
            EntryRefusal::ContentUnavailable => Self::ContentUnavailable,
        }
    }
}

/// Delegates to the shared activity owner after checking every participant.
/// The callback consumes prerequisite facts; it must still revalidate current
/// participants and perform the qualified native scope handoff.
pub async fn enter<T, F, Fut>(
    encounter: Encounter,
    participants: &[EntryFacts],
    shared_owner: F,
) -> Result<T, EntryRefusal>
where
    F: FnOnce(QualifiedEntry) -> Fut,
    Fut: Future<Output = Result<T, EntryRefusal>>,
{
    // These source configurations have at most five entry slots. W02 owns the actual
    // roster, positions, cooldown, assignment and group-transaction validation.
    if participants.is_empty() || participants.len() > 5 {
        return Err(EntryRefusal::InvalidInput);
    }
    let minimum_level = match ENDGAME_ENTRY.bosses[encounter.boss_key].family {
        QuestFamily::PrimalOrdeal => primal::MINIMUM_LEVEL,
        _ => endgame_policy::MINIMUM_LEVEL,
    };
    for (index, participant) in participants.iter().enumerate() {
        // The full-roster check above follows Crystal boss_lever.lua:183-218.
        // A zero revision is not a current Character snapshot and must never
        // be forwarded to the shared admission owner.
        if participant.character_revision == 0
            || participants[..index]
                .iter()
                .any(|other| other.character == participant.character)
        {
            return Err(EntryRefusal::InvalidInput);
        }
        if participant.level < minimum_level {
            return Err(EntryRefusal::Level);
        }
        // Primal's lever has a character-level check, not an invented hazard-level gate.
        if encounter.family != QuestFamily::PrimalOrdeal {
            if !participant.access {
                return Err(EntryRefusal::QuestAccess);
            }
            if encounter.final_boss && !participant.chain_ready {
                return Err(EntryRefusal::BossChain);
            }
        }
    }
    shared_owner(QualifiedEntry {
        encounter,
        participants: participants.to_vec(),
        source_policy: source_entry_policy(encounter),
    })
    .await
}

#[cfg(test)]
#[path = "endgame_entry_tests.rs"]
mod tests;
