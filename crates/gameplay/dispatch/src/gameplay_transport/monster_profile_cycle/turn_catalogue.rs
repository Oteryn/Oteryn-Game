//! What a monster turn asks the whole creature catalogue: read once per activated content, not
//! once per turn.
use crate::content::native_gameplay::{CreatureProfileRecord, NativeGameplayState};
use crate::content::{
    ProjectV2AuthoringProfileData, ProjectV2DefinitionRef, ProjectV2ReferenceLevelPartyMode,
};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug)]
pub(in crate::gameplay_transport) struct TurnCatalogue {
    source: [u8; 32],
    /// The one formula revision every native attack was authored under; `None` with several.
    pub(super) formula_revision: Option<String>,
    pub(super) attack_abilities: BTreeSet<ProjectV2DefinitionRef>,
    /// Per creature key, the places of its records.
    records: HashMap<String, Vec<usize>>,
    /// Whether any creature sets its level by the lowest member of a party.
    pub(super) lowest_member_levels: bool,
}

impl TurnCatalogue {
    pub(super) fn is_of(&self, native: &NativeGameplayState) -> bool {
        self.source == native.source_digest()
    }

    /// The first record of `key` at `revision` in the `native` content this was read from.
    pub(in crate::gameplay_transport) fn record<'n>(
        &self,
        native: &'n NativeGameplayState,
        key: &str,
        revision: &str,
    ) -> Option<&'n CreatureProfileRecord> {
        let records = &native.creature_profiles().records;
        self.records
            .get(key)?
            .iter()
            .filter_map(|place| records.get(*place))
            .find(|record| {
                record.profile.target.key == key && record.profile.target.revision == revision
            })
    }

    pub(super) fn read(native: &NativeGameplayState) -> Self {
        let records = &native.creature_profiles().records;
        let definitions = || {
            records
                .iter()
                .filter_map(|record| record.attack_definitions.as_ref())
                .flat_map(|definitions| &definitions.profiles)
        };
        let formulas = definitions()
            .filter(|profile| matches!(profile.data, ProjectV2AuthoringProfileData::Formula(_)))
            .map(|profile| profile.target.revision.as_str())
            .collect::<BTreeSet<_>>();
        let mut places = HashMap::<_, Vec<usize>>::new();
        for (place, record) in records.iter().enumerate() {
            places
                .entry(record.profile.target.key.clone())
                .or_default()
                .push(place);
        }
        Self {
            records: places,
            source: native.source_digest(),
            formula_revision: (formulas.len() == 1)
                .then(|| formulas.first().map(|revision| (*revision).to_owned()))
                .flatten(),
            attack_abilities: definitions()
                .filter(|profile| matches!(profile.data, ProjectV2AuthoringProfileData::Ability(_)))
                .map(|profile| profile.target.clone())
                .collect(),
            lowest_member_levels: records.iter().any(|record| {
                matches!(&record.profile.data, ProjectV2AuthoringProfileData::Creature(creature)
                if creature.details.as_ref().is_some_and(|details| {
                    details
                        .reference_level_overrides
                        .iter()
                        .any(|area| {
                            area.party_mode == ProjectV2ReferenceLevelPartyMode::LowestMember
                        })
                }))
            }),
        }
    }
}
