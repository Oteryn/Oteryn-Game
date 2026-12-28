//! Core part of `gameplay_transport::actor_spell::non_player_field_contact`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;

impl ChannelSpellStates {
    pub fn prepare_non_player_field_contact(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        destination: crate::foundation::MovementLocalPosition,
        contact: NonPlayerFieldContact,
    ) -> Result<PreparedNonPlayerFieldContact, crate::movement::MovementError> {
        if contact.content != runtime.content_pin().server_artifact_digest()
            || runtime.assert_actor_spell_unreserved(actor).is_err()
        {
            return Err(crate::movement::MovementError::NotQualified);
        }
        let index = self
            .index(actor, session)
            .ok_or(crate::movement::MovementError::NotQualified)?;
        let before = self
            .get(runtime, actor, session)
            .ok_or(crate::movement::MovementError::NotQualified)?;
        let protected = runtime
            .current_player_reentry_protection(actor, session, now_us)
            .map_err(crate::movement::MovementError::Actor)?;
        let root = GameplayDecisionRoot::from_bytes(contact.content);
        let mut occurrence_bytes = [0; 16];
        let digest = Sha256::digest(contact.source.as_bytes());
        occurrence_bytes.copy_from_slice(&digest[..16]);
        let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now: now_us,
            base_speed: 1,
            mana_shield_capacity: 0,
            target_reentry_protected: protected,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes(occurrence_bytes),
        };
        let ruse_occurrence = format!("field-entry:{}:{now_us}", contact.source);
        let mut hit_index = 0;
        let mut dodged = 0;
        let stage_hit = |state: &PlayerSpellState, amount, element, now| {
            let index = hit_index;
            hit_index += 1;
            if amount > 0
                && crate::spell::actor_conditions::ruse_dodges(
                    runtime,
                    actor,
                    state,
                    ruse_occurrence.as_bytes(),
                    index,
                )
            {
                dodged += 1;
                return Some((
                    state.clone(),
                    crate::ability::creature_bite::floor_creature_damage(state.vitals().health, 0),
                ));
            }
            crate::spell::actor_conditions::stage_typed_hit_at_position(
                runtime,
                actor,
                destination,
                state,
                amount,
                crate::player_lethal::PlayerHitKind::from_dot(element),
                now,
            )
            .ok()
        };
        let staged = match contact.origin {
            NonPlayerFieldOrigin::Creature => before.stage_creature_field_contact(
                contact.source,
                &contact.definition,
                &facts,
                contact.element,
                stage_hit,
            ),
            NonPlayerFieldOrigin::Environment => before.stage_environment_field_contact(
                contact.source,
                &contact.definition,
                &facts,
                contact.element,
                stage_hit,
            ),
        };
        let (mut next, damage) = staged.ok_or(crate::movement::MovementError::NotQualified)?;
        // A fully dodged application does not install a field condition.
        if dodged > 0 && dodged == hit_index && damage == 0 {
            next = before.clone();
        }
        let changed = next != *before;
        let death = if next.vitals().health == 0 {
            self.deaths
                .try_reserve(1)
                .map_err(|_| crate::movement::MovementError::NotQualified)?;
            Some((self.mint_death)().ok_or(crate::movement::MovementError::NotQualified)?)
        } else {
            None
        };
        Ok(PreparedNonPlayerFieldContact {
            index,
            next,
            changed,
            death,
            origin: contact.origin,
        })
    }
}
