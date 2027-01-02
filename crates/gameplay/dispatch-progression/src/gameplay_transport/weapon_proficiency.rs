//! PROF-EFFECT-0 native attack/death dispatch owner.
//!
//! The caller freezes the equipped weapon and contributor timestamps with the lethal commit.
//! This owner deduplicates death occurrences, accrues the existing durable track shape, and
//! applies selected attack perks before damage is handed to the combat owner. An active
//! modification row (P08) replaces its level's selected perk with its shaped value.
//! Checkpoints serialize this state through the existing Character proficiency writer.

use std::sync::Arc;

use crate::durability::character_proficiency::ProficiencyDefinitions;
#[cfg(test)]
use oteryn_gameplay_content::content::ProjectV2ProficiencyPerk;
#[cfg(test)]
use oteryn_gameplay_domain::domain::weapon_proficiency::{
    ProficiencyKillContributor, ProficiencyModifiedPerk, ProficiencySelectionShape,
    ProficiencyThresholdClass,
};

#[path = "weapon_proficiency_cast.rs"]
mod cast_perks;
#[path = "weapon_proficiency_shaping.rs"]
pub mod shaping;
use crate::gameplay_transport::host::{ClockCheckpointError, ProgressionHost, ProgressionOwner};
pub use shaping::ProductionProficiencyShaping;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::{
    KillDispatch, LiveProficiencyTrack, ProductionProficiencyCatalogue, ProficiencyAttackEffects,
    WeaponProficiencyDispatch,
};

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// Equipment-owner reads initialise committed tracks even if the player never attacks.
    pub async fn load_proficiency_equipment(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Result<(), ClockCheckpointError> {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Ok(());
        };
        let character = crate::domain::CharacterId::from_bytes(equipment.character)
            .map_err(|_| ClockCheckpointError::rejected("proficiency character"))?;
        let (tracks, _) = self
            .root
            .read_character_proficiency_with_definitions(
                self.character,
                character,
                None,
                Arc::clone(catalogue) as Arc<dyn ProficiencyDefinitions>,
            )
            .await
            .map_err(ClockCheckpointError::Proficiency)?;
        let mut states = self
            .host
            .proficiencies()
            .lock()
            .map_err(|_| ClockCheckpointError::rejected("proficiency owner"))?;
        let owner = states.entry(session).or_default();
        for stored in tracks {
            if let Some(track) = catalogue.live_track(&stored) {
                owner.install_track(stored.state.item_key(), track);
            }
        }
        Ok(())
    }

    /// Read selected defence effects from the same session track installed by the
    /// existing equipment owner; absence of an equipped proficiency is a known zero.
    pub fn equipped_proficiency_defense(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<(Option<String>, i32, i32)> {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Some((None, 0, 0));
        };
        let key = equipment
            .items
            .iter()
            .filter(|item| matches!(item.slot, 5 | 6 | 10))
            .find_map(|item| {
                catalogue
                    .resolve_weapon(&item.definition.production_key)
                    .map(|resolved| resolved.canonical_item_key)
            });
        let Some(key) = key else {
            return Some((None, 0, 0));
        };
        let states = self.host.proficiencies().lock().ok()?;
        let effects = states.get(&session)?.track(&key)?.effects;
        Some((Some(key), effects.defense, effects.weapon_shield_modifier))
    }

    /// A committed selection or shaping row changes the next incoming hit too.
    /// The Player owner checks that this is still the equipped weapon identity.
    pub async fn refresh_equipped_proficiency_defense(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        item_key: &str,
    ) -> Option<()> {
        let effects = {
            let states = self.host.proficiencies().lock().ok()?;
            states.get(&session)?.track(item_key)?.effects
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.host.spell_states().lock().await;
        states
            .get_mut(&runtime, actor, session)?
            .refresh_wheel_proficiency(item_key, effects.defense, effects.weapon_shield_modifier);
        Some(())
    }

    /// The caller holds the spell lane and runtime, just as for other equipment effects.
    /// Death capture consumes this owner projection independently of the swing cache.
    pub async fn install_proficiency_equipment(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<()> {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Some(());
        };
        if runtime
            .bound_attacker_lease(actor, session)
            .ok()?
            .character_id()
            .as_bytes()
            != &equipment.character
            || equipment.content_digest != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        self.install_verified_proficiency_equipment(actor, session, equipment, catalogue)
            .await
    }

    pub async fn install_house_proficiency_equipment(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<()> {
        let house = runtime.house_actor_state(actor, session).ok()?;
        if fence.game_session_id != session
            || house.scope != fence.runtime_scope
            || house.generation != fence.scope_ownership_generation
            || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || house.lease.generation() != fence.character_lease_generation
            || fence.character_id.as_bytes() != &equipment.character
            || equipment.content_digest != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Some(());
        };
        self.install_verified_proficiency_equipment(actor, session, equipment, catalogue)
            .await
    }

    async fn install_verified_proficiency_equipment(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
        catalogue: &ProductionProficiencyCatalogue,
    ) -> Option<()> {
        let key = equipment
            .items
            .iter()
            .filter(|item| matches!(item.slot, 5 | 6 | 10))
            .find_map(|item| {
                catalogue
                    .resolve_weapon(&item.definition.production_key)
                    .map(|resolved| resolved.canonical_item_key)
            });
        {
            let mut states = self.host.proficiencies().lock().ok()?;
            let owner = states.entry(session).or_default();
            if let Some(key) = &key
                && owner.track(key).is_none()
            {
                owner.install_track(key, catalogue.empty_track(key)?);
            }
        }
        self.host
            .attack()
            .lock()
            .await
            .kills()
            .proficiency_equipment(actor, session, equipment.revision, key.as_deref());
        Some(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures require valid tracks")]
#[path = "weapon_proficiency_refresh_tests.rs"]
mod refresh_tests;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyThresholdClass;

    fn track() -> LiveProficiencyTrack {
        LiveProficiencyTrack {
            shape: ProficiencySelectionShape::new(
                ProficiencyThresholdClass::Standard,
                &[1, 1, 1, 1, 1, 1, 1],
            )
            .expect("shape"),
            progress: 1_750,
            selections: vec![Some(0), None, None, None, None, None, None],
            modifications: [None, None],
            effects: ProficiencyAttackEffects {
                flat_attack: 2,
                damage_numerator: 5,
                denominator: 100,
                alpha_numerator: 10,
                omega_numerator: 20,
                // This attack-only fixture selects no mitigation proficiency.
                defense: 0,
                weapon_shield_modifier: 0,
                ..Default::default()
            },
        }
    }

    #[test]
    fn selected_source_defense_perks_reach_mitigation_projection_and_clear() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let mut seen = [false; 2];
        for binding in catalogue.bindings.values() {
            let resolved = catalogue
                .resolved(&binding.item.key)
                .expect("source binding");
            let definition = &catalogue.data.definitions()[&resolved.definition_key];
            for (level, row) in definition.levels.iter().enumerate() {
                for (index, perk) in row.perks.iter().enumerate() {
                    let (kind, value) = match perk {
                        ProjectV2ProficiencyPerk::Defence { value } => (0, value),
                        ProjectV2ProficiencyPerk::WeaponShieldDefence { value } => (1, value),
                        _ => continue,
                    };
                    if seen[kind] {
                        continue;
                    }
                    let mut selections = vec![None; definition.levels.len()];
                    selections[level] = Some(u8::try_from(index).expect("bounded index"));
                    let effects = catalogue
                        .attack_effects(&resolved, u32::MAX, &selections, &[None, None])
                        .expect("selected source perk");
                    let expected = i32::try_from(
                        value.numerator / i64::try_from(value.denominator).expect("denominator"),
                    )
                    .expect("flat points");
                    assert_eq!(
                        [effects.defense, effects.weapon_shield_modifier][kind],
                        expected
                    );
                    selections[level] = None;
                    let cleared = catalogue
                        .attack_effects(&resolved, u32::MAX, &selections, &[None, None])
                        .expect("cleared selection");
                    assert_eq!((cleared.defense, cleared.weapon_shield_modifier), (0, 0));
                    seen[kind] = true;
                }
            }
            if seen == [true, true] {
                break;
            }
        }
        assert_eq!(
            seen,
            [true, true],
            "both primary-source point kinds are exercised"
        );
    }

    #[test]
    fn production_catalogue_resolves_promoted_weapon_for_durable_writer() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let binding = catalogue.bindings.values().next().expect("binding");
        let resolved = catalogue
            .resolve_weapon(&binding.item.key)
            .expect("promoted definition");
        assert_eq!(resolved.canonical_item_key, binding.item.key);
        assert_eq!(
            catalogue.retained_definition(
                &resolved.canonical_item_key,
                &resolved.definition_key,
                &resolved.definition_revision,
            ),
            Some(resolved.shape)
        );
    }

    #[test]
    fn ink_sword_gains_proficiency_credit() {
        use crate::domain::weapon_proficiency::{
            CreatureDifficulty, CreatureInfluence, creature_points,
        };

        const INK_SWORD: &str = "oteryn:item.tibia.i51666";
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let mut owner = WeaponProficiencyDispatch::default();
        let track = catalogue.empty_track(INK_SWORD);
        let death = KillDispatch {
            death_occurrence: [1; 16],
            death_at_ms: 1,
            creature_is_summon: false,
            points: creature_points(CreatureDifficulty::Trivial, CreatureInfluence::Stacks(0)).ok(),
            contributor: ProficiencyKillContributor {
                character_in_channel: true,
                last_damage_at_ms: 1,
                equipped_weapon_item_key: Some(INK_SWORD),
                weapon_has_promoted_proficiency: track.is_some(),
            },
        };
        if let Some(track) = track {
            owner.install_track(INK_SWORD, track);
        }
        assert_eq!(owner.dispatch_kill(death), Some(30));
        assert_eq!(owner.dispatch_kill(death), None);
        assert_eq!(
            owner.track(INK_SWORD).expect("Ink Sword track").progress,
            30
        );
    }

    #[test]
    fn promoted_selected_attack_perk_reaches_live_dispatch() {
        use crate::domain::CharacterRevision;
        use crate::durability::character_proficiency::{
            DurableProficiencyState, StoredProficiencyTrack,
        };

        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let stored = StoredProficiencyTrack {
            state: DurableProficiencyState::new(
                "oteryn:item.tibia.i43864",
                "oteryn:proficiency.tibia.p6",
                "definition-r1",
                2_000_000,
                vec![None, None, None, None, Some(2), None, None],
            )
            .expect("durable track"),
            committed_character_revision: CharacterRevision::new(7).expect("revision"),
            last_proficiency_occurrence_id: [0; 16],
            modifications: [None, None],
        };
        let live = catalogue.live_track(&stored).expect("resolved live track");
        assert_eq!(live.effects.flat_attack, 1);
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track(stored.state.item_key(), live);
        assert_eq!(
            owner.dispatch_attack(stored.state.item_key(), 100, 50, 100),
            101
        );
    }

    #[test]
    fn a_selected_attack_range_perk_reaches_the_live_effects() {
        use crate::domain::CharacterRevision;
        use crate::durability::character_proficiency::{
            DurableProficiencyState, StoredProficiencyTrack,
        };

        // Wand of Starstorm: the second level offers one tile of range.
        const WAND: &str = "oteryn:item.tibia.i8092";
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let resolved = catalogue.resolve_weapon(WAND).expect("wand definition");
        let (level, perk) = catalogue
            .data
            .definitions()
            .get(&resolved.definition_key)
            .and_then(|definition| {
                definition
                    .levels
                    .iter()
                    .enumerate()
                    .find_map(|(level, row)| {
                        let perk = row.perks.iter().position(|perk| {
                            matches!(perk, ProjectV2ProficiencyPerk::AttackRange { .. })
                        })?;
                        Some((level, u8::try_from(perk).ok()?))
                    })
            })
            .expect("attack range perk");
        let tiles = |selected| {
            let mut selections =
                vec![None; usize::from(resolved.shape.track_shape().perk_levels())];
            selections[level] = selected;
            let stored = StoredProficiencyTrack {
                state: DurableProficiencyState::new(
                    WAND,
                    &resolved.definition_key,
                    &resolved.definition_revision,
                    2_000_000,
                    selections,
                )
                .expect("durable track"),
                committed_character_revision: CharacterRevision::new(7).expect("revision"),
                last_proficiency_occurrence_id: [0; 16],
                modifications: [None, None],
            };
            let live = catalogue.live_track(&stored).expect("resolved live track");
            live.effects.attack_range
        };
        assert_eq!(tiles(Some(perk)), 1);
        assert_eq!(tiles(None), 0);
    }

    #[test]
    fn an_active_modification_replaces_its_level_perk_in_attack_damage() {
        use crate::domain::CharacterRevision;
        use crate::durability::character_proficiency::{
            DurableProficiencyState, StoredProficiencyTrack,
        };
        use oteryn_gameplay_domain::domain::weapon_proficiency::PROFICIENCY_FIRST_MODIFICATION_LEVEL;

        const SWORD: &str = "oteryn:item.tibia.i3264";
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let resolved = catalogue.resolve_weapon(SWORD).expect("sword definition");
        let shape = resolved.shape.track_shape();
        let progress = (1..=u32::MAX / 2)
            .map(|step| step * 50)
            .find(|progress| shape.level(*progress) >= PROFICIENCY_FIRST_MODIFICATION_LEVEL)
            .expect("first modification level");
        let mut selections = vec![None; usize::from(shape.perk_levels())];
        selections[0] = Some(0);
        let stored = |modification: Option<ProficiencyModifiedPerk>| StoredProficiencyTrack {
            state: DurableProficiencyState::new(
                SWORD,
                &resolved.definition_key,
                &resolved.definition_revision,
                u64::from(progress),
                selections.clone(),
            )
            .expect("durable track"),
            committed_character_revision: CharacterRevision::new(7).expect("revision"),
            last_proficiency_occurrence_id: [0; 16],
            modifications: [modification, None],
        };
        // Pool entry 0 is Alpha Strike Extra Damage: 2% at rank 0, 10% at rank 10 (shaping.json).
        let row = |rank| ProficiencyModifiedPerk {
            level: 0,
            shaping_key: resolved
                .definition_key
                .replace("oteryn:proficiency.", "oteryn:proficiency-shaping."),
            shaping_revision: "shaping-r2".to_owned(),
            entry_index: 0,
            rank,
            pending_offer: None,
        };
        let damage = |modification, health| {
            let mut owner = WeaponProficiencyDispatch::default();
            let track = catalogue
                .live_track(&stored(modification))
                .expect("live track");
            owner.install_track(SWORD, track);
            owner.dispatch_attack(SWORD, 100, health, 100)
        };
        let selected = (damage(None, 100), damage(None, 50));
        assert_eq!(
            (damage(Some(row(10)), 100), damage(Some(row(10)), 50)),
            (110, 100)
        );
        assert_eq!(damage(Some(row(0)), 100), 102);
        assert_eq!(damage(Some(row(5)), 100), 106);
        assert_ne!(selected, (110, 100));
        // A row of another revision has no known value: fail closed.
        let mut retired = row(10);
        retired.shaping_revision = "shaping-r0".to_owned();
        assert!(catalogue.live_track(&stored(Some(retired))).is_none());
        // A modified level without its selection is stored and inactive.
        let mut unselected = stored(Some(row(10)));
        unselected.state = DurableProficiencyState::new(
            SWORD,
            &resolved.definition_key,
            &resolved.definition_revision,
            u64::from(progress),
            vec![None; usize::from(shape.perk_levels())],
        )
        .expect("unselected track");
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track(
            SWORD,
            catalogue.live_track(&unselected).expect("live track"),
        );
        assert_eq!(owner.dispatch_attack(SWORD, 100, 100, 100), 100);
    }

    #[test]
    fn real_kill_dispatch_credits_every_recent_contributor_full_points_once() {
        let mut first = WeaponProficiencyDispatch::default();
        let mut party_peer = WeaponProficiencyDispatch::default();
        first.install_track("weapon", track());
        party_peer.install_track("weapon", track());
        let input = |last_damage_at_ms| KillDispatch {
            death_occurrence: [7; 16],
            death_at_ms: 400_000,
            creature_is_summon: false,
            points: Some(100),
            contributor: ProficiencyKillContributor {
                character_in_channel: true,
                last_damage_at_ms,
                equipped_weapon_item_key: Some("weapon"),
                weapon_has_promoted_proficiency: true,
            },
        };
        assert_eq!(first.dispatch_kill(input(399_999)), Some(1_850));
        assert_eq!(party_peer.dispatch_kill(input(100_000)), Some(1_850));
        assert_eq!(first.dispatch_kill(input(399_999)), None);
        assert_eq!(first.track("weapon").expect("track").progress, 1_850);
    }

    #[test]
    fn real_attack_dispatch_applies_selected_threshold_effects_once() {
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track("weapon", track());
        assert_eq!(owner.dispatch_attack("weapon", 100, 96, 100), 117);
        assert_eq!(owner.dispatch_attack("weapon", 100, 95, 100), 107);
        assert_eq!(owner.dispatch_attack("weapon", 100, 29, 100), 127);
        assert_eq!(owner.dispatch_attack("weapon", 100, 30, 100), 107);
        assert_eq!(owner.dispatch_attack("weapon", 100, 95, 101), 107);
        assert_eq!(owner.dispatch_attack("weapon", 100, 96, 101), 117);
        assert_eq!(owner.dispatch_attack("weapon", 100, 30, 101), 127);
    }

    #[test]
    fn real_attack_dispatch_floors_each_strike_component() {
        let mut track = track();
        track.effects.damage_numerator = 0;
        track.effects.flat_attack = 0;
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track("weapon", track);
        let components =
            |health| [9, 19].map(|damage| owner.dispatch_attack("weapon", damage, health, 100));
        assert_eq!(components(96), [9, 20]);
        assert_eq!(components(95), [9, 19]);
        assert_eq!(components(29), [10, 22]);
        assert_eq!(components(30), [9, 19]);
    }

    #[test]
    fn bestiary_and_boss_damage_only_apply_to_matching_targets() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("catalogue");
        let effects = |key: &str, level: usize, perk| {
            let mut track = catalogue.empty_track(key).expect("track");
            track.progress = track.shape.track_shape().final_progress();
            track.selections[level] = Some(perk);
            catalogue.refresh_effects(key, &mut track).expect("effects");
            track.effects
        };
        let bestiary = effects("oteryn:item.tibia.i7408", 3, 0);
        assert_eq!(bestiary.bestiary_class_id, 6);
        assert_eq!(
            bestiary.apply_target_percent(101, 100, 100, Some(6), false),
            103
        );
        assert_eq!(
            bestiary.apply_target_percent(101, 100, 100, Some(5), false),
            101
        );
        let boss = effects("oteryn:item.tibia.i27449", 2, 0);
        assert_eq!(boss.apply_target_percent(101, 100, 100, None, true), 104);
        assert_eq!(boss.apply_target_percent(101, 100, 100, None, false), 101);
    }

    #[test]
    fn multiple_bestiary_selections_accumulate_on_crystals_last_class() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("catalogue");
        let key = "oteryn:item.tibia.i47371";
        let mut track = catalogue.empty_track(key).expect("track");
        track.progress = track.shape.track_shape().final_progress();
        track.selections[2] = Some(1);
        track.selections[4] = Some(2);

        catalogue.refresh_effects(key, &mut track).expect("effects");
        assert_eq!(
            track
                .effects
                .apply_target_percent(101, 100, 100, Some(2), false),
            101
        );
        assert_eq!(
            track
                .effects
                .apply_target_percent(101, 100, 100, Some(5), false),
            107
        );
    }
}
