//! The connection authority contract and production composition.

use super::*;
use crate::gameplay_transport::item_use::from_memory::{CarriedUse, Remembered, StoredItems};
use crate::gameplay_transport::rune_use_bridge::CarriedRuneSource;

mod composed;
#[cfg(test)]
pub(in crate::gameplay_transport) use composed::HOUSE_MOVE_PROBE_BUSY;

fn command_binding_matches(admitted: AdmittedSession) -> bool {
    admitted.runtime_actor.is_some_and(|actor| {
        actor.runtime_scope().world_id() == admitted.world_id
            && actor
                .channel_id()
                .is_none_or(|id| id == admitted.channel_id)
    }) && admitted.item_fence.is_none_or(|fence| {
        fence.game_session_id == admitted.game_session_id
            && fence.connection_generation.get() == admitted.continuity.connection_generation
            && fence.runtime_scope.world_id() == admitted.world_id
    })
}

/// One bounded read of the account's immutable achievement facts and its watermark.
/// Production supplies all keys, with names and points resolved by the active catalogue.
/// `None` facts retain the watermark-only contract for injected transport authorities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AchievementNoticeObservation {
    pub watermark: AchievementWatermark,
    pub facts: Option<Vec<oteryn_protocol_oteryn::achievement_notices::AchievementEarned>>,
}

/// Native depot page data from one owner read. Item identities never enter the
/// ordinal-only depot wire reply. This observation grants neither reach nor custody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotObservation {
    pub reply: oteryn_protocol_oteryn::depot::DepotReply,
    /// Exact instance identities, paired with the corresponding reply ordinals.
    pub items: Vec<(u64, [u8; 16])>,
}

/// The owning fresh-admission authority. Production composes the real owners;
/// nothing on the transport side can mark a connection admitted.
pub trait FreshAdmissionAuthority {
    fn reconcile_jail(
        &self,
        _admitted: AdmittedSession,
        _joining: bool,
    ) -> impl Future<Output = bool> {
        async { true }
    }

    /// Check the exact controller before command ingress reaches any owner hooks.
    fn command_controller_current(&self, admitted: AdmittedSession) -> impl Future<Output = bool> {
        async move {
            command_binding_matches(admitted)
                // For a transport-only admission, the issuing authority owns actor
                // validation and there is no controller or retained command binding.
                || (admitted.runtime_actor.is_some()
                    && admitted.controller.is_none()
                    && admitted.item_fence.is_none()
                    && self.session_commands().is_none())
        }
    }

