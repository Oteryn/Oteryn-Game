//! Basic party commands on the existing physical owner, session fence and World writer.
use crate::durability::{DurabilityError, spell_item_transaction as item_tx, world_party};
use crate::foundation::{CommandId, CommandRef, PartyAction};
use crate::gameplay_transport::host::{AdmittedSession, SocialHost, SocialOwner};
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_protocol_oteryn::{COMMAND_BUSY_REFUSAL, party::*, refusal_detail::RefusalDetail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
mod list;

/// Bounded connection-local opaque handles. Never use a cached handle as membership authority.
#[derive(Default)]
pub struct SessionPartyView {
    handles: BTreeMap<u64, (u8, [u8; 16])>,
    pub hunt_request: Option<oteryn_protocol_oteryn::analyser_party::HuntRequest>,
    pub hunt_reply: Option<Result<Vec<u8>, RefusalDetail>>,
}
pub fn party_notice_fence(
    admitted: &AdmittedSession,
    runtime: &crate::foundation::ChannelRuntimeV1,
) -> Option<(
    crate::durability::item_transfer::CurrentCharacterItemFence,
    Option<crate::durability::house_scope_handoff::HouseId>,
)> {
    let fence = admitted.item_fence?;
    let actor = admitted.runtime_actor?;
    let binding = runtime.binding();
    if fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
        || admitted.world_id != binding.world_id()
        || runtime.owner_fence().is_err()
    {
        return None;
    }
    if let Ok(state) = runtime.house_actor_state(actor, admitted.game_session_id) {
        let house =
            crate::durability::house_scope_handoff::HouseId::new(admitted.world_id, &state.house)?;
        return (state.scope == fence.runtime_scope
            && house.runtime_scope().ok()? == fence.runtime_scope
            && state.generation == fence.scope_ownership_generation
            && state.lease.generation() == fence.character_lease_generation
            && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
            && runtime
                .house_player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none()))
        .then_some((fence, Some(house)));
    }
    // A transferred activity retains the origin Channel in the admission.
    // Match the item fence against the current tagged runtime scope.
    (fence.runtime_scope == binding.runtime_scope()
        && fence.scope_ownership_generation == binding.scope_generation()
        && runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none()))
    .then_some((fence, None))
}

#[cfg(any(test, feature = "test-support"))]
pub fn party_member_handle(admitted: AdmittedSession, id: [u8; 16]) -> Option<u64> {
    party_handle(admitted, 1, id)
}

/// The recipient-local handle of a membership notice, or `None` when this connection does not
/// receive it. Invitation and disband notices need capability 754, whose decoder knows them; an
/// invitation names the Party by the invitation handle that query 46 returns to the invitee.
pub fn party_notice_handle(
    admitted: AdmittedSession,
    notice: &crate::durability::world_party::MembershipNotice,
) -> Option<u64> {
    use oteryn_protocol_oteryn::party::{
        CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V2, PartyMembershipChange,
    };
    let v2 = admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V2);
    match notice.change {
        PartyMembershipChange::Joined | PartyMembershipChange::Left => {
            party_handle(admitted, 1, notice.character)
        }
        PartyMembershipChange::Invited if v2 => party_handle(admitted, 2, notice.character),
        PartyMembershipChange::Disbanded if v2 => party_handle(admitted, 1, notice.character),
        PartyMembershipChange::Invited | PartyMembershipChange::Disbanded => None,
    }
}

fn party_handle(admitted: AdmittedSession, kind: u8, id: [u8; 16]) -> Option<u64> {
    let mut hash = Sha256::new();
    hash.update(b"oteryn.party.handle.v1");
    hash.update(admitted.game_session_id.as_bytes());
    hash.update(admitted.continuity.connection_generation.to_be_bytes());
    hash.update([kind]);
    hash.update(id);
    let bytes: [u8; 32] = hash.finalize().into();
    let handle = u64::from_be_bytes(bytes[..8].try_into().ok()?);
    (handle != 0).then_some(handle)
}

#[cfg(any(test, feature = "test-support"))]
pub type HuntBusyBarrier = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FULL_PARTY_HUNT_HANDLES: ();
    pub static FAIL_PARTY_HUNT_INLINE_RECEIPT_READ: ();
    pub static LOSE_PARTY_HUNT_COMMIT_ACK: std::cell::Cell<bool>;
    pub static PARTY_HUNT_BUSY_RETRY: std::cell::RefCell<Option<HuntBusyBarrier>>;
}

