#[allow(clippy::too_many_arguments)]
pub(super) fn train_distance(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    entry: &ActorAttack,
    hit: Option<oteryn_gameplay_progression::hit_training::HitBlock>,
    now: SemanticTimeMicros,
    trained: &mut super::skill_training::TrainingDue,
) {
    super::skill_training::train_hit(
        states,
        runtime,
        content.training_formula(),
        entry.actor,
        entry.session,
        oteryn_gameplay_progression::hit_training::SkillFamily::Distance,
        now.get(),
        |hits| hits.distance_shot(hit),
        trained,
    );
}

pub(super) fn immune(
    ranged: &RangedLoadout,
    policy: &crate::content::creature_policy::CompiledCreaturePolicy,
    offence: &oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
) -> bool {
    let (physical, elemental, element) = ranged
        .split(100)
        .and_then(|(p, s, e)| offence.convert_physical(p, s, e))
        .unwrap_or((0, 0, Element::Physical));
    (physical == 0 || policy.damage_immunities.iter().any(|key| key == "physical"))
        && (elemental == 0
            || policy
                .damage_immunities
                .iter()
                .any(|key| key == element_key(element)))
}

pub(super) fn element_key(element: Element) -> &'static str {
    match element {
        Element::Physical => "physical",
        Element::Death => "death",
        Element::Earth => "earth",
        Element::Energy => "energy",
        Element::Fire => "fire",
        Element::Ice => "ice",
    }
}

pub(super) struct CreatureShot {
    pub(super) parts: [i64; 2],
    pub(super) blocks: (Option<HitBlock>, HitBlock),
}

pub(super) fn creature_damage(
    ranged: &RangedLoadout,
    policy: &crate::content::creature_policy::CompiledCreaturePolicy,
    (physical, elemental, element): (i64, i64, Element),
    (root, constants, actor, lineage, ordinal): (
        &GameplayDecisionRoot,
        &AttackConstants,
        ExactActorRef,
        CommandRef,
        u16,
    ),
    wheel: Option<(&crate::spell::cast::PlayerSpellState, u64)>,
) -> Option<CreatureShot> {
    use oteryn_gameplay_combat_rules::resolution::{
        creature_damage_response_with_reduction, swing_mitigated_with_block,
    };
    let bow = wheel.is_some_and(|(state, now)| {
        state
            .wheel_effects_at(now)
            .is_some_and(|effects| effects.active_unique_perks.contains("ballistic_mastery"))
            && state.wheel_equipment().and_then(|hands| hands.ammunition())
                == Some(crate::content::ReferenceAmmoType::Arrow)
    });
    let is_immune = |element| policy.damage_immunities.iter().any(|key| key == element);
    let after_armor = |damage: i64| -> Option<(i64, HitBlock)> {
        swing_mitigated_with_block(
            root,
            constants,
            actor.placement_identity(),
            (
                *lineage.game_session_id().as_bytes(),
                lineage.command_id().get(),
            ),
            ordinal,
            damage,
            None,
            policy.armor?,
        )
    };
    // Crystal `blockHit` with BLOCKARMOR: a storm arrow's only primary meets armor
    // whatever its element.
    if ranged.storm_element().is_some() {
        let key = element_key(element);
        let (landed, block) = if is_immune(key) {
            (0, HitBlock::Immunity)
        } else {
            let (landed, block) = after_armor(elemental)?;
            (
                creature_damage_response_with_reduction(policy, landed, key, 0)?,
                block,
            )
        };
        return Some(CreatureShot {
            parts: [0, landed],
            blocks: (None, block),
        });
    }
    let (physical, primary_block) = if matches!(ranged.damage, RangedDamage::Magic { .. }) {
        (0, HitBlock::Unblocked)
    } else if is_immune("physical") {
        (0, HitBlock::Immunity)
    } else {
        let (physical, block) = after_armor(physical)?;
        (
            creature_damage_response_with_reduction(
                policy,
                physical,
                "physical",
                if bow { 2 } else { 0 },
            )?,
            block,
        )
    };
    let key = element_key(element);
    let elemental = creature_damage_response_with_reduction(
        policy,
        elemental,
        key,
        if bow && key == "physical" { 2 } else { 0 },
    )?;
    let training = if element == Element::Physical {
        (None, primary_block)
    } else {
        (
            Some(primary_block),
            if is_immune(key) {
                HitBlock::Immunity
            } else {
                HitBlock::Unblocked
            },
        )
    };
    Some(CreatureShot {
        parts: [physical, elemental],
        blocks: training,
    })
}

// Distance weapons keep their elemental contribution in the secondary slot;
// wands/rods and elemental storm arrows store their ONLY primary in the elemental slot.
pub(super) fn native_health_primary_components(
    elemental_primary: bool,
    [physical, elemental]: [i64; 2],
    observation: Option<&crate::foundation::NativeHealthChangeObservation>,
) -> Option<[i64; 2]> {
    let Some(observation) = observation else {
        return Some([physical, elemental]);
    };
    let primary = |value: i64| {
        observation
            .primary(value.checked_neg()?)
            .ok()?
            .checked_neg()
    };
    if elemental_primary {
        Some([physical, primary(elemental)?])
    } else {
        Some([primary(physical)?, elemental])
    }
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn park_committed_ranged_shot_for_test(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        let mut permit = self.optional_spell_lane_permit().await.ok_or("lane")?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let index = attack.index(actor, session).ok_or("attack entry")?;
        let entry = &mut attack.entries[index];
        let content = self
            .active_generation
            .and_then(|a| a.native_gameplay())
            .ok_or("content")?;
        let room = self.rooms().gate_auto_attack().ok_or("room")?;
        let constants = AttackConstants::checked_in().ok_or("constants")?;
        let selected = super::drain::select_swing(
            entry,
            &runtime,
            &states,
            room,
            content.source_digest(),
            self.owner_now(),
            constants,
        )
        .ok_or("selected")?;
        let staged =
            Self::stage_ranged_shot(&runtime, &states, &objects, room, content, entry, &selected)
                .ok_or("stage")?;
        drop(attack);
        drop(objects);
        drop(states);
        drop(runtime);
        let attempt = self
            .prepare_ranged_shot(&permit, room, content, actor, session, &selected, &staged)
            .await
            .ok_or("prepared")?;
        let mut window = permit.open_commit_window(attempt, park);
        let a = window.attempt().clone();
        self.root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                a.fence,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await
            .map_err(|_| "commit")?;
        let attempt = window.install();
        // Lose the acknowledgement before installing runtime state. The ordinary next pass
        // must reconcile the exact receipt, without another unit, hit or training credit.
        permit.open_commit_window(attempt, park).park();
        Ok(())
    }
}

pub(super) fn analyser_element(
    element: Element,
) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    use oteryn_protocol_oteryn::damage_element::DamageElement as D;
    match element {
        Element::Physical => D::Physical,
        Element::Death => D::Death,
        Element::Earth => D::Earth,
        Element::Energy => D::Energy,
        Element::Fire => D::Fire,
        Element::Ice => D::Ice,
    }
}
