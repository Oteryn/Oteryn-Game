//! S17 native command composition. Account/password checks remain in Platform;
//! current Character/session facts are read from their existing owners.
#[path = "cast/viewer.rs"]
mod viewer;
use super::*;
use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::CastFactsRefusal;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::CastRuntimeConfig;
#[cfg(test)]
use oteryn_protocol_oteryn::cast::Message;

macro_rules! authority_methods {
    () => {
        fn cast_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn cast_end(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = ()> {
            async {}
        }
        fn cast_node(&self) -> Option<$crate::gameplay_transport::cast::CastNode> {
            None
        }
        fn cast_refresh(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = ()> {
            async {}
        }
        fn cast_heard(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _line: &oteryn_protocol_oteryn::chat::ChatLine,
        ) -> impl std::future::Future<Output = ()> {
            async {}
        }
        fn cast_effects(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _events: &[oteryn_protocol_oteryn::presentation::PresentationEvent],
        ) -> impl std::future::Future<Output = ()> {
            async {}
        }
        fn cast_live_chat(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Vec<(u32, Vec<u8>)>> {
            async { Vec::new() }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn cast_command(
            &self,
            admitted: connection::AdmittedSession,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.cast_wire(admitted, kind, payload).await
        }
        async fn cast_end(&self, admitted: connection::AdmittedSession) {
            if let (Some(node), Some(controller)) = (self.states.casts.get(), admitted.controller) {
                let _ = node
                    .service
                    .apply(
                        oteryn_gameplay_social::cast::service::Operation::TransportGone(
                            admitted.game_session_id,
                            controller.transport,
                        ),
                    )
                    .await;
            }
        }
        fn cast_node(&self) -> Option<crate::gameplay_transport::cast::CastNode> {
            if !crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES
                .iter()
                .any(|c| c.id == oteryn_protocol_oteryn::cast::CAPABILITY_CAST_VIEW_V1)
            {
                return None;
            }
            self.states.casts.get().cloned()
        }
        async fn cast_refresh(&self, admitted: connection::AdmittedSession) {
            self.cast_projection(admitted).await;
        }
        async fn cast_heard(
            &self,
            admitted: connection::AdmittedSession,
            line: &oteryn_protocol_oteryn::chat::ChatLine,
        ) {
            self.cast_public_line(admitted, line).await;
        }
        async fn cast_effects(
            &self,
            admitted: connection::AdmittedSession,
            events: &[oteryn_protocol_oteryn::presentation::PresentationEvent],
        ) {
            self.cast_public_effects(admitted, events).await;
        }
        async fn cast_live_chat(
            &self,
            admitted: connection::AdmittedSession,
        ) -> Vec<(u32, Vec<u8>)> {
            self.cast_chat_lines(admitted).await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::cast::CastNode;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn cast_facts(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Result<oteryn_gameplay_social::spectate::TargetFacts, CastFactsRefusal> {
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            match self.cast_facts_once(admitted).await {
                Err(CastFactsRefusal::HolderUnavailable)
                    if budget
                        .retries_unavailable(connection::AdmissionRefusal::Unavailable)
                        .await => {}
                result => return result,
            }
        }
    }

    async fn cast_facts_once(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Result<oteryn_gameplay_social::spectate::TargetFacts, CastFactsRefusal> {
        use CastFactsRefusal::{Gone, HolderUnavailable};

        let actor = admitted.runtime_actor.ok_or(Gone)?;
        let (current, _) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(admitted.game_session_id)
            .await
            .map_err(|error| {
                if error.is_holder_unavailable() {
                    HolderUnavailable
                } else {
                    Gone
                }
            })?;
        let fence = admitted.item_fence.ok_or(Gone)?;
        if item_fence_of(current) != Some(fence)
            || current.current_transport() != Some(admitted.controller.ok_or(Gone)?.transport)
            || current.session_state() != GameSessionState::Active
        {
            return Err(Gone);
        }
        let (_, vitals) = self
            .observe_actor_vitals(actor, admitted.game_session_id)
            .await
            .ok_or(Gone)?;
        let runtime = self.runtime.lock().await;
        let control = match runtime.house_observer(actor).map_err(|_| Gone)? {
            Some((session, _)) if session == admitted.game_session_id => {
                runtime.house_player_control_facts(actor, session)
            }
            Some(_) => return Err(Gone),
            None => runtime.player_control_facts(actor, admitted.game_session_id),
        };
        if !control.is_ok_and(|facts| facts.control_loss.is_none()) {
            return Err(Gone);
        }
        Ok(oteryn_gameplay_social::spectate::TargetFacts {
            authority: current,
            alive: vitals.health > 0,
            observable: true,
            house: None,
        })
    }

    pub(in crate::gameplay_transport) async fn cast_wire(
        &self,
        admitted: connection::AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.combat().cast_wire(admitted, kind, payload).await
    }
    pub(in crate::gameplay_transport) async fn cast_chat_lines(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Vec<(u32, Vec<u8>)> {
        self.combat().cast_chat_lines(admitted).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn cast_projection(
        &self,
        admitted: connection::AdmittedSession,
    ) {
        self.combat().cast_projection(admitted).await;
    }

    pub(super) async fn cast_projection_value(
        &self,
        admitted: connection::AdmittedSession,
        viewport: viewer::Viewport,
    ) -> Option<(
        Vec<domain::CharacterId>,
        oteryn_gameplay_social::cast::Scene,
        Vec<(
            domain::CharacterId,
            crate::durability::cast_consent::CastConsent,
        )>,
        Vec<world_spatial::EntityRef>,
    )> {
        use world_spatial::EntityKind;
        let actor = admitted.runtime_actor?;
        let channel = self.observe_channel_entities(actor).await?;
        let mut selected = world_spatial::SessionVisibility::default()
            .snapshot(&channel, &mut |_| Ok(()))
            .ok()?;
        if !viewport.matches_runtime(selected.actor_position) {
            return None;
        }
        selected.entities.retain(|e| viewport.visible(e.position));
        let players = {
            let runtime = self.runtime.lock().await;
            // Lock order stays runtime -> spell states, without awaiting under
            // the world guard. Unknown current visibility yields a safe slate.
            let states = self.states.spell_states.try_lock().ok()?;
            let now = self.owner_now().get();
            let needed = |entry: ExactActorRef| {
                selected.entities.iter().any(|e| {
                    e.kind == EntityKind::Player
                        && e.entity.identity == entry.placement_identity()
                        && e.entity.generation == entry.actor_local_generation()
                })
            };
            let hidden = |entry, session, house: bool| -> Option<bool> {
                if session == admitted.game_session_id {
                    return Some(false);
                }
                let player = if house {
                    states
                        .actors
                        .iter()
                        .find(|(held, held_session, _)| *held == entry && *held_session == session)
                        .map(|(_, _, state)| state)?
                } else {
                    states.get(&runtime, entry, session)?
                };
                let spell = player.owned_conditions();
                let owned = if house {
                    runtime
                        .house_actor_conditions_at(entry, session, now)
                        .ok()?
                } else {
                    runtime
                        .actor_conditions_at(entry, Some(session), now)
                        .ok()?
                };
                if !spell.accepts_time(now) || !owned.accepts_time(now) {
                    return None;
                }
                Some(
                    player.equipped_invisible(now)
                        || spell.invisible_at(now)
                        || owned.invisible_at(now),
                )
            };
            let mut players = Vec::new();
            if let Some((session, _)) = runtime.house_observer(actor).ok()? {
                for entry in runtime.house_visible_players(actor, session).ok()? {
                    if !needed(entry.actor) {
                        continue;
                    }
                    let (session, state) = runtime.house_observer(entry.actor).ok()??;
                    players.push((
                        entry.actor,
                        state.lease.character_id(),
                        entry.position,
                        hidden(entry.actor, session, true)?,
                    ));
                }
            } else {
                for (entry, position, session) in runtime.positioned_melee_player_rows().ok()? {
                    if !needed(entry) {
                        continue;
                    }
                    if let Some(session) = session {
                        let lease = runtime.bound_attacker_lease(entry, session).ok()?;
                        players.push((
                            entry,
                            lease.character_id(),
                            position.position(),
                            hidden(entry, session, false)?,
                        ));
                    }
                }
            }
            players
        };
        let origin = selected.actor_position;
        let mut visible = Vec::new();
        let mut actors = Vec::new();
        let mut shown = Vec::new();
        for entity in &selected.entities {
            if entity.kind != EntityKind::Player {
                if viewer::project_actor(&mut actors, entity, origin, false)? {
                    shown.push(entity.entity);
                }
                continue;
            }
            let (_, character, position, hidden) = players.iter().find(|(actor, _, _, _)| {
                actor.placement_identity() == entity.entity.identity
                    && actor.actor_local_generation() == entity.entity.generation
            })?;
            if !viewer::project_actor(&mut actors, entity, origin, *hidden)? {
                continue;
            }
            shown.push(entity.entity);
            // Recheck positions after the async census. An invisibility change
            // cannot turn a stale hidden position into a released public frame.
            if position.x != entity.position.x
                || position.y != entity.position.y
                || position.floor != entity.position.floor
            {
                return None;
            }
            visible.push(domain::CharacterId::from_bytes(*character.as_bytes()).ok()?);
            if visible.len() > 128 {
                return None;
            }
        }
        let consent = self
            .root
            .read_cast_consents(self.holder, &visible)
            .await
            .ok()?;
        Some((
            visible,
            oteryn_gameplay_social::cast::Scene {
                tiles: Vec::new(),
                actors,
            },
            consent,
            shown,
        ))
    }
}
