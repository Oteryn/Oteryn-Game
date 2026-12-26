//! W10/W11 Quest prerequisites consumed by the existing shared boss activity owner.
//!
//! This is not an admission authority. A qualified snapshot creates no Instance, lease,
//! cooldown, spawn or reward. The W02 owner must revalidate current participants and Quest
//! revisions inside its existing admission transaction before using the snapshot.
//!
//! Crystal 201189f: actions/bosses_levers/the_primal_manace.lua:6-12;
//! quests/soul_war/moveevent-soul_war_entrances.lua:18-32,60-82;
//! quests/rotten_blood_quest/movements_blood_entrance.lua:20-32.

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
struct Entry<'a> {
    #[serde(borrow)]
    keys: Vec<&'a str>,
    boss_key: &'a str,
    family: QuestFamily,
    final_boss: bool,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy<'a> {
    boss_key: &'a str,
    lever: (u16, u16, i8),
    retry_seconds: Option<u64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    #[serde(borrow)]
    encounters: [Entry<'a>; 12],
    #[serde(borrow)]
    policies: [Policy<'a>; 12],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/bosses/endgame-entry.json"
    ))
    .expect("invalid embedded endgame-entry")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.policies.len(), 12);
    assert!(DATA.policies.iter().enumerate().all(|(i, row)| {
        !DATA.policies[..i]
            .iter()
            .any(|other| other.boss_key == row.boss_key)
    }));
    let mut keys = std::collections::BTreeSet::new();
    for row in &DATA.encounters {
        assert!(row.keys.contains(&row.boss_key));
        assert!(row.keys.iter().all(|key| keys.insert(key)));
        assert!(DATA.policies.iter().any(|p| p.boss_key == row.boss_key));
    }
    assert_eq!(keys.len(), 15);
}
impl Encounter {
    pub fn from_boss_key(key: &str) -> Option<Self> {
        let row = DATA.encounters.iter().find(|row| row.keys.contains(&key))?;
        let (boss_key, family, final_boss) = (row.boss_key, row.family, row.final_boss);
        Some(Self {
            boss_key,
            family,
            final_boss,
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
    let policy = DATA
        .policies
        .iter()
        .find(|p| p.boss_key == encounter.boss_key)?;
    let lever = policy.lever;
    // The final Soul War retry follows the shared activity template.
    let retry_seconds=policy.retry_seconds.unwrap_or_else(||u64::from(oteryn_gameplay_content::content::bosses::activity_template::SOUL_WAR_FINAL_RETRY_SECONDS));
    Some(SourceEntryPolicy {
        lever,
        retry_seconds,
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
        let minimum_level = if encounter.family == QuestFamily::PrimalOrdeal {
            500
        } else {
            250
        };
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