const MAX_HANDLES: usize = 4096;
impl SessionPartyView {
    fn refuse_hunt(&mut self, reason: RefusalDetail) {
        if self.hunt_request.is_some() {
            self.hunt_reply = Some(Err(reason));
        }
    }

    fn handle(&mut self, admitted: AdmittedSession, kind: u8, id: [u8; 16]) -> Option<u64> {
        let handle = party_handle(admitted, kind, id)?;
        if self
            .handles
            .get(&handle)
            .is_some_and(|old| *old != (kind, id))
        {
            return None;
        }
        if !self.handles.contains_key(&handle) && self.handles.len() >= MAX_HANDLES {
            return None;
        }
        self.handles.insert(handle, (kind, id));
        Some(handle)
    }
    fn resolve(&self, kind: u8, handle: u64) -> Option<[u8; 16]> {
        self.handles
            .get(&handle)
            .filter(|(k, _)| *k == kind)
            .map(|(_, id)| *id)
    }
    fn project(
        &mut self,
        admitted: AdmittedSession,
        view: world_party::ingress::PartyIngressView,
        effects: &BTreeMap<[u8; 16], [u32; 5]>,
        lists: &mut BTreeMap<[u8; 16], Vec<PartyListEntity>>,
    ) -> Option<PartyResult> {
        let mut result = PartyResult::refused(PartyDisposition::Ok);
        result.shared_xp_enabled = view.source.shared_xp_enabled;
        // chsw: the member's Channel of the World is negotiated by capability 513; a hidden or
        // offline member has none.
        let social = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1);
        for (id, name) in view.members {
            let channel = view
                .source
                .members
                .iter()
                .find(|member| member.character == id)
                .and_then(|member| member.channel)
                .filter(|_| social);
            result.members.push(PartyEntry {
                channel,
                list: lists.remove(&id).unwrap_or_default(),
                handle: self.handle(admitted, 1, id)?,
                name,
                leader: view.source.leader == Some(id),
                expires_at: 0,
                party_spell_remaining_ms: effects.get(&id).copied(),
            });
        }
        for (id, name, expires_at) in view.invitations {
            result.invitations.push(PartyEntry {
                channel: None,
                list: Vec::new(),
                handle: self.handle(admitted, 2, id)?,
                name,
                leader: false,
                expires_at,
                party_spell_remaining_ms: None,
            });
        }
        Some(result)
    }
}
fn bytes(disposition: PartyDisposition) -> Option<Vec<u8>> {
    encode_party_result(&PartyResult::refused(disposition)).ok()
}
/// Whether an answer of the owner is its `Unavailable`, which a busy holder also gives.
pub fn is_unavailable(payload: &[u8]) -> bool {
    bytes(PartyDisposition::Unavailable).is_some_and(|refused| refused == payload)
}
fn unavailable(step: &'static str) -> Option<Vec<u8>> {
    crate::gameplay_transport::host::operator_event(&format!("event=party_refused step={step}"));
    bytes(PartyDisposition::Unavailable)
}

#[derive(Default)]
struct PartyAttempt {
    busy: bool,
    hunt_commit_attempted: bool,
    hunt_plan: Option<(super::analyser_party::shared::Plan, [u8; 16])>,
    hunt_fence_released: bool,
}

