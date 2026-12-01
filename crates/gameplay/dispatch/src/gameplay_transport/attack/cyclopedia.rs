//! P12c: capture the same equipment and live skills that the production combat path consumes.
//! No observation authorizes combat. Failure to refresh this read model never fails a swing.

#[path = "cyclopedia_augments.rs"]
mod augments;
use super::momentum::amplification_ppm;
use super::*;
use crate::durability::cyclopedia_character::combat::{CombatSnapshot, CombatSnapshotReceipt};
use crate::gameplay_transport::equipment_move::equipment_effects_owner as equipment_owner;
use oteryn_gameplay_content::content::ReferenceResistanceKind;
use oteryn_gameplay_dispatch_attack::cyclopedia::Observation;
use oteryn_protocol_oteryn::cyclopedia_character::CharacterTab;
use oteryn_protocol_oteryn::cyclopedia_character::combat::{CombatStat as Stat, CombatStats};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refresh_cyclopedia_combat(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) -> Result<CombatSnapshotReceipt, ()> {
        if self.root.holder_contended() {
            return Err(());
        }
        let content = self
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or(())?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(session)
                .await
                .map_err(|_| ())?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or(())?;
        if expected_fence.is_some_and(|expected| expected != fence) {
            return Err(());
        }
        let Some((effects, armor, defence, _, offence, equipment)) =
            self.read_admission_effects(session).await?
        else {
            return Err(());
        };
        let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(content);
        let quiver = if equipment.items.iter().any(|item| {
            matches!(item.slot, 6 | 10)
                && crate::durability::item_loop_move::ItemLoopContent::is_quiver(
                    &weights,
                    &item.definition,
                )
        }) {
            self.root
                .read_quiver_ammunition(
                    self.character,
                    self.holder,
                    &fence,
                    equipment.clone(),
                    &weights,
                )
                .await
                .map_err(|_| ())?
        } else {
            Vec::new()
        };
        let ranged = ranged::loadout(content, &equipment, &quiver).ok_or(())?;
        let weapon = swing_weapon(content, &equipment.items).ok_or(())?;
        let equipment_only = equipment_owner::equipped_offence(&equipment, content).ok_or(())?;
        let mantra = equipment_owner::equipped_mantra(&equipment, content).ok_or(())?;
        let now = self.owner_now();
        let observed_ms = u64::try_from(crate::gameplay_transport::character_info::unix_now_ms())
            .map_err(|_| ())?;
        let mut snapshot = CombatSnapshot {
            observed_owner_micros: now.get(),
            offence: CombatStats::new(
                CharacterTab::Offence,
                observed_ms,
                equipment.character_revision,
                equipment.revision,
            )
            .map_err(|_| ())?,
            defence: CombatStats::new(
                CharacterTab::Defence,
                observed_ms,
                equipment.character_revision,
                equipment.revision,
            )
            .map_err(|_| ())?,
            misc: CombatStats::new(
                CharacterTab::Misc,
                observed_ms,
                equipment.character_revision,
                equipment.revision,
            )
            .map_err(|_| ())?,
            equipment,
        };
        let _permit = self.spell_lane_permit().await.ok_or(())?;
        let augments;
        {
            // Stats are best-effort. Never await another lock while holding the runtime lock.
            let runtime = self.runtime.lock().await;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| ())?;
            if lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
                || runtime.content_pin().server_artifact_digest()
                    != snapshot.equipment.content_digest
            {
                return Err(());
            }
            let states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let state = states.get(&runtime, actor, session).ok_or(())?;
            // A read racing an equipment installation cannot report a set the actor did not
            // consume. Its next combat refresh or query retries after the normal installation.
            if state.equipped_offence() != offence
                || state.equipped_armor() != armor
                || state.equipped_defence() != defence
            {
                return Err(());
            }
            let mode = FightMode::Offensive;
            let facts = state.character_facts();
            let wheel = self.wheel_stat_bonuses(
                session,
                vocation_key(facts.vocation),
                facts.level,
                state.wheel_promoted(),
                state.hunting_premium_current(now.get()),
            );
            let mut skill_bonuses = [0; 8];
            if let Some(catalogue) = &self.proficiency_catalogue
                && let Some(key) = snapshot
                    .equipment
                    .items
                    .iter()
                    .filter(|item| matches!(item.slot, 5 | 6 | 10))
                    .find_map(|item| {
                        catalogue
                            .resolve_weapon(&item.definition.production_key)
                            .map(|weapon| weapon.canonical_item_key)
                    })
                && let Ok(sessions) = self.states.proficiencies.lock()
                && let Some(track) = sessions.get(&session).and_then(|p| p.track(&key))
                && let Some(perks) = catalogue.cast_perks(&key, track, None)
            {
                skill_bonuses = perks.skills;
            }
            let observation = Observation {
                state,
                now_micros: now.get(),
                mode,
                weapon,
                ranged: ranged.as_deref(),
                equipment_only: &equipment_only,
                offence: &offence,
                wheel: wheel.as_ref(),
                battle_instinct: state
                    .wheel_battle_instinct(&runtime, actor, now.get())
                    .ok_or(())?,
                skill_bonuses,
                mantra,
            };
            observation.offence(&mut snapshot.offence).map_err(|_| ())?;
            observation.defence(&mut snapshot.defence).map_err(|_| ())?;
            observation.misc(&mut snapshot.misc).map_err(|_| ())?;
            let stages = if state.hunting_premium_current(now.get()) {
                self.wheel_stages(
                    session,
                    vocation_key(facts.vocation),
                    facts.level,
                    state.wheel_promoted(),
                )
            } else {
                Default::default()
            };
            augments = self
                .capture_cyclopedia_augments(
                    session,
                    &snapshot.equipment,
                    content,
                    wheel.as_ref(),
                    &stages,
                )
                .ok();

            snapshot
                .misc
                .set(Stat::Amplification, amplification_ppm(offence.boots_tier))
                .map_err(|_| ())?;
            for (kind, key) in [
                (ReferenceResistanceKind::Physical, Stat::AbsorbPhysical),
                (ReferenceResistanceKind::Fire, Stat::AbsorbFire),
                (ReferenceResistanceKind::Earth, Stat::AbsorbEarth),
                (ReferenceResistanceKind::Energy, Stat::AbsorbEnergy),
                (ReferenceResistanceKind::Ice, Stat::AbsorbIce),
                (ReferenceResistanceKind::Holy, Stat::AbsorbHoly),
                (ReferenceResistanceKind::Death, Stat::AbsorbDeath),
            ] {
                // Read the protection actually installed on the combat owner. The native
                // owner's current additive composition is not replaced by a UI-only formula.
                if state.equipped_element_protection(kind)
                    != effects.protections.get(&kind).copied()
                {
                    return Err(());
                }
                let ppm = match state.equipped_element_protection(kind) {
                    Some(ratio) => i128::from(ratio.numerator)
                        .checked_mul(10_000)
                        .and_then(|n| n.checked_div(i128::from(ratio.denominator)))
                        .and_then(|n| i64::try_from(n).ok())
                        .ok_or(())?,
                    None => 0,
                };
                snapshot.defence.set(key, ppm).map_err(|_| ())?;
            }
        }
        self.root
            .record_cyclopedia_combat_with_augments(
                self.character,
                self.holder,
                fence,
                snapshot,
                augments,
            )
            .await
            .map_err(|_| ())
    }
}

fn vocation_key(vocation: crate::spell::Vocation) -> &'static str {
    use crate::spell::Vocation as V;
    match vocation {
        V::None => "none",
        V::Druid => "druid",
        V::ElderDruid => "elder_druid",
        V::Sorcerer => "sorcerer",
        V::MasterSorcerer => "master_sorcerer",
        V::Knight => "knight",
        V::EliteKnight => "elite_knight",
        V::Paladin => "paladin",
        V::RoyalPaladin => "royal_paladin",
        V::Monk => "monk",
        V::ExaltedMonk => "exalted_monk",
    }
}