    /// Returns only the proof durably bound to this admitted controller.
    fn reconnect_controller_current(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = bool> {
        async { true }
    }

    fn replay_or_fence(
        &self,
        _admitted: AdmittedSession,
        _command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> impl Future<
        Output = Result<
            Option<crate::durability::command_replay::CommandReceipt>,
            crate::durability::DurabilityError,
        >,
    > {
        async { Ok(None) }
    }

    fn issue_reconnect_proof(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, AdmissionRefusal>> {
        async { Ok(None) }
    }

    /// Complete only the final spell participant under this connection's admitted fence.
    fn repair_pending_spells(&self, _admitted: AdmittedSession) -> impl Future<Output = bool> {
        async { false }
    }

    #[doc(hidden)]
    fn settle_unpublished_join(
        &self,
        pending: &mut UnpublishedJoin,
        ended: AdmittedSession,
    ) -> impl Future<Output = Result<AdmittedSession, ()>> {
        let _ = pending;
        async move { Ok(ended) }
    }

    fn deferred_appearance(
        &self,
        _empty_outfit: bool,
        _entities: &[WireEntityRef],
    ) -> Option<super::super::appearance_change::observation::Observation> {
        None
    }

    /// One bounded cadence body; production retains its root's fairness grant across passes.
    fn background_operation<F: Future>(&self, future: F) -> impl Future<Output = F::Output> {
        future
    }

    /// Informational operator publication, read only after authoritative admission.
    fn client_bulletin(&self) -> impl Future<Output = Option<String>> {
        async { None }
    }
    /// Standalone public World information. This hook never grants admission.
    fn world_login_info(
        &self,
        _world: [u8; 16],
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::daily_boost::login::WorldInfo>> {
        async { None }
    }
    /// A command of this session may have changed the stored values its steps use.
    fn drop_owner_copies(&self, _session: crate::foundation::GameSessionId) {}
    /// NX-1: current durable bans/kicks and session staff flags; independent of presentation capabilities.
    fn staff_refresh(&self, _admitted: AdmittedSession) -> impl Future<Output = bool> {
        async { true }
    }
    /// A closing account uses the existing activity/terminal-release owners.
    fn account_closure_check(&self, _admitted: AdmittedSession) -> impl Future<Output = bool> {
        async { false }
    }

    /// One read-only presentation frame for a batch; default reference fixtures
    /// retain their legacy positive-z wire. Production independently proves pins.
    fn native_map_cue_uses_native_floor(&self) -> impl Future<Output = Option<bool>> {
        async { Some(false) }
    }

    /// Post-auth observation-only presentation frame. The production House
    /// adapter must derive it from this exact current actor/session custody.
    fn native_current_actor_map_cue_frame(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<bool>> {
        async { self.native_map_cue_uses_native_floor().await }
    }

    /// Read-only current native presentation source; never an offer for casting.
    fn native_world_presentation_available(&self) -> impl Future<Output = bool> {
        async { false }
    }

    /// Durability root required by the production admission owner.
    fn admission_durability_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        None
    }

    fn item_move_holder_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        None
    }

    #[cfg(test)]
    fn test_durability_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        None
    }

    fn mana_shield_remaining(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<u32>> {
        async { None }
    }

    fn observe_sounds(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _after: u64,
    ) -> impl Future<
        Output = Option<(
            u64,
            Vec<oteryn_protocol_oteryn::presentation::PresentationEvent>,
        )>,
    > {
        async { None }
    }

    /// Native movement effects committed by special-tile entry after `after`.
    fn observe_movement_effects(
        &self,
        _after: u64,
    ) -> Vec<(u64, crate::map::overlay::TilePos, u16)> {
        Vec::new()
    }
    /// Current actor-scoped native effects. Unimplemented authorities are
    /// closed: the legacy map stream cannot establish named-House custody.
    fn observe_current_actor_movement_effects(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _after: u64,
    ) -> impl Future<Output = Vec<(u64, crate::map::overlay::TilePos, u16)>> {
        async { Vec::new() }
    }
    fn observe_movement_speech(
        &self,
        _after: u64,
    ) -> Vec<(u64, crate::map::facts::MovementSpeech)> {
        Vec::new()
    }
    fn observe_creature_visuals(
        &self,
        _after: u64,
    ) -> Vec<(u64, crate::map::facts::CreatureVisualKind)> {
        Vec::new()
    }
    /// Select the complete native owner for a committed activity successor.
    /// Transport fixtures and the existing House custody path keep their owner.
    fn resolve_native_scope(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<Self>, ()>>
    where
        Self: Sized,
    {
        async { Ok(None) }
    }
    fn boss_activity_command(
        &self,
        _admitted: AdmittedSession,
        _id: u64,
        _kind: u32,
        _payload: &[u8],
    ) -> impl Future<Output = Option<(crate::foundation::CommandStatus, Vec<u8>)>> {
        async { Some((crate::foundation::CommandStatus::Rejected, Vec::new())) }
    }
    fn settle_activity_connection(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<AdmittedSession, ()>> {
        async move { Ok(admitted) }
    }
    fn current_activity_connection(&self, admitted: AdmittedSession) -> AdmittedSession {
        admitted
    }
    fn remember_activity_connection(&self, _admitted: AdmittedSession) -> bool {
        true
    }
    fn pending_activity_switch(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<
        Output = Result<
            Option<crate::gameplay_transport::activity_runtime::ActivityConnectionSwitch>,
            (),
        >,
    > {
        async { Ok(None) }
    }
    fn finish_activity_switch(
        &self,
        _source: AdmittedSession,
        _destination: AdmittedSession,
    ) -> bool {
        true
    }
    /// Local bookkeeping only, after the listener has completed all callbacks
    /// for this exact socket/loss lifecycle. Cancellation or an unknown durable
    /// outcome must retain the aliases needed by the existing recovery owners.
    fn finish_activity_connection_lineage(&self, _admitted: AdmittedSession) {}
    fn analyser_snapshot(&self, _admitted: AdmittedSession) -> impl Future<Output = Option<bool>> {
        async { Some(false) }
    }
    fn analyser_next(&self, _admitted: AdmittedSession) -> impl Future<Output = Option<Vec<u8>>> {
        async { None }
    }
    mechanic_authority_methods!();
    /// KEYDOOR-1: use a resolved carried/map key on a non-movable map door.
    fn use_key_on_door(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _key: ItemKey,
        _door: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }
    /// A busy holder can defer dispatch. Serve loops distinguish contention and
    /// deadlines from lost authority and preserve work that may have been issued.
    fn activity_transfer_input(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Result<(), crate::durability::DurabilityError>> {
        async { Ok(()) }
    }
    fn reauthorize_retained_reply(
        &self,
        _admitted: AdmittedSession,
        target: Option<[u8; 16]>,
        _profile: bool,
        _badges: &[oteryn_protocol_oteryn::cyclopedia_character::Badge],
    ) -> impl Future<Output = Result<bool, crate::durability::DurabilityError>> {
        async move { Ok(cfg!(test) && target.is_none()) }
    }
    fn activity_scope_snapshot(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Result<ActivityScopeProjection, ()>> {
        async { Ok(ActivityScopeProjection::Unclassified) }
    }

    fn house_transfer_input(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Result<(), crate::durability::DurabilityError>> {
        async { Ok(()) }
    }
    fn observe_house_map(
        &self,
        _admitted: AdmittedSession,
        _view: &mut SessionMapView,
        _items: &mut SessionItemView,
    ) -> impl Future<Output = Option<Result<Option<MapUpdate>, MapViewError>>> {
        async { None }
    }

    fn house_scope_ack(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<(u64, Vec<u8>)>, ()>> {
        async { Ok(None) }
    }
    fn house_transfer(
        &self,
        _admitted: AdmittedSession,
        _command: u64,
        _body: &[u8],
    ) -> impl Future<Output = super::super::house_transfer::TransferResult> {
        async { crate::gameplay_transport::ReceiptOutcome::Committed((None, Vec::new())) }
    }
    fn gameplay_idle_policy(&self) -> super::GameplayIdlePolicy {
        super::GameplayIdlePolicy::default()
    }

    /// Server clock; deterministic transport qualification may supply a controlled clock.
    fn gameplay_idle_now(&self) -> tokio::time::Instant {
        tokio::time::Instant::now()
    }

    /// Copy the authoritative idle state after its existing owner changes it.
    /// This hook does not classify input or maintain another activity clock.
    fn observe_gameplay_idle(&self, _admitted: AdmittedSession) {}

    /// `(training, no_logout_tile)` from the existing owners. Unknown facts defer idle removal.
    fn gameplay_idle_exemptions(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<(bool, bool)>> {
        async { Some((false, false)) }
    }
    /// PREMCHAN: the bounded list of Game Channels served by this owner. This node currently
    /// serves exactly one Channel. No routing or admission authority is granted by the list.
    fn channel_list(&self) -> Option<Vec<u8>> {
        None
    }
    /// The production session owner retains command truth across connection replacement.
    /// Transport-only authorities may omit the resumable command directory.
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        None
    }
    fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>>;

    /// FND-04B §20 same-session reauthenticated recovery of a lost GameSession. Only an
    /// authority-committed switch returns the resumed session; the transport never infers
    /// one from the attempt.
    fn resume(
        &self,
        _attempt: ResumeAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>> {
        async { Err(AdmissionRefusal::Unavailable) }
    }

    /// OPS-SAVE-2: one admitted session's input permit. Quiescing for shutdown or unresolved
    /// gameplay work in that session refuses new effects. Injected authorities are ungated.
    fn enter_input(
        &self,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<InputPermit<'_>>> {
        async { Some(InputPermit::ungated()) }
    }

    /// Drain an original command under the shutdown gate without admitting its replacement
    /// as gameplay input or running the replacement's callback reconciliation.
    fn enter_receipt_recovery(&self) -> impl Future<Output = Option<InputPermit<'_>>> {
        async { Some(InputPermit::ungated()) }
    }

    /// The capabilities this server offers at fresh admission (CAP-NEG-1). Production offers
    /// the registry's offered set; tests inject theirs.
    fn offered_capabilities(&self) -> &'static [OfferedCapability] {
        PRODUCTION_OFFERED_CAPABILITIES
    }

    /// The admitted actor's current own-actor observation for the initial snapshot, or `None`
    /// when this authority serves no gameplay (transport-only fixtures).
    fn observe(
        &self,
        _actor: ExactActorRef,
    ) -> impl Future<Output = Option<WorldSpatialObservation>> {
        async { None }
    }

    fn observe_projected_entities(
        &self,
        actor: ExactActorRef,
        selected: SelectedCapabilities,
    ) -> impl Future<Output = Result<ChannelEntities, AdmissionRefusal>> {
        async move {
            if selected.contains(
                oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
            ) {
                self.observe_named_visible_entities_result(actor).await
            } else {
                self.observe_visible_entities(actor)
                    .await
                    .ok_or(AdmissionRefusal::Rejected)
            }
        }
    }

    /// S-ENTNAME: the same visibility read enriched with names for capability 286.
    fn observe_named_visible_entities(
        &self,
        actor: ExactActorRef,
    ) -> impl Future<Output = Option<ChannelEntities>> {
        self.observe_visible_entities(actor)
    }

    /// Periodic named visibility distinguishes holder contention from a lost observation.
    fn observe_named_visible_entities_result(
        &self,
        actor: ExactActorRef,
    ) -> impl Future<Output = Result<ChannelEntities, AdmissionRefusal>> {
        async move {
            Box::pin(self.observe_named_visible_entities(actor))
                .await
                .ok_or(AdmissionRefusal::Rejected)
        }
    }

    /// VIS-3 (MOVE-RL-11 §4): every entity of the admitted actor's Channel with the actor's own
    /// identity among them, read in one Channel-owner work item, for domain 1 under capability 6.
    /// `None` when it cannot be read: a session that selected capability 6 then fails closed.
    /// An authority that knows no other entity (a fixture) shows the own actor alone, from
    /// [`Self::observe`].
    fn observe_visible_entities(
        &self,
        actor: ExactActorRef,
    ) -> impl Future<Output = Option<ChannelEntities>> {
        async move {
            let own = self.observe(actor).await?;
            let identity = actor.placement_identity();
            Some(ChannelEntities {
                content_generation: own.content_generation,
                observer: identity,
                entities: vec![ChannelEntity {
                    source_icons:
                        oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(
                        ),
                    motion: None,
                    display_name: None,
                    health_percent: 100,
                    direction: oteryn_protocol_oteryn::world_spatial::StepDirection::South,
                    kind: VisibleKind::Player,
                    identity,
                    generation: actor.actor_local_generation(),
                    position: own.actor_position,
                    revision: 0,
                }],
                lights: EntityLights::new(),
                observed_at_ms: 0,
            })
        }
    }

    /// The Channel's current `WORLD_OBJECT_OVERLAY` for the join/resync snapshot (USE-WIRE-V1,
    /// #162 5868482467), or `None` when this authority serves no gameplay (transport-only
    /// fixtures).
    fn observe_world_object_overlay(
        &self,
    ) -> impl Future<Output = Option<WorldObjectOverlayEntry>> {
        async { None }
    }

    /// One `WORLD_ACTOR_STEP_INTENT` for the admitted actor, applied by the Channel owner.
    fn step(
        &self,
        _actor: ExactActorRef,
        _direction: StepDirection,
    ) -> impl Future<Output = StepOutcome> {
        async { StepOutcome::rejected() }
    }

    /// SPEED-1: one paced `WORLD_ACTOR_STEP_INTENT`, the step and, only when it moved, its step
    /// duration (CONDITIONS-0 §4.2), which the connection's pacing clock waits for before the
    /// next step runs. Without a duration the clock is unchanged: fixtures that serve no
    /// Movement owner keep this default and are unpaced.
    fn paced_step(
        &self,
        actor: ExactActorRef,
        _session: GameSessionId,
        direction: StepDirection,
    ) -> impl Future<Output = (StepOutcome, Option<std::time::Duration>)> {
        async move { (self.step(actor, direction).await, None) }
    }

    /// Physical committed movement observation; it does not grant client input.
    /// Call after the actor's pace clock and movement guards are settled.
    fn committed_paced_movement(
        &self,
        _admitted: AdmittedSession,
        _moved_to: Option<oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation>,
    ) -> impl Future<Output = ()> {
        async {}
    }

    fn turn_actor_valid(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// An in-place turn in the admitted actor's current owner context.
    fn turn_actor(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _direction: StepDirection,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// USE-AUTOWALK-1: resolve an action's current target and find one bounded adjacent route.
    /// `Ok(None)` leaves unsupported/stale targets to their normal handler; `Err` is no path.
    fn item_walk_route(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _target: super::super::AutoWalkTarget,
    ) -> impl Future<Output = Result<Option<super::super::AutoWalkRoute>, ()>> {
        async { Ok(None) }
    }

    /// One ordinary paced step, atomically refusing a queue whose position revision changed.
    fn item_walk_step(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _expected: crate::foundation::MovementPositionSnapshot,
        _direction: StepDirection,
        _follow: Option<(ExactActorRef, crate::foundation::MovementPositionSnapshot)>,
    ) -> impl Future<
        Output = (
            StepOutcome,
            Option<std::time::Duration>,
            Option<crate::foundation::MovementPositionSnapshot>,
        ),
    > {
        async { (StepOutcome::rejected(), None, None) }
    }

    /// Recheck the queue after its last pacing wait, before retrying the item action.
    fn item_walk_valid(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _expected: crate::foundation::MovementPositionSnapshot,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// CHASE-1 (RANGED-0 §8): the server-driven chase step of `actor` due now, taken like
    /// [`Self::paced_step`] and answered the same way; `None` when the chase takes no step.
    /// Fixtures without a chase keep this default.
    fn chase_step(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<(StepOutcome, Option<std::time::Duration>)>> {
        async { None }
    }

    /// CHASE-1 (`RANGED0-RL-03`): whether `actor`'s chase has a due search the Channel budget
    /// has not admitted yet. Fixtures without a chase keep this default.
    fn chase_search_waiting(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// CHASE-1 (RANGED-0 §8): the actor-owned pacing deadline of `actor` still ahead, which a
    /// replaced or resumed connection starts from. Fixtures without one keep this default.
    fn actor_step_deadline(
        &self,
        _actor: ExactActorRef,
    ) -> impl Future<Output = Option<tokio::time::Instant>> {
        async { None }
    }

    /// CHASE-1: claim `actor`'s pacing clock for one step of the connection owning `holder`,
    /// atomically with the check; `Some` with when to ask again while it is still held.
    fn begin_actor_step(
        &self,
        _actor: ExactActorRef,
        _holder: &std::sync::Arc<()>,
    ) -> impl Future<Output = Option<tokio::time::Instant>> {
        async { None }
    }

    /// CHASE-1: the step `holder` claimed ended; `actor`'s pacing clock is now due at `due`, or
    /// free.
    fn record_actor_step_deadline(
        &self,
        _actor: ExactActorRef,
        _holder: &std::sync::Arc<()>,
        _due: Option<tokio::time::Instant>,
    ) -> impl Future<Output = ()> {
        async {}
    }

    /// CHASE-1: a client step of `actor` arrived; it wins over the chase, whose route is dropped.
    fn yield_chase_to_client(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = ()> {
        async {}
    }

    /// STEP-PACE-WIRE-1 rollout switch: whether a capability 13 session's step results carry the
    /// `step_wait_ms` receipt. Off by default: the process switch
    /// [`step_wait_receipts_enabled`] (`OTERYN_STEP_WAIT_RECEIPTS=1`). Read once per connection.
    fn step_wait_receipts(&self) -> bool {
        step_wait_receipts_enabled()
    }

    /// CLOCK-1 (§11.2): the UTC time fact the World clock is read at, in milliseconds. `None`
    /// when it cannot be read: a session that selected capability 19 then fails closed.
    fn world_clock_utc_ms(&self) -> Option<u64> {
        crate::world_clock::now_utc_ms()
    }

    /// WEATHER-1 (D1025/D1026/D1448): the weather source, or `None`. With `None` capability 26 is
    /// never offered at fresh admission, and a session that selected it earlier is sent one full
    /// `Unavailable`. The default is `None` (fail closed): only an authority that has resolved
    /// the retained World binding for its World exposes a source (D1027 gate in the production
    /// authority).
    fn world_weather(&self) -> Option<&WorldWeatherSource> {
        None
    }

    /// A deferred read leaves the connection's mailbox available for another attempt.
    fn take_party_membership_notices(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<Vec<crate::durability::world_party::MembershipNotice>>> {
        async { Some(Vec::new()) }
    }

    /// PARITY-EVENT-CALLBACKS-1: the Channel's currently due server-save countdown minute.
    fn server_save_countdown(
        &self,
    ) -> Option<crate::gameplay_transport::server_save_countdown::DueServerSaveCountdown> {
        None
    }

    /// World-configured login text; empty means no message.
    fn server_motd(&self) -> &str {
        ""
    }

    fn leader_monster_killed_available(&self) -> bool {
        false
    }

    fn server_messages_joined(&self, _admitted: AdmittedSession) -> bool {
        true
    }

    fn server_messages_left(&self, _admitted: AdmittedSession) {}

    fn take_server_notice(
        &self,
        _admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::zones_nologout::ServerNotification> {
        None
    }

    fn server_messages_changed(&self, _admitted: AdmittedSession) -> impl Future<Output = ()> {
        std::future::pending()
    }

    fn set_raid_subscription(&self, _admitted: AdmittedSession, _subscribed: bool) -> Option<bool> {
        None
    }

    fn record_delivered_raid_notice(&self, _admitted: AdmittedSession) {}

    fn acknowledge_delivered_raid_notice(
        &self,
        _admitted: AdmittedSession,
        _revision: Option<u64>,
    ) -> Option<bool> {
        None
    }

    /// Channel-local revision for deadline changes that may affect inventory.
    fn item_deadline_epoch(&self) -> u64 {
        0
    }

    /// Consume the bounded display notification for a background inventory change.
    fn take_newhaven_inventory_changed(&self, _session: GameSessionId) -> bool {
        false
    }

    fn take_tutorial_notice(
        &self,
        _session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::tutorial_notices::TutorialNotice> {
        None
    }

    /// ITEM-TIMED-1: one bounded timed-item payload; None preserves an unknown commit.
    fn timed_item(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _payload: &[u8],
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Option<Vec<u8>>> {
        async {
            oteryn_protocol_oteryn::timed_item::encode_timed_item_result(
                oteryn_protocol_oteryn::timed_item::TimedItemResult::refused(
                    oteryn_protocol_oteryn::timed_item::TimedDisposition::Rejected,
                ),
            )
            .ok()
        }
    }

    /// An ambiguous quest callback commit has no terminal command result yet.
    fn quest_callback_unresolved(&self, _session: GameSessionId) -> impl Future<Output = bool> {
        async { false }
    }

    /// Reconcile retained callback truth before opening a resumed command stream/snapshot.
    fn prepare_quest_callback_resume(
        &self,
        _admitted: &mut AdmittedSession,
    ) -> impl Future<Output = bool> {
        async { true }
    }

    /// One `USE_INTENT` for the admitted actor against a world-object placement (USE-WIRE-V1,
    /// #162 5868482467), applied by the Channel owner.
    ///
    /// `command_id` is the FND-02 CommandId of the `USE` and `item_fence` the admitted session's
    /// [`AdmittedSession::item_fence`]; a chest `USE` keys its fenced MINT by both (C2).
    fn use_event_world_object(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    fn use_object(
        &self,
        _actor: ExactActorRef,
        _use: UseCommand,
        _target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = UseOutcome> {
        async { UseOutcome::rejected() }
    }

    /// A live map handle can reach a specific world owner without being treated as carried.
    /// Unknown map uses retain the ordinary fail-closed container/item path.
    fn use_multi_training_statue(
        &self,
        _admitted: AdmittedSession,
        _target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = Option<UseOutcome>> + Send {
        async { None }
    }

    fn use_cult_quest_corpse(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _item: ItemKey,
        _intent: &[u8],
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> + Send {
        async { Ok(None) }
    }

    fn use_map_item(
        &self,
        _actor: ExactActorRef,
        _admitted: AdmittedSession,
        _command: UseCommand,
        _item: ItemKey,
        _intent: oteryn_protocol_oteryn::world_object::UseIntent,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// ITEM-USE-1c: one `USE` of the main backpack direct entry `item` (food or a potion) under
    /// capability 15. `command` is as for [`Self::use_object`].
    fn use_item(
        &self,
        _actor: ExactActorRef,
        _use: UseCommand,
        _item: ItemKey,
    ) -> impl Future<Output = UseOutcome> {
        async { UseOutcome::rejected() }
    }

    /// A timed USE keeps an ambiguous commit open for receipt reconciliation.
    fn use_item_completion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async move { Some(self.use_item(actor, command, item).await) }
    }

    /// A USE of a plain map object (door, ladder, hole, rope spot) answered from the memory of
    /// the Channel. `None`: nothing has happened, and the other owners decide.
    fn use_object_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: &UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    /// A USE of a carried item answered from the memory of the Channel, before every owner that
    /// asks the database. `None`: nothing has happened, and the other owners decide.
    fn use_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _source: CarriedUse,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    /// A rune out of a carried bag answered from the memory of the Channel. As
    /// [`Self::use_from_memory`].
    fn use_rune_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: &UseIntent,
        _source: CarriedRuneSource,
        _visible: bool,
        _field_runes: bool,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    /// A move inside the carried tree answered from the memory of the Channel, before every owner
    /// that asks the database. `None`: nothing has happened, and the owners decide.
    fn move_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _request: LoopMove,
    ) -> impl Future<Output = Option<LoopMoveResult>> {
        async { None }
    }

    /// A main backpack entry into an equipment slot or back, answered from the memory of the
    /// Channel. As [`Self::move_from_memory`].
    fn equip_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _request: EquipmentMove,
    ) -> impl Future<Output = Option<LoopMoveResult>> {
        async { None }
    }

    /// `entry` of the open `corpse` into the main backpack, answered from the memory of the
    /// Channel. As [`Self::move_from_memory`].
    fn loot_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _corpse: ItemKey,
        _entry: ItemKey,
    ) -> impl Future<Output = Option<LoopMoveResult>> {
        async { None }
    }

    /// Whether memory answered this move already. Its receipt may not be stored yet.
    fn moved_from_memory(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// Before a command that reads or writes stored items: save what the player was shown.
    fn before_stored_items(&self, _admitted: AdmittedSession) -> impl Future<Output = StoredItems> {
        async { StoredItems::NothingRemembered }
    }

    /// Domain 9 from the memory of the Channel, for the equipment slots that `view` shows.
    fn remembered_inventory(
        &self,
        _game_session_id: GameSessionId,
        _view: &SessionItemView,
    ) -> impl Future<Output = Remembered<InventoryItems>> {
        async { Remembered::Stored }
    }

    /// A carried handle USE can retain its original wire identity after the view refreshes.
    /// A plain food or potion directly in the main backpack, before any unrelated
    /// receipt owner. `None` leaves the USE to the remaining owners.
    fn use_backpack_consumable(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _item: ItemKey,
        _definition: std::num::NonZeroU32,
        _handle: std::num::NonZeroU64,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    fn use_item_handle_completion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        _handle: std::num::NonZeroU64,
    ) -> impl Future<Output = Option<UseOutcome>> {
        self.use_item_completion(actor, command, item)
    }

    fn replay_stamina_extension_handle(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _handle: std::num::NonZeroU64,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// I10a: a carried fluid container used on a map source or ground tile.
    fn use_fluid_on_map(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _source: ItemKey,
        _target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    /// A parked native item-use successor must reconcile before ingress can
    /// terminalize USE. `true` closes the connection without acknowledging it.
    fn item_use_pending(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// Plain USE on a server-resolved spatial or map Item.
    fn use_quest_corpse(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _target: ItemKey,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// Explicit quest owner for a carried tool and a resolved map-item handle.
    fn use_quest_tool(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
        _views: Option<&SessionItemView>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    fn use_event_item(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _visible_target: bool,
    ) -> impl Future<Output = Result<Option<UseOutcome>, crate::gameplay_transport::ReceiptOutcome>>
    {
        async { Ok(None) }
    }

    fn use_event_item_with_binding(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        _legacy_binding: Option<[u8; 16]>,
        visible_target: bool,
    ) -> impl Future<Output = Result<Option<UseOutcome>, crate::gameplay_transport::ReceiptOutcome>>
    {
        self.use_event_item(actor, command, intent, source, visible_target)
    }

    fn use_consume_transform(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    fn use_coin_converter(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _converter: ItemKey,
        _coin: ItemKey,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// I10a: a carried fluid container used on another carried one; `None` when either is not.
    fn use_fluid_container(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _source: ItemKey,
        _target: ItemKey,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    /// BAGS-USE-1: field 5, resolved by the owner against the complete carried tree.
    fn use_item_by_definition(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _definition: std::num::NonZeroU32,
    ) -> impl Future<Output = UseOutcome> {
        async {
            UseOutcome {
                disposition: UseDisposition::NothingToUse,
                ..UseOutcome::rejected()
            }
        }
    }

    /// Machine USE reaches its receipt before the other carried-item owners.
    fn is_mount_taming_machine(&self, _intent: &UseIntent) -> bool {
        false
    }

    /// MOUNTTAME: replay is resolved before current item and creature visibility.
    fn tame_mount(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _item_target: Option<ItemKey>,
        _visible: bool,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    fn destroy_map_bars(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _source: super::super::house_destroy::wooden_bars::Source,
        _target: super::super::house_destroy::wooden_bars::Target,
    ) -> std::pin::Pin<Box<dyn Future<Output = Option<UseOutcome>> + Send + '_>> {
        Box::pin(async { None })
    }

    fn observe_house_destroy(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _source: [u8; 16],
        _target: [u8; 16],
    ) -> impl Future<Output = Option<super::super::house_destroy::Candidate>> {
        async { None }
    }
    fn destroy_house_furniture(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _input: crate::durability::house_furniture_destroy::HouseDestroyCommand,
    ) -> impl Future<Output = Option<Result<UseOutcome, crate::durability::DurabilityError>>> {
        async { None }
    }

    /// MINING-1: original USE is retained for replay before either handle is resolved.
    fn use_pick(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { Some(UseOutcome::rejected()) }
    }

    /// IMBUEITEMS-1: filled scroll or etcher USE-with an inventory item.
    /// `None` leaves the intent to the existing map-use handlers.
    fn use_imbuement_item(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { None }
    }

    fn choose_offline_training(
        &self,
        _admitted: AdmittedSession,
        _family: usize,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::loop_training::TrainingResult>> {
        async { Some(oteryn_protocol_oteryn::loop_training::TrainingResult::REFUSED) }
    }
    fn offline_training_skills(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::loop_training::OfflineTrainingSkills>>
    {
        async { None }
    }
    fn offline_training(
        &self,
        _admitted: AdmittedSession,
        _command: UseCommand,
        _target: ItemKey,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::loop_training::TrainingResult>> {
        async { Some(oteryn_protocol_oteryn::loop_training::TrainingResult::REFUSED) }
    }
    fn exercise_training(
        &self,
        _admitted: AdmittedSession,
        _command: UseCommand,
        _intent: oteryn_protocol_oteryn::loop_training::ExerciseIntent,
        _weapon: Option<ItemKey>,
        _dummy: Option<ItemKey>,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::loop_training::TrainingResult>> {
        async { Some(oteryn_protocol_oteryn::loop_training::TrainingResult::REFUSED) }
    }
    /// `None` ends control when the exercise state is unproven. A deferred
    /// exercise stop returns `Some(false)` and refuses only this command.
    fn training_activity(
        &self,
        _admitted: AdmittedSession,
        _kind: u32,
    ) -> impl Future<Output = Option<bool>> {
        async { Some(true) }
    }
    /// BED0 §9: choice from a live map-item handle. An authority without the
    /// house reservation/logout owner refuses; decoding never grants bed access.
    fn sleep_in_bed(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: BedSleepIntent,
        target: ItemKey,
    ) -> impl Future<Output = Result<UseOutcome, crate::durability::DurabilityError>> {
        crate::gameplay_transport::bed_sleep::sleep_with_owner(self, actor, command, intent, target)
    }

    /// The owning House runtime resolves the reciprocal bed, reservation,
    /// Premium/reach/block checks and native sex before supplying this context.
    /// Channel authorities have no House owner and retain the closed default.
    fn prepare_bed_sleep(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: BedSleepIntent,
        _target: ItemKey,
    ) -> impl Future<Output = Option<crate::durability::bed_sleep::BedSleepOwner<'_, '_, '_>>> {
        async { None }
    }

    fn use_soul_war_source_items(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// W07 reuses USE for carried Soul Core targets and the fixed obelisk. An unknown
    /// item returns None so existing tool owners can handle it; uncertain writes close
    /// the command through Err instead of falling through to a second mutation owner.
    fn use_soulpit_items(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// I14: probe flask/dispenser actions before Channel-only fluid handlers in a named House.
    fn use_dispenser_action(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        async { Ok(None) }
    }

    /// Recognize removed gem uses from the current backpack and map observations.
    fn legacy_gem_use_is_unusable(
        &self,
        _actor: ExactActorRef,
        _source_definition: std::num::NonZeroU32,
        _intent: &UseIntent,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// Recognize retired melee weapon enchanting from two pinned backpack definitions.
    fn legacy_weapon_enchanting(
        &self,
        _source_definition: std::num::NonZeroU32,
        _target_definition: std::num::NonZeroU32,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// CRAFT-1: use-with a map cooking station. Replay resolves before current handles.
    fn use_craft(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _target: Option<ItemKey>,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { Some(UseOutcome::rejected()) }
    }

    fn is_rune_use_source(&self, _definition: std::num::NonZeroU32) -> impl Future<Output = bool> {
        async { false }
    }

    /// Capability 22's exact direct-entry Rune adapter. Unknown commits keep the command open.
    fn use_rune(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _key: Option<ItemKey>,
        _visible: bool,
        _field_runes: bool,
    ) -> impl Future<Output = Option<UseOutcome>> {
        async { Some(UseOutcome::rejected()) }
    }

    /// Whether this projected source can terminalize when the initial USE receipt is unreadable.
    /// An unknown definition leaves the ordinal retryable.
    fn use_receipt_read_failure_is_terminal(
        &self,
        _definition: std::num::NonZeroU32,
    ) -> impl Future<Output = bool> {
        async { false }
    }

    /// ITEM-VIEW-1b: the admitted Character's main backpack and its direct entries
    /// (`read_character_backpack`) for domain 9, read for the snapshot and after each committed
    /// `USE`. `None` when it cannot be read: a session that selected capability 4 then fails
    /// closed.
    fn observe_character_inventory(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<InventoryItems>> {
        async { None }
    }

    /// Complete admitted inventory snapshot for domain 9.
    fn observe_join_inventory(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        view: &SessionItemView,
    ) -> impl Future<Output = Option<InventoryItems>>
    where
        Self: Sized,
    {
        async move { item_move::observe_inventory(self, actor, admitted.game_session_id, view).await }
    }

    /// EQUIP-WIRE-1: the admitted Character's occupied equipment slots for domain 9 under
    /// capability 12, in ascending slot order, read for the snapshot and after each commit that
    /// may change domain 9. `None` when they cannot be read: the session then fails closed.
    fn observe_character_equipment(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<Vec<(EquipmentSlot, ViewItem)>>> {
        async { None }
    }

    /// EQUIP-WIRE-1 replay first: the equipment receipt of this command 9's CommandRef, read
    /// after the TRANSFER replay and before its handle is resolved.
    fn committed_equipment_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> impl Future<
        Output = crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
    > {
        async { crate::gameplay_transport::ReceiptOutcome::not_issued() }
    }

    fn probe_equipment_move_receipt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<
        Output = Result<
            crate::gameplay_transport::ReceiptOutcome<
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
            >,
            crate::gameplay_transport::HolderBusy,
        >,
    > {
        async move { Ok(self.committed_equipment_move(actor, command).await) }
    }

    /// EQUIP-WIRE-1 (ITEM-MOVE-WIRE-1 §4): one equip or unequip through the equipment owner,
    /// keyed by this command 9's CommandRef. The connection has checked that the source is shown
    /// where the move needs it and that the destination slot is shown free; the owner decides the
    /// rest in one transaction.
    fn move_equipment(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _request: EquipmentMove,
    ) -> impl Future<Output = EquipmentMoveResult> {
        async { EquipmentMoveResult::Refused(EquipmentMoveRefusal::Rejected) }
    }

    /// Native stash conversion; test doubles fail closed unless they expose this owner.
    fn stash(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: oteryn_protocol_oteryn::stash::StashIntent,
        _item: Option<ItemKey>,
        _row_open: bool,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::stash::StashReply>> {
        async { None }
    }

    fn stash_filtered(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::stash::StashIntent,
        filter: Option<oteryn_protocol_oteryn::stash::StashFilter>,
        item: Option<ItemKey>,
        row_open: bool,
    ) -> impl Future<
        Output = Result<
            oteryn_protocol_oteryn::stash::StashReply,
            crate::durability::DurabilityError,
        >,
    > {
        async move {
            if filter.is_some() {
                return Err(crate::durability::DurabilityError::Unavailable);
            }
            self.stash(actor, command, intent, item, row_open)
                .await
                .ok_or(crate::durability::DurabilityError::Unavailable)
        }
    }

    fn stash_row_action(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: oteryn_protocol_oteryn::stash::StashRowIntent,
        _row_open: bool,
    ) -> impl Future<Output = Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError>>
    {
        async { Ok(None) }
    }

    /// Depot requests are resolved by the live Channel and fenced native item owner.
    fn depot(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: oteryn_protocol_oteryn::depot::DepotIntent,
        _item: Option<ItemKey>,
    ) -> impl Future<Output = Option<DepotObservation>> {
        async { None }
    }

    /// Capability 510: a deposit naming its box slot. An owner without slot placement answers
    /// only an unslotted request.
    fn depot_at(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::depot::DepotIntent,
        slot: Option<u32>,
        item: Option<ItemKey>,
    ) -> impl Future<Output = Option<DepotObservation>> {
        async move {
            if slot.is_some() {
                return None;
            }
            self.depot(actor, command, intent, item).await
        }
    }

    /// Selects the regular depot address or a capability-627 town compartment.
    fn depot_request(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: oteryn_protocol_oteryn::depot::DepotRequest,
        item: Option<ItemKey>,
    ) -> impl Future<Output = Option<DepotObservation>> {
        async move {
            if request.cross_town {
                return None;
            }
            self.depot_at(actor, command, request.intent, request.slot, item)
                .await
        }
    }

    /// ITEM-LOOP-1 replay: the item loop receipt of this command 9's CommandRef, read after the
    /// equipment replay and before its handle is resolved.
    fn committed_loop_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> impl Future<
        Output = crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
    > {
        async { crate::gameplay_transport::ReceiptOutcome::not_issued() }
    }

    fn probe_loop_move_receipt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<
        Output = Result<
            crate::gameplay_transport::ReceiptOutcome<
                oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
            >,
            crate::gameplay_transport::HolderBusy,
        >,
    > {
        async move { Ok(self.committed_loop_move(actor, command).await) }
    }

    /// The exact receipt probe for a named-House command. An authority outside
    /// a named House has no House receipt to qualify.
    fn committed_house_loop_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _wire: &[u8],
    ) -> impl Future<
        Output = Result<
            Option<crate::gameplay_transport::item_move::LoopMoveReplay>,
            crate::durability::DurabilityError,
        >,
    > {
        async { Ok(None) }
    }

    /// ITEM-LOOP-1 (CP D1438): one move, merge, drop or pickup of the carried tree through the
    /// item loop owner, keyed by this command 9's CommandRef. The connection has resolved the
    /// handles; the owner checks reach and decides the rest in one transaction.
    fn move_loop_item(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _request: LoopMove,
    ) -> impl Future<Output = LoopMoveResult> {
        async { LoopMoveResult::Refused(LoopMoveRefusal::Rejected) }
    }

    /// Authenticated446 extends only actual named-House container capacity.
    fn move_loop_item_with_house_capacity(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        _house_capacity_v2: bool,
    ) -> impl Future<Output = LoopMoveResult> {
        self.move_loop_item(actor, command, request)
    }

    fn move_loop_item_from_wire(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        house_capacity_v2: bool,
        _binding: crate::durability::item_loop_move::HouseMoveBinding<'_>,
    ) -> impl Future<Output = LoopMoveResult> {
        self.move_loop_item_with_house_capacity(actor, command, request, house_capacity_v2)
    }

    /// The wire observation binds an equipped source to the exact durable slot.
    fn move_loop_item_with_source_from_wire(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        house_capacity_v2: bool,
        binding: crate::durability::item_loop_move::HouseMoveBinding<'_>,
        equipped_slot: Option<u8>,
    ) -> impl Future<Output = LoopMoveResult> {
        async move {
            if equipped_slot.is_some() {
                return LoopMoveResult::Refused(LoopMoveRefusal::NotSupported);
            }
            self.move_loop_item_from_wire(actor, command, request, house_capacity_v2, binding)
                .await
        }
    }

    /// ITEM-VIEW-1b: the Channel owner's view of the item a `USE` handle resolved to, with the
    /// actor's position, read together. `None` when it cannot be observed (`STALE_STATE`).
    fn observe_item_target(
        &self,
        _actor: ExactActorRef,
        _target: ItemKey,
    ) -> impl Future<Output = Option<ItemTargetObservation>> {
        async { None }
    }

    fn look_item(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _fence: Option<CurrentCharacterItemFence>,
        _views: &SessionItemView,
        _target: oteryn_protocol_oteryn::item_view::ItemHandle,
    ) -> impl Future<Output = LookReply> {
        async { LookReply::plain(ItemLookResult::Refused(ItemLookRefusal::NotAvailable)) }
    }

    fn look_world_object(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = LookReply> {
        async { LookReply::plain(ItemLookResult::Refused(ItemLookRefusal::NotAvailable)) }
    }

    fn look_creature(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _target: WireEntityRef,
    ) -> impl Future<Output = ItemLookResult> {
        async { ItemLookResult::Refused(ItemLookRefusal::NotVisible) }
    }

    /// ITEM-MOVE-1 replay first (WIRE-0 §5): the committed TRANSFER of this command 9, looked
    /// up by its CommandRef alone before its handle is resolved, so a command that committed
    /// before a reconnect answers `MOVED` although its handle is now stale. `Ok(None)` proves
    /// that nothing committed for it.
    fn committed_item_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> impl Future<Output = Result<Option<CommittedItemTransfer>, ItemTransferError>> {
        async { Ok(None) }
    }

    /// ITEM-MOVE-1: the corpse-entry TRANSFER of `entry` out of the open `corpse` into the
    /// Character's inventory (D134), keyed by this command 9's CommandRef. The connection has
    /// checked reach and that the entry is shown in the corpse; the TRANSFER decides the rest.
    fn take_corpse_entry(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _corpse: ItemKey,
        _entry: ItemKey,
    ) -> impl Future<Output = Result<ItemTransferOutcome, CorpsePickupError>> {
        async {
            Err(CorpsePickupError::Transfer(
                ItemTransferError::AuthorityRejected,
            ))
        }
    }

    /// BAGS-WIRE-1: the Channel owner's view of the container a view command or `USE` names,
    /// with reach decided against the actor's position. `None` when it cannot be observed
    /// (`STALE`); a `USE` then takes the corpse path.
    fn observe_container(
        &self,
        _actor: ExactActorRef,
        _fence: Option<CurrentCharacterItemFence>,
        _target: ItemKey,
    ) -> impl Future<Output = Option<ContainerObservation>> {
        async { None }
    }

    /// Classify a server-projected Item definition using the active generation.
    /// False keeps container observation for containers and unknown definitions.
    fn is_projected_non_container(
        &self,
        _definition: std::num::NonZeroU32,
    ) -> impl Future<Output = bool> {
        std::future::ready(false)
    }

    /// Legacy authorities keep capability14's original20 bound.
    fn observe_container_with_house_capacity(
        &self,
        actor: ExactActorRef,
        fence: Option<CurrentCharacterItemFence>,
        target: ItemKey,
        _house_capacity_v2: bool,
    ) -> impl Future<Output = Option<ContainerObservation>> {
        self.observe_container(actor, fence, target)
    }

    /// Current observer-relative icons. Unavailable facts produce no update.
    fn observe_party_icons(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<
        Output = Result<
            Vec<oteryn_protocol_oteryn::party_skull::PartyIcon>,
            crate::durability::DurabilityError,
        >,
    > {
        std::future::ready(Err(crate::durability::DurabilityError::Unavailable))
    }

    /// Subscribe to committed changes that need an independent party icon refresh.
    fn party_icon_updates(
        &self,
        _admitted: AdmittedSession,
    ) -> Option<tokio::sync::watch::Receiver<()>> {
        None
    }

    fn observe_party_icons_for_push(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<
        Output = Result<
            Vec<oteryn_protocol_oteryn::party_skull::PartyIcon>,
            crate::durability::DurabilityError,
        >,
    > {
        self.observe_party_icons(admitted)
    }

    /// GUILD-EMBLEM-1: every positioned player's guild emblem relative to this session's
    /// character under capability 509. Unavailable reads produce no update.
    fn observe_guild_emblems(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<Vec<oteryn_protocol_oteryn::guild_emblem::GuildEmblem>>> {
        std::future::ready(None)
    }

    /// INVCAP-1: the own character's capacity under capability 508. Unavailable reads produce
    /// no update.
    fn observe_inventory_capacity(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>>
    {
        std::future::ready(None)
    }

    /// Own current-placement PvP observation; this never observes another character's totals.
    fn observe_pvp_status(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<
        Output = Result<
            oteryn_protocol_oteryn::party_skull::PvpStatus,
            crate::durability::DurabilityError,
        >,
    > {
        std::future::ready(Err(crate::durability::DurabilityError::Unavailable))
    }

    /// PARTY-1: basic session-fenced membership commands and own-state query.
    fn party_command(
        &self,
        _admitted: AdmittedSession,
        _command_id: u64,
        _command_type: u32,
        _payload: &[u8],
        _view: &mut crate::gameplay_transport::party_command::SessionPartyView,
    ) -> impl Future<Output = Option<Vec<u8>>> {
        std::future::ready(None)
    }

    fn staff_command(
        &self,
        _admitted: AdmittedSession,
        _receipt: bool,
        _payload: &[u8],
    ) -> impl Future<Output = crate::gameplay_transport::StaffReply> {
        async { crate::gameplay_transport::StaffReply::Rejected }
    }

    fn quest_tracker_is_premium(&self, _session: GameSessionId) -> impl Future<Output = bool> {
        async { false }
    }

    fn load_quest_tracker(
        &self,
        _admitted: AdmittedSession,
        _mission_tracking: bool,
    ) -> impl Future<Output = Option<Vec<crate::durability::quest_tracker::QuestTrackerEntry>>>
    {
        std::future::ready(None)
    }

    fn save_quest_tracker(
        &self,
        _admitted: AdmittedSession,
        _mission_tracking: bool,
        _selection: Vec<crate::durability::quest_tracker::QuestTrackerEntry>,
    ) -> impl Future<Output = bool> {
        std::future::ready(false)
    }

    /// QUEST-LOG-WIRE-1: the session's quest copy with the quest log content, unless the copy
    /// still has version `since` (`Unchanged`). `Unavailable` while the copy is not loaded: the
    /// domain then shows nothing new and every query is `REJECTED`.
    fn observe_quest_log(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _since: Option<u64>,
    ) -> impl Future<Output = QuestLogObservation> {
        async { QuestLogObservation::Unavailable }
    }

    /// Chat and NPC dialogue share a speaker entry required for the join.
    fn prepare_chat(
        &self,
        _session: GameSessionId,
    ) -> impl Future<Output = Result<(), AdmissionRefusal>> {
        async { Ok(()) }
    }

    /// CHAT-WIRE-1: a session with capability 7 starts chatting. Returns the rooms it has open
    /// (CHAT-2B); the authority loads the speaker name and drops undelivered lines.
    fn chat_admit(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = ChatRoomSet> {
        async { ChatRoomSet::default() }
    }

    /// A relay publication can wake its recipient before the next chat refresh.
    fn chat_relay_wake(
        &self,
        _session: GameSessionId,
    ) -> Option<std::sync::Arc<tokio::sync::Notify>> {
        None
    }

    /// Initializes the shared chat and NPC state for a snapshot's transport.
    fn prepare_snapshot_chat(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        chat: bool,
        npc: bool,
    ) -> impl Future<Output = Result<ChatRoomSet, AdmissionRefusal>> {
        async move {
            let session = admitted.game_session_id;
            self.prepare_chat(session).await?;
            let rooms = if chat {
                self.chat_admit(actor, session).await
            } else {
                ChatRoomSet::default()
            };
            if npc {
                self.npc_session_open(session).await;
            }
            Ok(rooms)
        }
    }

    fn snapshot_player_trade(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)>>
    {
        self.player_trade_observation(admitted.game_session_id)
    }

    fn snapshot_player_trade_delivered(
        &self,
        admitted: AdmittedSession,
        revision: u64,
    ) -> impl Future<Output = ()> {
        async move { self.player_trade_delivered(admitted.game_session_id, revision) }
    }

    /// CHAT-WIRE-1: one `CHAT_INTENT` (command 13) of the admitted actor.
    /// Older authority implementations may refuse the optional read-only console query.
    fn console_levels(
        &self,
        _admitted: AdmittedSession,
        _names: Vec<String>,
    ) -> impl Future<Output = Option<Vec<Option<u32>>>> {
        std::future::ready(None)
    }

    fn chat_intent(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _command_id: u64,
        _intent: ChatIntent,
    ) -> impl Future<Output = ChatIntentResult> {
        async {
            ChatIntentResult {
                disposition: oteryn_protocol_oteryn::chat::ChatDisposition::ChatUnavailable,
                wait_seconds: 0,
            }
        }
    }

    /// A spoken cast retains the command on an unknown COMMIT, just like command 3.
    /// Its vitals travel with the chat receipt; private feedback uses negotiated domain 12.
    fn chat_intent_completion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: ChatIntent,
    ) -> impl Future<Output = Option<(ChatIntentResult, Option<SpellCastOutcome>)>> {
        async move {
            Some((
                self.chat_intent(actor, session, command_id, intent).await,
                None,
            ))
        }
    }

    /// CHAT-2B: the open rooms of the session when an intent changed them since its client was
    /// last shown them (a domain 12 delta type 2); `None` when unchanged.
    fn chat_rooms_changed(
        &self,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<ChatRoomSet>> {
        async { None }
    }

    /// The original connection alone may acknowledge its room-set delta.
    fn chat_rooms_changed_bound(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<ChatRoomSet>> {
        self.chat_rooms_changed(admitted.game_session_id)
    }

    /// S04 public-room admission refreshes authoritative roles and preserves legacy wire bits.
    fn public_chat_admit(
        &self,
        _admitted: AdmittedSession,
        rooms: ChatRoomSet,
    ) -> impl Future<Output = ChatRoomSet> {
        std::future::ready(rooms)
    }

    fn public_chat_preflight(
        &self,
        _admitted: AdmittedSession,
        _command_id: u64,
        _intent: &ChatIntent,
    ) -> impl Future<Output = Option<Option<ChatIntentResult>>> {
        std::future::ready(None)
    }

    /// S04b passes the original admitted fence into the World membership owner.
    fn chat_private_admit_bound(
        &self,
        admitted: AdmittedSession,
        selected: bool,
    ) -> impl Future<Output = ()> {
        self.chat_private_channels(admitted.game_session_id, selected)
    }

    fn chat_channel_list_bound(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::chat::private_channel::ChatChannelList>>
    {
        self.chat_channel_list(admitted.game_session_id)
    }

    fn chat_private_intent(
        &self,
        _admitted: AdmittedSession,
        _command_id: u64,
        _intent: oteryn_protocol_oteryn::chat::private_channel::PrivateChannelIntent,
    ) -> impl Future<Output = Option<ChatIntentResult>> {
        std::future::ready(Some(ChatIntentResult {
            disposition: oteryn_protocol_oteryn::chat::ChatDisposition::ChatUnavailable,
            wait_seconds: 0,
        }))
    }

    /// CHAT-PM-CHANNELS-1: negotiation of `session`; `selected` is capability 80.
    fn chat_private_channels(
        &self,
        _session: GameSessionId,
        _selected: bool,
    ) -> impl Future<Output = ()> {
        std::future::ready(())
    }

    /// CHAT-PM-CHANNELS-1: the channel list when it changed since the client was last sent one
    /// (a domain 12 delta type 3); `None` when unchanged.
    fn chat_channel_list(
        &self,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::chat::private_channel::ChatChannelList>>
    {
        std::future::ready(None)
    }

    /// Capabilities 494 and 495 (WU26): the channel list with its extension when either changed
    /// since the client was last sent one, and the member notices (line kind 8) since the
    /// previous read. Only sessions with capability 80 and 494 or 495 ask.
    fn chat_channel_list_extended_bound(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<
        Output = (
            Option<(
                oteryn_protocol_oteryn::chat::private_channel::ChatChannelList,
                oteryn_protocol_oteryn::chat::private_channel_extended::ChannelListExtension,
            )>,
            Vec<oteryn_protocol_oteryn::chat::line_extended::ChannelNotice>,
        ),
    > {
        std::future::ready((None, Vec::new()))
    }

    /// Capability 493 (WU26): the relay accepted a private line of the session; queue its echo.
    fn chat_private_echo(
        &self,
        _admitted: AdmittedSession,
        _recipient_name: String,
        _text: String,
    ) -> impl Future<Output = ()> {
        std::future::ready(())
    }

    /// Capability 493 (WU26): the oldest undelivered echo of the session.
    fn chat_private_echo_next(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::chat::line_extended::PrivateEcho>>
    {
        std::future::ready(None)
    }

    fn chat_guild_admit(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = oteryn_protocol_oteryn::chat::guild_room::GuildRoomState> {
        std::future::ready(oteryn_protocol_oteryn::chat::guild_room::GuildRoomState::Unavailable)
    }

    fn chat_party_admit(&self, _admitted: AdmittedSession) -> impl Future<Output = ()> {
        std::future::ready(())
    }

    fn chat_party_intent(
        &self,
        _admitted: AdmittedSession,
        _text: String,
    ) -> impl Future<Output = ChatIntentResult> {
        std::future::ready(ChatIntentResult {
            disposition: oteryn_protocol_oteryn::chat::ChatDisposition::Rejected,
            wait_seconds: 0,
        })
    }

    fn chat_guild_guest_intent(
        &self,
        _admitted: AdmittedSession,
        _intent: oteryn_protocol_oteryn::chat::guild_guest::GuildGuestIntent,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::chat::ChatIntentResult>> {
        std::future::ready(None)
    }

    fn chat_guild_intent(
        &self,
        _admitted: AdmittedSession,
        _text: String,
    ) -> impl Future<Output = ChatIntentResult> {
        std::future::ready(ChatIntentResult {
            disposition: oteryn_protocol_oteryn::chat::ChatDisposition::Rejected,
            wait_seconds: 0,
        })
    }

    fn chat_next_bound(
        &self,
        admitted: AdmittedSession,
        _remaining: &mut usize,
    ) -> impl Future<Output = Option<ChatLine>> {
        self.chat_next(admitted.game_session_id)
    }

    /// Retain the durable notice identifier alongside its line until the frame is written.
    fn chat_next_delivery(
        &self,
        admitted: AdmittedSession,
        remaining: &mut usize,
    ) -> impl Future<Output = Option<(ChatLine, Option<i64>)>> {
        async move {
            self.chat_next_bound(admitted, remaining)
                .await
                .map(|line| (line, None))
        }
    }

    fn guild_war_notice_written(
        &self,
        _admitted: AdmittedSession,
        _notice: i64,
    ) -> impl Future<Output = ()> {
        async {}
    }

    /// CHAT-WIRE-1: the oldest line queued for the session, if any.
    fn chat_next(&self, _session: GameSessionId) -> impl Future<Output = Option<ChatLine>> {
        async { None }
    }

    /// CHAT-WIRE-1: the real line last returned by `chat_next` was written to the client; it
    /// stops counting against `CHAT0-RL-11`.
    fn chat_delivered(&self, _session: GameSessionId) -> impl Future<Output = ()> {
        async {}
    }

    /// NPC-CMD-1a: a session with capability 3 starts (or restarts) without a conversation.
    fn npc_session_open(&self, _session: GameSessionId) -> impl Future<Output = ()> {
        async {}
    }

    fn recovered_npc_reply(&self, _session: GameSessionId) -> Option<(u64, NpcConversation)> {
        None
    }

    fn npc_reply_sent(&self, _session: GameSessionId, _command: u64, _sequence: u64) {}

    fn npc_replies_acknowledged(&self, _session: GameSessionId, _applied: u64) {}

    #[cfg(test)]
    fn recovered_npc_reply_delivered(&self, _session: GameSessionId, _command: u64) {}

    /// NPC-CMD-1a: the domain 7 payload when the conversation differs from the NPC `shown` to
    /// the client: one opened from chat, or ended by walking out of range.
    fn npc_follow(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _shown: Option<WireEntityRef>,
    ) -> impl Future<Output = Option<NpcUpdate>> {
        async { None }
    }

    /// NPC-TRADE-2: one `NPC_TRADE_INTENT` (command 8) of the admitted actor, keyed by its
    /// CommandRef: replay first, then one durable NPC trade.
    fn npc_trade(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
    ) -> impl Future<Output = NpcTradeStep> {
        self.npc_trade_with_delivery(actor, command, intent, false)
    }

    fn npc_trade_with_delivery(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        _packed: bool,
    ) -> impl Future<Output = NpcTradeStep> {
        async {
            NpcTradeStep::Refused(
                crate::gameplay_transport::npc_command::NpcTradeRefusal::only(
                    NpcIntentDisposition::Rejected,
                ),
            )
        }
    }

    /// Reconcile an explicitly identified NPC command. Connection admission uses
    /// the original pending receipt and wire from the inactive command stream.
    fn resume_npc_bank(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> impl Future<Output = Option<NpcTalkOutcome>> {
        async { None }
    }

    /// NPC-CMD-1a: one `NPC_TALK_INTENT` (command 7) of the admitted actor.
    fn npc_talk(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: NpcTalkIntent,
    ) -> impl Future<Output = NpcTalkOutcome> {
        async {
            NpcTalkOutcome {
                unknown: false,
                inventory_changed: false,
                disposition: NpcIntentDisposition::Rejected,
                conversation: None,
                window: None,
            }
        }
    }

    fn observe_spell_catalog(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<Vec<oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry>>>
    {
        async { None }
    }

    /// The admitted actor's current `ACTOR_VITALS` revision and value for the initial snapshot,
    /// or `None` while it has no Character cast facts (spell cast §4).
    fn observe_vitals(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<(u64, ActorVitals)>> {
        async { None }
    }

    /// Read committed movement effects from the current Channel transport.
    fn observe_movement_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<(u64, ActorVitals)>> {
        self.observe_vitals(actor, admitted.game_session_id)
    }

    /// Validates the actor and transport after the refresh has collected its vitals.
    fn vitals_publication_current(
        &self,
        _actor: ExactActorRef,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = bool> {
        async { true }
    }

    fn observe_join_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        house: bool,
    ) -> impl Future<Output = super::super::spell_cooldowns::JoinVitals> {
        async move {
            let vitals = if house {
                self.observe_house_vitals(actor, admitted).await
            } else {
                self.observe_vitals(actor, admitted.game_session_id).await
            };
            (vitals, None)
        }
    }

    /// Wait for any recovery decision and confirm the snapshot still belongs
    /// to this transport. Hold the resulting fence throughout publication.
    fn join_snapshot_fence(
        &self,
        _actor: ExactActorRef,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = Option<super::super::spell_cooldowns::JoinSnapshotFence>> {
        async { Some(Default::default()) }
    }

    fn cooldown_clock_us(&self) -> u64 {
        0
    }

    fn observe_house_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<(u64, ActorVitals)>> {
        self.observe_vitals(actor, admitted.game_session_id)
    }

    fn retry_house_login_awards(&self, _admitted: AdmittedSession) -> impl Future<Output = ()> {
        async {}
    }

    fn tick_house_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<(u64, ActorVitals)>> {
        async move {
            let changed = self
                .tick_vitals(actor, admitted.game_session_id, &admitted.continuity)
                .await;
            self.observe_house_vitals(actor, admitted).await.or(changed)
        }
    }

    /// Coordinate DATA only: the current room may use a different wire floor
    /// convention. Existing authorities preserve their original coordinates.
    fn physical_native_cast_position(
        &self,
        position: oteryn_protocol_oteryn::actor_spell::SpellTargetPosition,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::actor_spell::SpellTargetPosition>>
    {
        async move { Some(position) }
    }

    /// One `WORLD_ACTOR_SPELL_CAST_INTENT` of the admitted actor, applied by the Channel owner
    /// (spell cast §9 step 2). `command_id` is the FND-02 CommandId the cast is bound to.
    fn cast_spell(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _command_id: u64,
        _intent: SpellCastIntent,
    ) -> impl Future<Output = SpellCastOutcome> {
        async { SpellCastOutcome::rejected() }
    }

    fn cast_core_spell_completion(
        &self,
        actor: ExactActorRef,
        admitted: &AdmittedSession,
        command_id: u64,
        intent: SpellCastIntent,
    ) -> impl Future<Output = Option<SpellCastOutcome>> {
        self.cast_spell_completion(actor, admitted.game_session_id, command_id, intent)
    }

    /// None keeps an ambiguously committed original spell outstanding. It is
    /// never encoded as a terminal rejection or advanced to the next CommandId.
    fn cast_spell_completion(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: SpellCastIntent,
    ) -> impl Future<Output = Option<SpellCastOutcome>> {
        async move { Some(self.cast_spell(actor, session, command_id, intent).await) }
    }

    fn cast_parameter_spell_completion(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        _command_id: u64,
        _intent: oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
    ) -> impl Future<
        Output = Option<(
            SpellCastOutcome,
            Option<oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastResult>,
        )>,
    > {
        async { Some((SpellCastOutcome::rejected(), None)) }
    }

    /// One `ACCOUNT_ACHIEVEMENTS_QUERY` page of the request's account's earned facts (display
    /// contract §4). The transport passes the account of the admitted controller, never one from
    /// the payload, with the session and CommandId of the request.
    fn account_achievements(
        &self,
        _request: AccountAchievementsRequest,
    ) -> impl Future<Output = AccountAchievementsReply> {
        async { AccountAchievementsReply::Rejected }
    }

    /// Persist a fenced observation of the reset-selected World announcement.
    /// None leaves a possibly committed result outstanding for reconciliation.
    fn world_event(
        &self,
        _command: UseCommand,
    ) -> impl Future<Output = crate::gameplay_transport::world_event::Reply> {
        async { Some(Err(())) }
    }

    fn raid_schedule(
        &self,
        _command: UseCommand,
    ) -> impl Future<Output = crate::gameplay_transport::raid_schedule::Reply> {
        async { Some(Err(())) }
    }

    /// RANK-1 (HS-WIRE-1): one `HIGHSCORES_QUERY_V1` page of `world`'s persisted snapshot for
    /// the Character the admitted `session` controls. The transport passes the session's World
    /// and GameSession, never values from the payload.
    fn highscores(
        &self,
        _world: WorldId,
        _session: GameSessionId,
        _query: HighscoresQuery,
    ) -> impl Future<Output = HighscoresReply> {
        async { HighscoresReply::Rejected }
    }

    fn loyalty_highscores_v2(
        &self,
        _world: WorldId,
        _session: GameSessionId,
        _query: HighscoresQuery,
        _kind: Option<oteryn_protocol_oteryn::highscores_catalogue::WorldType>,
    ) -> impl Future<Output = HighscoresReply> {
        async { HighscoresReply::Rejected }
    }

    fn highscores_catalogue(
        &self,
        _world: WorldId,
        _session: GameSessionId,
        _query: Option<(
            HighscoresQuery,
            Option<oteryn_protocol_oteryn::highscores_catalogue::WorldType>,
        )>,
        _include_battleye: bool,
    ) -> impl Future<Output = HighscoresReply> {
        async { HighscoresReply::Rejected }
    }

    /// The account's achievement watermark for the `ACCOUNT_ACHIEVEMENT_NOTICES` snapshot
    /// (ACHIEVEMENT-0 §5), read for the admitted controller's account; `None` when it cannot be
    /// read.
    fn observe_achievement_notices(
        &self,
        _account_id: [u8; 16],
    ) -> impl Future<Output = Option<AchievementWatermark>> {
        async { None }
    }

    /// The current controller's complete bounded key set. Join/resync seeds it silently;
    /// subsequent observations notify only keys absent from that connection's seed.
    /// A production authority refuses a stale account, connection, transport or actor lease.
    fn observe_achievement_notice_facts(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<AchievementNoticeObservation>> {
        async move {
            let controller = admitted.controller?;
            let watermark = self
                .observe_achievement_notices(controller.account_id)
                .await;
            let watermark = if admitted
                .continuity
                .selected_capabilities
                .domain_selected(STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES)
            {
                watermark?
            } else {
                // Status-only fixture authorities need no account display owner. Production
                // overrides this method and never substitutes an unreadable fact set.
                watermark.unwrap_or_default()
            };
            Some(AchievementNoticeObservation {
                watermark,
                facts: None,
            })
        }
    }

    /// The periodic Serene evaluation of the admitted actor (SPELL-D8 §8.2), run every
    /// [`SERENE_EVALUATION`] while it has `ACTOR_VITALS`: the new revision and value when Serene
    /// changed, which the loop publishes as a delta. Continuity records the vitals revision
    /// already sent to this transport. With death occurrence negotiation, a lethal value here
    /// has been qualified by the death owner. Its ID may be absent if settlement definitively
    /// found no durable death. An undecided death can appear only in the raw observation.
    fn tick_vitals(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _continuity: &SessionContinuity,
    ) -> impl Future<Output = Option<(u64, ActorVitals)>> {
        async { None }
    }

    /// Drive local regeneration when the periodic owner turn is waiting.
    fn tick_native_regeneration(
        &self,
        _actor: ExactActorRef,
        _admitted: AdmittedSession,
    ) -> Option<(u64, ActorVitals)> {
        None
    }

    /// ATTACK-1b: one `ATTACK_TARGET_INTENT` (command 11) of the admitted actor, applied by the
    /// Channel owner; `None` stops attacking. `command_id` is the CommandId of the command, whose
    /// `CommandRef` starts the new target's swing lineage.
    fn attack_target(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _command_id: u64,
        _target: Option<WireEntityRef>,
    ) -> impl Future<Output = AttackIntentDisposition> {
        async { AttackIntentDisposition::Rejected }
    }

    fn attack_target_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        target: Option<WireEntityRef>,
    ) -> impl Future<
        Output = Result<
            AttackIntentDisposition,
            oteryn_protocol_oteryn::refusal_detail::RefusalDetail,
        >,
    > {
        async move { Ok(self.attack_target(actor, session, command_id, target).await) }
    }

    /// ATTACK-1b: one `FIGHT_MODES_INTENT` (command 12) of the admitted actor.
    fn fight_modes(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _modes: FightModes,
    ) -> impl Future<Output = AttackIntentDisposition> {
        async { AttackIntentDisposition::Rejected }
    }

    fn expert_fight_modes(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
        _command_id: u64,
        _modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> impl Future<Output = Result<AttackIntentDisposition, crate::durability::DurabilityError>>
    {
        async { Ok(AttackIntentDisposition::Rejected) }
    }

    fn expert_fight_modes_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    ) -> impl Future<
        Output = Result<
            Result<AttackIntentDisposition, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
            crate::durability::DurabilityError,
        >,
    > {
        async move {
            self.expert_fight_modes(actor, session, command_id, modes)
                .await
                .map(Ok)
        }
    }

    /// The expert modes this process holds for the session, without a database read. An accepted
    /// expert command leaves them already checked; `None` where they are not kept.
    fn held_expert_modes(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes>> {
        async { None }
    }

    fn observe_expert_modes(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes>> {
        async { None }
    }

    /// ATTACK-1b: the admitted actor's `ACTOR_COMBAT_STATE` (domain 10) for the snapshot, or
    /// `None` while it has none, which ends a session that selected capability 17.
    fn observe_combat_state(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<ActorCombatState>> {
        async { None }
    }

    /// When to recheck an in-fight combat projection, including an already expired lock.
    fn combat_unlock_deadline(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
    ) -> impl Future<Output = Option<tokio::time::Instant>> {
        async { None }
    }

    /// MAP-WIRE-2: domain 17 for the admitted actor's current position, through `view` and the
    /// map handles of `items`: a snapshot when `view` has sent nothing, else a delta or nothing.
    /// `None` when this authority serves no world map: a session that selected capability 18
    /// then fails closed. MAP-CUTOVER-1 composes the bundle World's map facts here.
    fn observe_world_map(
        &self,
        _actor: ExactActorRef,
        _view: &mut SessionMapView,
        _items: &mut SessionItemView,
    ) -> impl Future<Output = Option<Result<Option<MapUpdate>, MapViewError>>> {
        async { None }
    }

    /// ATTACK-1b: run the Channel's due auto-attack swings, every [`COMBAT_REFRESH`] while the
    /// session has domain 10, and return the actor's current combat state.
    fn tick_combat(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<ActorCombatState>> {
        async { None }
    }

    /// True once when the session's last committed item use was a rune.
    fn take_rune_cast(&self, _game_session_id: GameSessionId) -> bool {
        false
    }

    /// Settle the kills of a committed cast after its result left the connection. Logout still
    /// waits for the same ordered queue.
    fn settle_cast_rewards(&self, _game_session_id: GameSessionId) -> impl Future<Output = ()> {
        std::future::ready(())
    }

    /// After `wait` without restored control, record authoritative unexpected control loss
    /// for the ended admitted connection (`DISCONNECT-PROTECTION-V1` §§1, 4).
    fn lose_control(
        &self,
        _admitted: AdmittedSession,
        _wait: std::time::Duration,
        _reset: Option<&crate::durability::world_reset::RetiringWorldReset>,
    ) -> impl Future<Output = ControlLossResult> {
        async { ControlLossResult::NotApplicable }
    }

    // Owners with scheduled Premium pulls settle them before live commands.
    fn await_admitted_premium(&self, _admitted: AdmittedSession) -> impl Future<Output = ()> {
        std::future::ready(())
    }

    /// Release the exact controller of a committed fresh join refused before acceptance.
    fn release_unaccepted_join(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = GraceExpiryResult> {
        async { GraceExpiryResult::NotApplicable }
    }

    /// Terminally release a resumed session whose recovered connection ended again, so it
    /// never stays ACTIVE on a dead transport, and remove its Channel actor.
    fn release_abandoned(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = GraceExpiryResult> {
        async { GraceExpiryResult::NotApplicable }
    }

    /// LOGOUT-WIRE-1 (§1.6): retire the Channel actor of a session whose current row is
    /// TERMINAL. `Unknown` when the row cannot be read; the lifecycle runs it again.
    fn reconcile_terminal(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = GraceExpiryResult> {
        async { GraceExpiryResult::NotApplicable }
    }

    /// LOGOUT-WIRE-1 (§1.6): one `LOGOUT_INTENT` of the admitted session. Authorities that end
    /// no session refuse it as `BUSY`, with no effect.
    fn logout(&self, _admitted: AdmittedSession) -> impl Future<Output = LogoutReply> {
        async { LogoutReply::Result(LogoutResult::Busy) }
    }

    /// The real admitted LOGOUT_INTENT identity, retained through a scope return.
    /// Existing non-activity authorities keep their original logout behavior.
    fn logout_command(
        &self,
        admitted: AdmittedSession,
        _command_id: u64,
    ) -> impl Future<Output = LogoutReply> {
        self.logout(admitted)
    }

    /// Called only by the existing elapsed idle timer under its input permit.
    fn logout_idle(&self, admitted: AdmittedSession) -> impl Future<Output = LogoutReply> {
        self.logout(admitted)
    }

    /// Once the original grace deadline of the recorded loss passes without resumed
    /// control, terminally release the session and remove its Channel actor (FND-04B §6).
    fn expire_control_loss(
        &self,
        _admitted: AdmittedSession,
    ) -> impl Future<Output = GraceExpiryResult> {
        async { GraceExpiryResult::NotApplicable }
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) use composed::{TRANSFER_GUARD_BARRIER, TransferGuard};