/// What a look at the own party ended with.
enum PartyLook {
    Answer(Option<Vec<u8>>),
    /// The sampled session is not the current one in memory or in the database. The fenced
    /// attempt names the refusal.
    NotCurrent,
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn party_wire_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
        view: &mut SessionPartyView,
    ) -> Option<Vec<u8>> {
        if command_type == COMMAND_TYPE_PARTY_QUERY
            && payload.is_empty()
            && view.hunt_request.is_none()
            && let PartyLook::Answer(reply) = Box::pin(self.party_look(admitted, view)).await
        {
            return reply;
        }
        let retry = crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root);
        let mut attempt = PartyAttempt::default();
        loop {
            attempt.busy = false;
            let reply = Box::pin(self.party_wire_attempt(
                admitted,
                command_id,
                command_type,
                payload,
                view,
                &mut attempt,
            ))
            .await;
            // The attempt releases runtime/spell guards before waiting. A prior
            // commit may still need its staged boundaries reconciled.
            if !attempt.busy {
                return reply;
            }
            attempt.hunt_fence_released |= attempt.hunt_commit_attempted;
            #[cfg(any(test, feature = "test-support"))]
            if attempt.hunt_commit_attempted
                && let Ok(Some((busy, resume))) =
                    PARTY_HUNT_BUSY_RETRY.try_with(|barrier| barrier.borrow_mut().take())
            {
                let _ = busy.send(());
                let _ = resume.await;
            }
            if !retry
                .retries_unavailable(crate::gameplay_transport::host::AdmissionRefusal::Unavailable)
                .await
            {
                view.refuse_hunt(RefusalDetail::Busy);
                return unavailable("holder_busy_deadline");
            }
        }
    }

    /// A member who only looks at the own party. It takes no spell lane, no spell reservation
    /// and no World lock, so the fights of the hunt never refuse it.
    async fn party_look(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionPartyView,
    ) -> PartyLook {
        let selected = &admitted.continuity.selected_capabilities;
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return PartyLook::NotCurrent;
        };
        if !selected.contains(CAPABILITY_PARTY_V1)
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return PartyLook::NotCurrent;
        }
        let presence = {
            let runtime = self.runtime.lock().await;
            world_party::CurrentPartyPresence::qualify(&runtime, actor, admitted.game_session_id)
                .filter(|_| {
                    // A write of this Character in flight does not stop the look.
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .ok()
                        .and_then(|character| {
                            crate::foundation::CharacterLease::new(
                                character,
                                fence.character_lease_generation,
                            )
                            .ok()
                        })
                        .is_some_and(|lease| {
                            runtime.player_slot_matches_lease(
                                actor,
                                admitted.game_session_id,
                                lease,
                            )
                        })
                })
        };
        let Some(presence) = presence else {
            return PartyLook::NotCurrent;
        };
        let retry = crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root);
        let source = loop {
            let error = match self
                .root
                .look_at_own_party(self.character, self.holder, &presence)
                .await
            {
                Ok(Some(source)) => break source,
                Ok(None) => return PartyLook::NotCurrent,
                Err(error) => error,
            };
            if !crate::gameplay_transport::host::database_unreadable(&error) {
                return PartyLook::Answer(unavailable("party_look"));
            }
            if retry
                .retries_unavailable(crate::gameplay_transport::host::AdmissionRefusal::Unavailable)
                .await
            {
                continue;
            }
            return PartyLook::Answer(
                // The route repeats a request that the holder refused.
                if crate::durability::checkout_refusal_ended_attempt(true).is_some() {
                    unavailable("holder_busy_deadline")
                } else {
                    crate::gameplay_transport::host::operator_event(
                        "event=party_refused step=party_look_busy",
                    );
                    Some(COMMAND_BUSY_REFUSAL.to_vec())
                },
            );
        };
        let list_selected = selected.contains(CAPABILITY_PARTY_LIST_V1);
        let projected = {
            let mut runtime = self.runtime.lock().await;
            if !presence.matches_current(&runtime)
                || source.source.character != *fence.character_id.as_bytes()
            {
                return PartyLook::NotCurrent;
            }
            let states = self.host.spell_states().lock().await;
            // A command may have installed a newer membership while the look was read.
            let newest = runtime
                .cached_world_party(actor, admitted.game_session_id)
                .is_ok_and(|cached| {
                    cached.is_none_or(|cached| {
                        cached.observed_database_micros <= source.source.observed_database_micros
                    })
                });
            if newest
                && runtime
                    .project_world_party(actor, admitted.game_session_id, source.source.clone())
                    .is_ok()
            {
                self.host.forget_kill_copies();
            }
            let Some(effects) = self.party_member_effects(admitted, &runtime, &states, &source)
            else {
                return PartyLook::Answer(unavailable("member_effects_census"));
            };
            let mut lists = if list_selected {
                list::project(&runtime, &states, actor, &source)
            } else {
                BTreeMap::new()
            };
            view.project(admitted, source, &effects, &mut lists)
        };
        let Some(mut projected) = projected else {
            return PartyLook::Answer(unavailable("session_view_projection"));
        };
        if list_selected
            && !self
                .enrich_party_list(admitted, actor, &fence, &mut projected)
                .await
        {
            return PartyLook::NotCurrent;
        }
        PartyLook::Answer(
            encode_party_result_for_peer(&projected, list_selected)
                .ok()
                .or_else(|| unavailable("result_encoding")),
        )
    }

    /// The party spell durations of the members present in this Channel, or `None` when the
    /// Channel cannot name its players.
    fn party_member_effects(
        &self,
        admitted: AdmittedSession,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &crate::gameplay_transport::host::ChannelSpellStates,
        source: &world_party::ingress::PartyIngressView,
    ) -> Option<BTreeMap<[u8; 16], [u32; 5]>> {
        let mut effects = BTreeMap::new();
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PARTY_MEMBER_EFFECTS_V1)
        {
            return Some(effects);
        }
        let now = self.host.owner_now().get();
        for (member_actor, _, member_session) in runtime.positioned_player_census().ok()? {
            let Ok(lease) = runtime.bound_attacker_lease(member_actor, member_session) else {
                continue;
            };
            let member_id = *lease.character_id().as_bytes();
            if !source.members.iter().any(|(id, _)| *id == member_id) {
                continue;
            }
            let Some(state) = states.get(runtime, member_actor, member_session) else {
                continue;
            };
            effects.insert(member_id, member_party_spell_durations(state, now));
        }
        Some(effects)
    }

    /// Adds skulls and portraits to the rows of a party list. `false`: the session lost its
    /// Character meanwhile and gets no answer from it.
    async fn enrich_party_list(
        &self,
        admitted: AdmittedSession,
        actor: crate::foundation::ExactActorRef,
        fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
        projected: &mut PartyResult,
    ) -> bool {
        let entities = projected
            .members
            .iter()
            .flat_map(|m| &m.list)
            .map(|row| row.entity)
            .collect();
        let appearance = self
            .host
            .observe_appearance(actor, admitted.game_session_id, true, entities)
            .await;
        let icons = self.observe_party_skull(admitted).await.ok();
        for row in projected.members.iter_mut().flat_map(|m| &mut m.list) {
            if row.distance <= 30 {
                row.skull = icons
                    .as_ref()
                    .and_then(|icons| icons.iter().find(|icon| icon.entity == row.entity))
                    .map(|icon| icon.skull);
            }
            if let Some(observation) = &appearance
                && let Some(binding) = observation
                    .bindings
                    .iter()
                    .find(|binding| binding.entity == row.entity)
            {
                if let oteryn_protocol_oteryn::appearance::Look::Outfit { colours, .. } =
                    binding.look
                {
                    let rgb = colours.map(|index| {
                        observation
                            .catalogue
                            .palette
                            .get(usize::from(index))
                            .copied()
                    });
                    if let [Some(head), Some(body), Some(legs), Some(feet)] = rgb {
                        row.portrait_colours = [head, body, legs, feet];
                        row.portrait = Some(binding.clone());
                    }
                } else {
                    row.portrait = Some(binding.clone());
                }
            }
        }
        let runtime = self.runtime.lock().await;
        runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
    }

    async fn party_wire_attempt(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
        view: &mut SessionPartyView,
        attempt: &mut PartyAttempt,
    ) -> Option<Vec<u8>> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PARTY_V1)
        {
            return None;
        }
        use super::analyser_party::shared;
        use oteryn_protocol_oteryn::analyser_party::HuntRequest;
        #[cfg(any(test, feature = "test-support"))]
        if FULL_PARTY_HUNT_HANDLES.try_with(|()| ()).is_ok() {
            view.handles
                .extend((1..=MAX_HANDLES as u64).map(|key| (key, (0, [0; 16]))));
        }
        let request = view.hunt_request.clone();
        let hunt_request = request.as_ref();
        let hunt = hunt_request.is_some();
        if hunt && !admitted.continuity.selected_capabilities.contains(10) {
            return None;
        }
        let intent = if command_type == COMMAND_TYPE_PARTY_QUERY || hunt {
            if !payload.is_empty() {
                return None;
            }
            None
        } else if command_type == COMMAND_TYPE_PARTY_INTENT {
            Some(decode_party_intent(payload).ok()?)
        } else {
            return None;
        };
        let revoke = matches!(intent, Some(PartyIntent::Revoke(_)));
        if revoke
            && !admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_PARTY_REVOKE_V1)
        {
            return None;
        }
        let Some(actor) = admitted.runtime_actor else {
            view.refuse_hunt(RefusalDetail::AuthorityChanged);
            return bytes(PartyDisposition::Rejected);
        };
        let Some(fence) = admitted.item_fence else {
            view.refuse_hunt(RefusalDetail::AuthorityChanged);
            return unavailable("item_fence");
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            view.refuse_hunt(RefusalDetail::AuthorityChanged);
            return bytes(PartyDisposition::Rejected);
        }
        let command = CommandId::new(command_id).ok()?;
        let permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => {
                if error.is_holder_unavailable() {
                    view.refuse_hunt(RefusalDetail::Busy);
                }
                return unavailable("spell_lane_permit");
            }
        };
        let mut runtime = self.runtime.lock().await;
        if let Err(error) = runtime.assert_actor_spell_unreserved(actor) {
            view.refuse_hunt(if matches!(error, CarrierError::PlanConflict) {
                RefusalDetail::Busy
            } else {
                RefusalDetail::AuthorityChanged
            });
            return bytes(PartyDisposition::Rejected);
        }
        if !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|p| p.control_loss.is_none())
            || !runtime
                .bound_attacker_lease(actor, admitted.game_session_id)
                .is_ok_and(|l| {
                    l.character_id().as_bytes() == fence.character_id.as_bytes()
                        && l.generation() == fence.character_lease_generation
                })
        {
            view.refuse_hunt(RefusalDetail::AuthorityChanged);
            return bytes(PartyDisposition::Rejected);
        }
        // Keep the same guard order as attacks/spells. A hit cannot race the leave proof.
        let states = self.host.spell_states().lock().await;
        let attack = self.host.attack().lock().await;
        let now = self.host.owner_now();
        let visible_target =
            if let Some(PartyIntent::Invite(target) | PartyIntent::Revoke(target)) = intent {
                let visible = runtime.visible_players_and_npcs();
                let Some(target_actor) = visible
                    .players
                    .iter()
                    .find(|p| {
                        p.actor.placement_identity() == target.identity
                            && p.generation == target.generation
                    })
                    .map(|p| p.actor)
                else {
                    return bytes(PartyDisposition::NotVisible);
                };
                let Ok(census) = runtime.positioned_player_census() else {
                    return unavailable("invite_census");
                };
                let Some(target_session) = census
                    .into_iter()
                    .find(|(a, _, _)| *a == target_actor)
                    .map(|(_, _, s)| s)
                else {
                    return bytes(PartyDisposition::NotVisible);
                };
                Some((target_actor, target_session))
            } else {
                None
            };
        let action = match intent {
            Some(PartyIntent::Accept(h)) => Some(PartyAction::Accept {
                party: match view.resolve(2, h) {
                    Some(id) => id,
                    None => return bytes(PartyDisposition::NotInvited),
                },
            }),
            Some(PartyIntent::Kick(h)) => Some(PartyAction::Kick {
                target: match view.resolve(1, h) {
                    Some(id) => id,
                    None => return bytes(PartyDisposition::NotMember),
                },
            }),
            Some(PartyIntent::PassLeadership(h)) => Some(PartyAction::TransferLeader {
                target: match view.resolve(1, h) {
                    Some(id) => id,
                    None => return bytes(PartyDisposition::NotMember),
                },
            }),
            Some(PartyIntent::Leave) => Some(PartyAction::Leave),
            Some(PartyIntent::Invite(_) | PartyIntent::Revoke(_)) | None => None,
        };
        let mut binding_bytes = b"oteryn.party.wire.v1".to_vec();
        binding_bytes.extend_from_slice(&command_type.to_be_bytes());
        if let Some(intent) = intent {
            binding_bytes.extend_from_slice(&encode_party_intent(intent).ok()?);
        }
        let hunt_mutation = matches!(
            hunt_request,
            Some(HuntRequest::Reset | HuntRequest::Valuation(..))
        );
        let hunt_payload = if hunt_mutation {
            Some(hunt_request?.encode().ok()?.1)
        } else {
            None
        };
        if let Some(payload) = &hunt_payload {
            binding_bytes.extend_from_slice(payload);
        }
        let binding: [u8; 32] = Sha256::digest(binding_bytes).into();
        let reference = CommandRef::new(admitted.game_session_id, command);
        if let Some(payload) = hunt_payload {
            self.host.bind_use_receipt(
                reference,
                &payload,
                crate::gameplay_transport::host::UseReceipt::PartyHunt { fence, binding },
            );
        }
        let hunt_index = if hunt {
            Some(crate::gameplay_transport::host::pinned_index(
                &runtime,
                self.active_generation,
            )?)
        } else {
            None
        };
        if let Some(HuntRequest::Legacy(prices)) = hunt_request
            && !prices
                .iter()
                .all(|p| hunt_index.is_some_and(|index| shared::identity(index, p.item).is_some()))
        {
            view.refuse_hunt(RefusalDetail::InvalidValuationItem);
            return None;
        }
        let mut failed_step = "transaction_begin";
        let mut hunt_reply = None;
        let mut retry_commit = hunt_mutation;
        let hunt_fence_released = attempt.hunt_fence_released;
        let outcome = loop {
            let checkout = || self.root.checkout_semantic_pass().checkout_outcome();
            #[cfg(any(test, feature = "test-support"))]
            let checkout = || {
                if attempt.hunt_commit_attempted
                    && PARTY_HUNT_BUSY_RETRY.try_with(|barrier| barrier.borrow().is_some())
                        == Ok(true)
                {
                    return crate::gameplay_transport::host::CheckoutOutcome::Busy(
                        crate::durability::HolderBusy::for_test(),
                    );
                }
                checkout()
            };
            let pass = match checkout() {
                crate::gameplay_transport::host::CheckoutOutcome::Acquired(pass) => pass,
                crate::gameplay_transport::host::CheckoutOutcome::Busy(_) => {
                    attempt.busy = true;
                    return bytes(PartyDisposition::Unavailable);
                }
                crate::gameplay_transport::host::CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::host::report_checkout_failure(&error);
                    return unavailable("holder_acquire");
                }
            };
            let mut ctx = (
                self,
                &permit,
                &runtime,
                &attack,
                &mut failed_step,
                &mut *view,
                &mut hunt_reply,
                &mut attempt.hunt_commit_attempted,
                &mut attempt.hunt_plan,
            );
            let outcome = pass.run_with_context(&mut ctx, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, permit, runtime, attack, step, session_view, hunt_reply, hunt_commit_attempted, hunt_plan) = ctx;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                **step = "item_authority";
                let authority = match item_tx::assert_spell_item_authority_in_transaction(&mut tx, permit, owner.root, owner.character, owner.holder, &fence, CommandRef::new(admitted.game_session_id, command), binding).await {
                    Ok(authority) => authority,
                    Err(item_tx::SpellItemError::Rejected(_)) if hunt => {
                        tx.rollback().await?;
                        return Ok(Err(RefusalDetail::AuthorityChanged));
                    }
                    Err(_) => return Err(DurabilityError::Unavailable),
                };
                **step = "invite_target_proof";
                let visible = if let Some((target, session)) = visible_target {
                    crate::durability::admission_journal::party_target_binding::prove_visible_party_target_in_transaction(&mut tx, owner.root, &authority, runtime, actor, target, session).await?
                } else { None };
                let action = visible.as_ref().map(|v| {
                    let target = v.character();
                    if revoke { PartyAction::Revoke { target } } else { PartyAction::Invite { target } }
                }).or(action);
                **step = "party_apply";
                let receipt = if let Some(action) = action {
                    let receipt = if matches!(action, PartyAction::Leave) {
                        world_party::ingress::leave_in_transaction(&mut tx, &authority, runtime, actor, attack.party_attack_state(actor, admitted.game_session_id), now).await
                    } else {
                        world_party::apply_world_party_command_in_transaction(&mut tx, &authority, action, visible.as_ref()).await
                    }.map_err(|_| DurabilityError::Unavailable)?;
                    Some(receipt)
                } else { None };
                // Never turn a failed visibility proof into a successful query result.
                let refused = visible_target.is_some() && visible.is_none();
                **step = "party_view_read";
                let view = world_party::ingress::read_in_transaction(&mut tx, &authority).await.map_err(|_| DurabilityError::Unavailable)?;
                if hunt_mutation {
                    #[cfg(any(test, feature = "test-support"))]
                    if **hunt_commit_attempted
                        && FAIL_PARTY_HUNT_INLINE_RECEIPT_READ.try_with(|()| ()).is_ok()
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    match world_party::ingress::read_hunt_receipt(&mut tx, &authority, binding).await {
                        Ok(Some(payload)) => {
                            crate::gameplay_transport::host::record_unresolved();
                            **step = "hunt_boundary_recovery";
                            let streams = owner.host.analyser();
                            let installed = if let Some((plan, receipt)) = hunt_plan.as_ref()
                                && !hunt_fence_released
                            {
                                plan.apply_committed(streams, *receipt).is_some()
                            } else {
                                // Re-prove current membership under the new fence. Preparing the
                                // interval promotes candidates by receipt and keeps gap loot.
                                let index = hunt_index.ok_or(DurabilityError::InvalidStoredState)?;
                                match shared::prepare(&mut tx, &authority, &view.source, shared::Context {
                                    runtime, streams, index, request: &HuntRequest::Interval,
                                }).await {
                                    Ok(plan) => plan.apply(streams).is_some(),
                                    Err(_) => false,
                                }
                            };
                            tx.rollback().await?;
                            if !installed || tokio::time::Instant::now() >= deadline {
                                return Ok(Err(RefusalDetail::Unavailable));
                            }
                            **hunt_plan = None;
                            **hunt_reply = Some((payload, view.source));
                            return Ok(Ok(None));
                        }
                        Ok(None) => {}
                        Err(reason) => {
                            if reason == RefusalDetail::Unavailable {
                                crate::gameplay_transport::host::record_unresolved();
                            }
                            tx.rollback().await?;
                            return Ok(Err(reason));
                        }
                    }
                }
                let shared_hunt = match (hunt_request, hunt_index) {
                    (Some(request), Some(index)) if !matches!(request, HuntRequest::Legacy(_)) => {
                        **step = "party_hunt";
                        match shared::prepare(&mut tx, &authority, &view.source, shared::Context {
                            runtime, streams: owner.host.analyser(), index, request,
                        }).await {
                            Ok(plan) => Some(plan),
                            Err(reason) => {
                                tx.rollback().await?;
                                return Ok(Err(reason));
                            }
                        }
                    }
                    _ => None,
                };
                if hunt_mutation {
                    let mut plan = shared_hunt.ok_or(DurabilityError::InvalidStoredState)?;
                    let mut lists = BTreeMap::new();
                    let snapshot = view.source.clone();
                    let projected = session_view.project(admitted, view, &BTreeMap::new(), &mut lists);
                    let Some(payload) = projected.and_then(|projected| plan.finish(&projected, hunt_index?)) else {
                        tx.rollback().await?;
                        return Ok(Err(RefusalDetail::Unavailable));
                    };
                    let receipt = world_party::ingress::write_hunt_receipt(&mut tx, &authority, command_type, binding, &payload).await?;
                    // Stage before COMMIT while the runtime guard excludes loot publication.
                    // Both mutations retain any new boundary and its facts across a busy checkout.
                    plan.stage_boundaries(owner.host.analyser(), receipt)
                        .ok_or(DurabilityError::Unavailable)?;
                    **hunt_plan = Some((plan, receipt));
                    **hunt_commit_attempted = true;
                    **step = "hunt_commit";
                    let committed = crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await;
                    if matches!(&committed, Err(DurabilityError::CommitOutcomeUnknown)) {
                        crate::gameplay_transport::host::record_unresolved();
                    }
                    committed?;
                    #[cfg(any(test, feature = "test-support"))]
                    if LOSE_PARTY_HUNT_COMMIT_ACK.try_with(|lose| lose.replace(false)).unwrap_or(false) {
                        crate::gameplay_transport::host::record_unresolved();
                        return Err(DurabilityError::CommitOutcomeUnknown);
                    }
                    crate::gameplay_transport::host::record_unresolved();
                    **step = "hunt_boundary_install";
                    let (plan, receipt) = hunt_plan.as_ref().ok_or(DurabilityError::InvalidStoredState)?;
                    if plan.apply_committed(owner.host.analyser(), *receipt).is_none()
                        || tokio::time::Instant::now() >= deadline
                    {
                        return Ok(Err(RefusalDetail::Unavailable));
                    }
                    **hunt_plan = None;
                    **hunt_reply = Some((payload, snapshot));
                    return Ok(Ok(None));
                }
                let icon_recipients = if matches!(intent, Some(PartyIntent::PassLeadership(_)))
                    && let Some(receipt) = &receipt
                    && receipt.disposition == "APPLIED"
                    && !receipt.replayed
                    && let Some(party) = view.source.party_id.filter(|id| receipt.party_id == Some(*id))
                {
                    **step = "party_icon_recipients";
                    Some(world_party::ingress::notify_party_icons_in_transaction(&mut tx, &authority, party)
                        .await.map_err(|_| DurabilityError::Unavailable)?)
                } else {
                    None
                };
                **step = "transaction_commit";
                crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
                Ok(Ok(Some((receipt, view, refused, shared_hunt, icon_recipients))))
            })
        }).await;
            if retry_commit && matches!(&outcome, Err(DurabilityError::CommitOutcomeUnknown)) {
                retry_commit = false;
                continue;
            }
            break outcome;
        };
        if intent.is_some() {
            let (stored, changed) = match &outcome {
                Ok(Ok(Some((receipt, source, ..)))) => (
                    Some(&source.source),
                    receipt
                        .as_ref()
                        .is_some_and(|receipt| receipt.disposition == "APPLIED"),
                ),
                Ok(_) => (None, false),
                // The commit may have landed without its answer.
                Err(_) => {
                    self.host.forget_kill_copies();
                    (None, true)
                }
            };
            if changed {
                runtime.note_party_change(*fence.character_id.as_bytes(), stored);
            }
        }
        match outcome {
            Ok(Ok(None)) if let Some((payload, snapshot)) = hunt_reply => {
                let _ = runtime.project_world_party(actor, admitted.game_session_id, snapshot);
                self.host.forget_kill_copies();
                crate::gameplay_transport::host::record_committed();
                view.hunt_reply = Some(Ok(payload));
                None
            }
            Ok(Ok(Some((receipt, source, refused, shared_hunt, icon_recipients)))) => {
                if let Some(tokens) = &icon_recipients {
                    self.host.party_icon_updates().publish(tokens);
                }
                if let Some(plan) = &shared_hunt {
                    plan.apply(self.host.analyser())?;
                }
                self.host.forget_kill_copies();
                if runtime
                    .project_world_party(actor, admitted.game_session_id, source.source.clone())
                    .is_err()
                {
                    return unavailable("runtime_projection");
                }
                if refused {
                    return bytes(PartyDisposition::NotVisible);
                }
                if let Some(receipt) = receipt {
                    return bytes(match receipt.disposition.as_str() {
                        "APPLIED" => PartyDisposition::Ok,
                        "NOT_LEADER" => PartyDisposition::NotLeader,
                        "ALREADY_MEMBER" => PartyDisposition::AlreadyInParty,
                        "NOT_INVITED" => PartyDisposition::NotInvited,
                        "NOT_VISIBLE" => PartyDisposition::NotVisible,
                        "LOGOUT_BLOCKED" => PartyDisposition::LogoutBlocked,
                        "NOT_MEMBER" => PartyDisposition::NotMember,
                        "AGGRESSION_CONFLICT" => PartyDisposition::Rejected,
                        _ => PartyDisposition::Rejected,
                    });
                }
                // The durable membership is authority. Resolve only its members through
                // current exact actor/session leases under the same owning guards.
                let Some(effects) = self.party_member_effects(admitted, &runtime, &states, &source)
                else {
                    return unavailable("member_effects_census");
                };
                let list_selected = command_type == COMMAND_TYPE_PARTY_QUERY
                    && admitted
                        .continuity
                        .selected_capabilities
                        .contains(CAPABILITY_PARTY_LIST_V1);
                let mut lists = if list_selected {
                    list::project(&runtime, &states, actor, &source)
                } else {
                    BTreeMap::new()
                };
                let hunt_members = if hunt {
                    source.members.clone()
                } else {
                    Vec::new()
                };
                let Some(mut projected) = view.project(admitted, source, &effects, &mut lists)
                else {
                    return unavailable("session_view_projection");
                };
                if let Some(index) = hunt_index {
                    let hunt_reply = match shared_hunt {
                        Some(mut plan) => plan.finish(&projected, index),
                        None => match &view.hunt_request {
                            Some(HuntRequest::Legacy(prices)) => super::analyser_party::project(
                                &runtime,
                                self.host.analyser(),
                                &hunt_members,
                                &projected,
                                index,
                                prices,
                            ),
                            _ => None,
                        },
                    };
                    view.hunt_reply = hunt_reply.map(Ok);
                }
                drop(attack);
                drop(states);
                drop(runtime);
                drop(permit);
                if list_selected {
                    // Enrichment uses existing owners after releasing the runtime/spell guards.
                    if !self
                        .enrich_party_list(admitted, actor, &fence, &mut projected)
                        .await
                    {
                        return bytes(PartyDisposition::Rejected);
                    }
                }
                encode_party_result_for_peer(&projected, list_selected)
                    .ok()
                    .or_else(|| unavailable("result_encoding"))
            }
            Ok(Err(reason)) => {
                view.refuse_hunt(reason);
                unavailable(failed_step)
            }
            Ok(Ok(None)) | Err(_) => unavailable(failed_step),
        }
    }
}

#[cfg(test)]
#[path = "party_command_tests.rs"]
mod tests;

/// Read the five production party spell conditions; expiry/removal produces zero on refresh.
fn member_party_spell_durations(
    state: &oteryn_gameplay_spell::spell::cast::PlayerSpellState,
    now: u64,
) -> [u32; 5] {
    let mut remaining = [0; 5];
    let conditions = state.owned_conditions();
    for instance in conditions.instances() {
        let index = match instance.definition().key() {
            "candidate:spell/train_party/effect-attributes" => 0,
            "candidate:spell/protect_party/effect-attributes" => 1,
            "candidate:spell/enchant_party/effect-attributes" => 2,
            "candidate:spell/heal_party/effect-regeneration" => 3,
            "candidate:spell/enlighten_party/effect-regeneration" => 4,
            _ => continue,
        };
        if conditions
            .active_at(instance.definition().condition_type().conflict_key(), now)
            .is_some()
        {
            remaining[index] = instance
                .remaining_duration_ms(now)
                .and_then(|ms| u32::try_from(ms).ok())
                .unwrap_or(0);
        }
    }
    remaining
}
