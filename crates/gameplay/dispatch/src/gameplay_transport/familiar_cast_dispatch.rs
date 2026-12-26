//! Source-qualified transport dispatch and retries of the original familiar owner intent.
//! This child uses the existing Channel owners and registered access producer.
use super::super::super::spell_access_facts::CurrentSpellAccessOwner;
use super::super::NativeCastDispatch;
use super::super::native_combat_cast::CastCaller;
use super::*;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::familiar_cast::dispatch::matches_replayed_familiar_profile;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_familiar_deaths<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Result<usize, ()> {
        self.combat()
            .drain_familiar_deaths(actor, session, access)
            .await
    }
    pub(in crate::gameplay_transport) async fn end_familiars_at_owner_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        occurrence: crate::durability::character_death::PlayerDeathOccurrence,
    ) -> Result<usize, ()> {
        self.combat()
            .end_familiars_at_owner_death(actor, session, occurrence)
            .await
    }
    pub(in crate::gameplay_transport) async fn cast_native_familiar<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        caller: CastCaller,
    ) -> NativeCastDispatch {
        self.combat()
            .cast_native_familiar(actor, session, command_id, intent, access, caller)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn cast_native_familiar_inner<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        active_spell: bool,
        caller: CastCaller,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        self.combat()
            .cast_native_familiar_inner(
                actor,
                session,
                command_id,
                intent,
                access,
                active_spell,
                caller,
                lane,
            )
            .await
    }

    /// Resumes a parked familiar attempt on its own retained retry path under the held lane
    /// (§1.6), like `resolve_parked_native`. The caller moved the attempt into the caster's
    /// marker.
    pub(in crate::gameplay_transport) async fn resolve_parked_familiar(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_familiars,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let active_spell = self
            .spells
            .source_indexed(intent.spell)
            .is_some_and(|(_, active)| active);
        let dispatch = self
            .cast_native_familiar_inner(
                actor,
                session,
                command,
                &intent,
                &*access,
                active_spell,
                CastCaller::Reconcile,
                Some(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::super::PendingSpellMarker::take_attempt(
                &mut states.pending_familiars,
                actor,
                session,
            )
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_familiar)
                .park();
        }
        super::super::native_combat_cast::dispatch_outcome_token(&dispatch)
    }

    pub(in crate::gameplay_transport) async fn reconcile_pending_familiar_for_control_loss<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<NativeCastDispatch> {
        self.combat()
            .reconcile_pending_familiar_for_control_loss(actor, session, access)
            .await
    }

    pub(in crate::gameplay_transport) async fn retry_waiting_familiar_return<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Result<bool, ()> {
        self.combat()
            .retry_waiting_familiar_return(actor, session, access)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use super::*;

    fn profile(name: &str) -> crate::spell::native::CompiledNativeSpell {
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/spell-authoring/samples/native-spell-profiles.json"
        ))
        .expect("canonical source-qualified catalog");
        let row = catalog["profiles"]
            .as_array()
            .expect("profiles")
            .iter()
            .find(|v| v["name"] == name)
            .expect("source profile");
        crate::spell::native::spell_from_bundle(
            &serde_json::json!({"spell":row["spell"]}),
            &row["dependencies"],
        )
        .expect("canonical profile qualifies")
    }

    #[test]
    fn exact_installed_familiar_replay_cannot_substitute_source_profile_or_extra_binding() {
        let knight = profile("Knight familiar");
        let druid = profile("Druid familiar");
        let mut value = knight.spell().clone();
        value.as_object_mut().expect("spell object").insert(
            "source_companion_touches".into(),
            serde_json::json!("actual-owner-touch-seal-fixture"),
        );
        let bytes = serde_json::to_vec(&value).expect("ledger binding");
        assert!(matches_replayed_familiar_profile(&bytes, &knight));
        assert!(!matches_replayed_familiar_profile(&bytes, &druid));
        value["source_companion_touches"] = serde_json::json!([]);
        assert!(!matches_replayed_familiar_profile(
            &serde_json::to_vec(&value).unwrap(),
            &knight
        ));
        value["source_companion_touches"] = serde_json::json!("actual-owner-touch-seal-fixture");
        value["unexpected_source"] = serde_json::json!(true);
        assert!(!matches_replayed_familiar_profile(
            &serde_json::to_vec(&value).unwrap(),
            &knight
        ));
        assert!(!matches_replayed_familiar_profile(b"[]", &knight));
        assert!(!matches_replayed_familiar_profile(b"invalid json", &knight));
    }

    #[test]
    fn source_death_cleanup_does_not_read_commercial_benefits_but_requires_matching_owner_and_creature()
     {
        use oteryn_gameplay_spell_rules::native_companions::{
            CompanionFacts, CompanionPlan, FamiliarAction, FamiliarFacts, plan,
        };
        let source = profile("Knight familiar");
        let params = &source.spell()["execution"]["native_behavior"]["parameters"];
        // Explicit N/A representations for source inputs the Death branch never reads;
        // this pure case grants no Premium or live actor capability.
        let mut facts = FamiliarFacts {
            event: FamiliarEvent::FamiliarDeath,
            vocation: "knight".into(),
            premium: false,
            level: 0,
            account_at_least_god: false,
            owned_summons: 0,
            spawn_room: false,
            chosen_look: 0,
            has_vocation_look: false,
            owner_current_speed: 0,
            familiar_base_speed: 0,
            familiar_minutes: 0,
            vip: false,
            vip_reduction_minutes: 0,
            cooldown_rate: 0.0,
            now_unix: 1000,
            saved_expiry_unix: 2000,
            last_logout_unix: 0,
            owner_present: true,
            creature_present: true,
            creature_name: "Knight familiar".into(),
            matching_summon_ids: Vec::new(),
            dx: 0,
            dy: 0,
            dz: 0,
            owner_tile_is_teleport: false,
        };
        let expected = CompanionPlan::Familiar(vec![
            FamiliarAction::StoreExpiry(1000),
            FamiliarAction::CancelAndResetWarnings,
        ]);
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts.clone())).unwrap(),
            expected
        );
        facts.premium = true;
        facts.level = 1000;
        facts.account_at_least_god = true;
        facts.vip = true;
        facts.familiar_minutes = 30;
        facts.cooldown_rate = 1.0;
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts.clone())).unwrap(),
            expected
        );
        facts.owner_present = false;
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts.clone())).unwrap(),
            CompanionPlan::Familiar(Vec::new())
        );
        facts.owner_present = true;
        facts.creature_name = "Unrelated creature".into();
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts)).unwrap(),
            CompanionPlan::Familiar(Vec::new())
        );
    }
}
