//! S04c extends the existing CHAT owner and its World relay; no second chat service.
use crate::chat::ChatText;
use crate::chat::relay::RelayDestination;
use crate::domain::character_name::CharacterName;
use crate::durability::chat_public::{HelpAction, HelpReceipt, PublicChatAccess};
use crate::durability::chat_text::TEXT_MAX_CHARS;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::gameplay_transport::host::AdmittedSession;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::result;
use oteryn_gameplay_social_rules::public_channels::PublicChatFacts;
use oteryn_protocol_oteryn::chat::public_channels::CAPABILITY_CHAT_PUBLIC_CHANNELS_V1;
use oteryn_protocol_oteryn::chat::{
    ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom, ChatRoomSet,
};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::public_channels::PublicRoomState;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::public_channels::room_rule;

fn help_command(text: &str) -> Option<(HelpAction, &str)> {
    text.strip_prefix("!mute ")
        .map(|name| (HelpAction::Mute, name))
        .or_else(|| {
            text.strip_prefix("!unmute ")
                .map(|name| (HelpAction::Unmute, name))
        })
}

fn guild_leaders_text(
    access: &PublicChatAccess,
    name: &CharacterName,
    text: &ChatText,
) -> Option<ChatText> {
    // Crystal 201189f8, guild_leaders.lua:5-20. Keep the full label within the chat bound.
    let label = match (access.role.access, access.guild_name.as_deref()) {
        (true, Some(guild)) => format!("[Staff][{guild}]"),
        (true, None) => "[Staff]".to_owned(),
        (false, Some(guild)) => format!("[{guild}]"),
        (false, None) => return None,
    };
    let mut line = format!("{} {label}: {}", name.as_str(), text.as_str());
    if let Some((end, _)) = line.char_indices().nth(TEXT_MAX_CHARS) {
        line.truncate(end);
    }
    ChatText::parse(&line).ok()
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    async fn public_facts(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(CurrentCharacterItemFence, PublicChatAccess, PublicChatFacts)> {
        let fence = admitted.item_fence?;
        let actor = admitted.runtime_actor?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let (level, has_vocation) = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if runtime.owner_fence().is_err()
                || admitted.world_id != binding.world_id()
                || binding.channel_id() != Some(admitted.channel_id)
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
            {
                return None;
            }
            let states = self.host.spell_states().lock().await;
            match states.get(&runtime, actor, admitted.game_session_id) {
                Some(state) => (state.character_facts().level, true),
                None => (self.host.chat().level(admitted.game_session_id), false),
            }
        };
        let access = crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root)
            .retry_command_guard(async || {
                self.root
                    .read_public_chat_access(self.character, self.holder, fence)
                    .await
            })
            .await
            .ok()??;
        let facts = PublicChatFacts {
            role: access.role,
            level,
            has_vocation,
            premium: false,
            guild_leader: access.guild_leader,
        };
        Some((fence, access, facts))
    }

    pub async fn public_chat_admit(
        &self,
        admitted: AdmittedSession,
        _rooms: ChatRoomSet,
    ) -> ChatRoomSet {
        if !self.host.chat().public_begin(admitted) {
            return ChatRoomSet::default();
        }
        let facts = self.public_facts(admitted).await.map(|(_, _, facts)| facts);
        if !self.host.chat().public_update(&admitted, facts) {
            return ChatRoomSet::default();
        }
        self.host.chat().public_show_rooms(&admitted)
    }

    /// Called by the existing CHAT wire adapter with the original admitted connection fence.
    /// All public-room intents finish here; other chat owners keep their existing paths.
    pub async fn public_chat_preflight(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: &ChatIntent,
    ) -> Option<Option<ChatIntentResult>> {
        if !matches!(
            intent,
            ChatIntent::OpenRoom(_) | ChatIntent::CloseRoom(_) | ChatIntent::Room { .. }
        ) {
            return None;
        }
        let help = match intent {
            ChatIntent::Room {
                room: ChatRoom::Help,
                text,
            } => ChatText::parse(text).ok().and_then(|text| {
                help_command(text.as_str()).map(|(action, name)| (action, name.to_owned()))
            }),
            _ => None,
        };
        // A durable Help result precedes current role/mute/room gates. In particular,
        // a role revocation after COMMIT cannot turn its unresolved result into a refusal.
        if let Some((action, target)) = &help {
            let Some(fence) = admitted.item_fence else {
                return Some(None);
            };
            if fence.game_session_id != admitted.game_session_id
                || fence.connection_generation.get() != admitted.continuity.connection_generation
                || fence.runtime_scope
                    != crate::foundation::RuntimeScopeRefV1::channel(
                        admitted.world_id,
                        admitted.channel_id,
                    )
            {
                return Some(None);
            }
            // A chat command is never parked, so a busy holder is waited for here. Only a
            // refused checkout is repeated, before any SQL of this command.
            let receipt =
                crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root)
                    .retry_durability("help_channel_receipt", || {
                        self.root.read_help_channel_receipt(
                            self.character,
                            self.holder,
                            fence,
                            command_id,
                            *action,
                            target.clone(),
                        )
                    })
                    .await;
            match receipt {
                Ok(HelpReceipt::Retained(result)) => return Some(Some(result)),
                Ok(HelpReceipt::Unrecorded) => {}
                Ok(HelpReceipt::StaleFence) | Err(_) => return Some(None),
            }
        }
        Some(
            self.public_chat_intent(admitted, command_id, intent, help.as_ref())
                .await,
        )
    }

    async fn public_help_refusal(
        &self,
        fence: CurrentCharacterItemFence,
        command_id: u64,
        request: Option<&(HelpAction, String)>,
        refusal: ChatIntentResult,
    ) -> Option<ChatIntentResult> {
        let Some((action, target)) = request else {
            return Some(refusal);
        };
        crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root)
            .retry_durability("help_channel_refusal", || {
                self.root.refuse_help_channel(
                    self.character,
                    self.holder,
                    fence,
                    command_id,
                    (*action, target.clone()),
                    refusal,
                )
            })
            .await
            .ok()
            .flatten()
    }

    async fn public_chat_intent(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: &ChatIntent,
        help: Option<&(HelpAction, String)>,
    ) -> Option<ChatIntentResult> {
        let room = match intent {
            ChatIntent::OpenRoom(room)
            | ChatIntent::CloseRoom(room)
            | ChatIntent::Room { room, .. } => *room,
            _ => return None,
        };
        let selected = admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CHAT_PUBLIC_CHANNELS_V1);
        if room.requires_public_channels() && !selected {
            return Some(result(ChatDisposition::Rejected));
        }
        let session = admitted.game_session_id;
        // A restored mute applies before a relay or an access refresh can fail. Help
        // moderation commands still go through their role and durable receipt owner.
        if let ChatIntent::Room { text, .. } = intent
            && help.is_none()
            && let Some(wait_seconds) = self
                .host
                .chat()
                .public_mute_wait(&admitted, self.host.owner_now())
            && ChatText::parse(text).is_ok()
        {
            return self
                .host
                .persist_chat_mute(session)
                .await
                .then_some(ChatIntentResult {
                    disposition: ChatDisposition::Muted,
                    wait_seconds,
                });
        }
        let Some((fence, access, mut facts)) = self.public_facts(admitted).await else {
            self.host.chat().public_update(&admitted, None);
            // Without current role facts we cannot classify a command-looking Help line
            // as ordinary speech or a moderator mutation. Preserve its pending identity.
            return help
                .is_none()
                .then(|| result(ChatDisposition::ChatUnavailable));
        };
        if !self.host.chat().public_update(&admitted, Some(facts)) {
            return None;
        }
        if matches!(intent, ChatIntent::CloseRoom(_)) {
            return self.host.chat().public_set_room(&admitted, room, false);
        }
        if !facts.can_join(room_rule(room)) {
            return Some(result(ChatDisposition::NotAllowed));
        }
        if matches!(intent, ChatIntent::OpenRoom(_)) {
            return self.host.chat().public_set_room(&admitted, room, true);
        }
        let ChatIntent::Room { text, .. } = intent else {
            return Some(result(ChatDisposition::Rejected));
        };
        let Ok(text) = ChatText::parse(text) else {
            return Some(result(ChatDisposition::Rejected));
        };
        // Crystal treats these strings as ordinary text for group1. Only a recognized
        // moderator command journals terminal preflight refusals in the Help owner.
        let moderation = help.filter(|_| facts.role.group_id >= 2);
        if let Some(wait_seconds) = self.host.staff_mute_wait(session).await {
            return self
                .public_help_refusal(
                    fence,
                    command_id,
                    moderation,
                    ChatIntentResult {
                        disposition: ChatDisposition::Muted,
                        wait_seconds,
                    },
                )
                .await;
        }
        let now = self.host.owner_now();
        if let Some(refused) = self.host.chat().public_send_gate(&admitted, room, now) {
            if refused.disposition == ChatDisposition::Muted
                && !self.host.persist_chat_mute(session).await
            {
                return None;
            }
            return self
                .public_help_refusal(fence, command_id, moderation, refused)
                .await;
        }
        if !facts.can_speak(room_rule(room))
            && matches!(room, ChatRoom::English | ChatRoom::Advertising)
        {
            facts.premium = self
                .host
                .session_premium_gate(session)
                .await
                .premium_current();
        }
        if !facts.can_speak(room_rule(room)) {
            return self
                .public_help_refusal(
                    fence,
                    command_id,
                    moderation,
                    result(ChatDisposition::LevelTooLow),
                )
                .await;
        }
        if room == ChatRoom::Help && access.help_wait_seconds > 0 {
            return self
                .public_help_refusal(
                    fence,
                    command_id,
                    moderation,
                    ChatIntentResult {
                        disposition: ChatDisposition::Muted,
                        wait_seconds: access.help_wait_seconds,
                    },
                )
                .await;
        }
        let Some(name) = self.host.chat().public_name(&admitted) else {
            return self
                .public_help_refusal(
                    fence,
                    command_id,
                    moderation,
                    result(ChatDisposition::ChatUnavailable),
                )
                .await;
        };
        let Some(relay) = self.host.chat().relay() else {
            return self
                .public_help_refusal(
                    fence,
                    command_id,
                    moderation,
                    result(ChatDisposition::ChatUnavailable),
                )
                .await;
        };
        if let Some((action, target)) = moderation {
            let Ok(target) = CharacterName::parse(target) else {
                return self
                    .public_help_refusal(
                        fence,
                        command_id,
                        moderation,
                        result(ChatDisposition::NotOnline),
                    )
                    .await;
            };
            let changed =
                crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root)
                    .retry_durability("help_channel_change", || {
                        self.root.mutate_help_channel(
                            self.character,
                            self.holder,
                            fence,
                            command_id,
                            *action,
                            target.clone(),
                        )
                    })
                    .await;
            return Some(
                // The mutation is over here: its holder wait never spans the relay send.
                match changed {
                    Ok(Some(done)) => {
                        if done.applied
                            && let Some(target) = done.target_name
                        {
                            let announcement = match *action {
                                HelpAction::Mute => format!(
                                    "{target} has been muted by {} for using Help Channel inappropriately.",
                                    name.as_str()
                                ),
                                HelpAction::Unmute => format!("{target} has been unmuted."),
                            };
                            if let Ok(announcement) = ChatText::parse(&announcement) {
                                // The durable result is final; relay delivery remains at most once.
                                let _ = relay
                                    .send(RelayDestination::Room { room }, name, announcement)
                                    .await;
                            }
                        }
                        done.result
                    }
                    Ok(None) => return None, // Stale authority supplies no terminal receipt.
                    Err(_) => return None, // The writer may have committed: retain pending ingress.
                },
            );
        }
        let text = if room == ChatRoom::GuildLeaders {
            let Some(text) = guild_leaders_text(&access, &name, &text) else {
                return Some(result(ChatDisposition::Rejected));
            };
            text
        } else {
            text
        };
        if let Some(refused) = self.host.chat().public_claim_interval(&admitted, room, now) {
            return Some(refused);
        }
        Some(
            match relay
                .send(RelayDestination::Room { room }, name, text)
                .await
            {
                Ok(()) => result(ChatDisposition::Ok),
                Err(disposition) => result(disposition),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::GameSessionId;
    use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
    use oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::ChatRelay;
    use oteryn_protocol_oteryn::chat::ChatLine;
    use oteryn_simulation_determinism::SemanticTimeMicros;
    use std::sync::Arc;

    fn peer(
        session: GameSessionId,
        generation: u64,
        selected: bool,
    ) -> Result<AdmittedSession, Box<dyn std::error::Error>> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
            FirstEntryOutcome, SessionContinuity,
        };
        let mut continuity = SessionContinuity::FRESH;
        continuity.connection_generation = generation;
        continuity.selected_capabilities =
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities::select(
                oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                if selected {
                    &[6, 7, 80, 259]
                } else {
                    &[6, 7, 80]
                },
            )
            .ok_or("capability selection")?;
        Ok(AdmittedSession {
            game_session_id: session,
            world_id: crate::foundation::WorldId::decode(session.as_bytes())?,
            channel_id: crate::foundation::ChannelId::decode(session.as_bytes())?,
            runtime_actor: None,
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity,
            item_fence: None,
        })
    }
    #[test]
    fn public_help_commands_require_exact_prefix_and_preserve_target() {
        assert_eq!(help_command("!mute Aela"), Some((HelpAction::Mute, "Aela")));
        assert_eq!(
            help_command("!unmute Aela"),
            Some((HelpAction::Unmute, "Aela"))
        );
        for text in ["!mute", "!MUTE Aela", "x!mute Aela", "!unmute"] {
            assert_eq!(help_command(text), None);
        }
    }

    #[test]
    fn public_capability_offer_closes_dependencies_without_a_new_route() {
        use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::{
            self, SelectedCapabilities,
        };
        let offered = capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
        assert!(
            offered
                .iter()
                .any(|entry| entry.id == CAPABILITY_CHAT_PUBLIC_CHANNELS_V1)
        );
        for unsupported in [
            capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            capabilities::ITEM_VIEW_OFFERED_CAPABILITIES,
        ] {
            assert!(
                !unsupported
                    .iter()
                    .any(|entry| entry.id == CAPABILITY_CHAT_PUBLIC_CHANNELS_V1)
            );
        }
        for supported in [&[259][..], &[7, 259], &[80, 259], &[7, 80, 259]] {
            let selected = SelectedCapabilities::select(offered, supported);
            assert_eq!(
                selected
                    .is_some_and(|selected| selected.contains(CAPABILITY_CHAT_PUBLIC_CHANNELS_V1)),
                supported.contains(&7) && supported.contains(&80)
            );
        }
    }
    #[test]
    fn public_room_negotiation_never_admits_new_rooms_to_an_old_peer() {
        let mut state = PublicRoomState::default();
        assert!(state.can_join(ChatRoom::Help));
        assert!(!state.can_join(ChatRoom::Tutor));
        state.known = true;
        state.facts = Some(PublicChatFacts {
            role: crate::durability::chat_public::ChatRole {
                group_id: 4,
                account_type: 4,
                access: true,
            },
            level: 20,
            has_vocation: true,
            premium: false,
            guild_leader: false,
        });
        assert!(!state.can_join(ChatRoom::Tutor));
        state.selected = true;
        assert!(state.can_join(ChatRoom::Tutor));
        assert!(state.can_join(ChatRoom::Gamemaster));
        state.facts = None;
        assert!(!state.can_join(ChatRoom::Help));
    }

    #[test]
    fn burst_refills_at_the_exact_server_gate_boundary() {
        use oteryn_gameplay_social_rules::spam::{ChatLimiter, ChatRefusal};

        for (micros, expected) in [
            (3_499_999, Err(ChatRefusal::Muted { seconds: 5 })),
            (3_500_000, Ok(())),
        ] {
            let mut limiter = ChatLimiter::new(SemanticTimeMicros::from_micros(1_000_000));
            for now in 1_000_000..=1_000_003 {
                assert_eq!(
                    limiter.pre_gate_relay(false, SemanticTimeMicros::from_micros(now)),
                    Ok(())
                );
            }
            assert_eq!(
                limiter.pre_gate_relay(false, SemanticTimeMicros::from_micros(micros)),
                expected
            );
        }
    }

    #[test]
    fn public_advertising_intervals_are_independent_and_gamemasters_bypass_them()
    -> Result<(), Box<dyn std::error::Error>> {
        let session =
            GameSessionId::decode(&[1, 144, 0, 0, 0, 1, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1])?;
        let chat = ChatRuntime::default();
        let now = SemanticTimeMicros::from_micros(10_000_000);
        chat.admit_as(session, "Aela", None, now);
        let admitted = peer(session, 1, true)?;
        assert!(chat.public_begin(admitted));
        assert_eq!(
            chat.public_claim_interval(&admitted, ChatRoom::AdvertisingRookgaard, now),
            None
        );
        assert_eq!(
            chat.public_claim_interval(&admitted, ChatRoom::Advertising, now),
            None
        );
        for room in [ChatRoom::Advertising, ChatRoom::AdvertisingRookgaard] {
            assert_eq!(
                chat.public_claim_interval(&admitted, room, now),
                Some(ChatIntentResult {
                    disposition: ChatDisposition::Exhausted,
                    wait_seconds: 120
                })
            );
        }
        let after_two_seconds = SemanticTimeMicros::from_micros(now.get() + 2_000_001);
        assert_eq!(
            chat.public_claim_interval(&admitted, ChatRoom::Advertising, after_two_seconds),
            Some(ChatIntentResult {
                disposition: ChatDisposition::Exhausted,
                wait_seconds: 118,
            })
        );
        let before = SemanticTimeMicros::from_micros(now.get() + 119_999_999);
        assert_eq!(
            chat.public_claim_interval(&admitted, ChatRoom::AdvertisingRookgaard, before),
            Some(ChatIntentResult {
                disposition: ChatDisposition::Exhausted,
                wait_seconds: 1
            })
        );
        let exact = SemanticTimeMicros::from_micros(now.get() + 120_000_000);
        assert_eq!(
            chat.public_claim_interval(&admitted, ChatRoom::AdvertisingRookgaard, exact),
            None
        );
        assert!(chat.public_update(
            &admitted,
            Some(PublicChatFacts {
                role: crate::durability::chat_public::ChatRole {
                    group_id: 4,
                    account_type: 4,
                    access: true
                },
                level: 1,
                has_vocation: false,
                premium: false,
                guild_leader: false
            })
        ));
        for room in [ChatRoom::Advertising, ChatRoom::AdvertisingRookgaard] {
            assert_eq!(chat.public_claim_interval(&admitted, room, exact), None);
        }
        Ok(())
    }

    #[test]
    fn public_global_spam_mute_precedes_rookgaard_interval()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::str::FromStr as _;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let _context = runtime.enter();
        let bytes = [1, 144, 0, 0, 0, 1, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1];
        let session = GameSessionId::decode(&bytes)?;
        let chat = ChatRuntime::default();
        let now = SemanticTimeMicros::from_micros(1_000_000);
        let ring = crate::chat::relay::RelayKeyRing::new(vec![crate::chat::relay::RelayKey::new(
            1, 0, [1; 32],
        )])?;
        let options =
            sqlx::postgres::PgConnectOptions::from_str("postgresql://nobody@127.0.0.1:1/none")?;
        let relay = ChatRelay::new(ring, bytes, options)
            .map_err(|error| format!("relay fixture: {error:?}"))?;
        relay.force_ready(now.get());
        chat.install_relay(Arc::new(relay));
        chat.admit_as(session, "Aela", None, now);
        let admitted = peer(session, 1, true)?;
        assert!(chat.public_begin(admitted));
        assert!(chat.public_update(
            &admitted,
            Some(PublicChatFacts {
                role: crate::durability::chat_public::ChatRole::default(),
                level: 20,
                has_vocation: false,
                premium: false,
                guild_leader: false
            })
        ));
        for room in [ChatRoom::Help, ChatRoom::AdvertisingRookgaard] {
            assert_eq!(
                chat.set_room(session, room, true).disposition,
                ChatDisposition::Ok
            );
        }
        assert_eq!(
            chat.public_claim_interval(&admitted, ChatRoom::AdvertisingRookgaard, now),
            None
        );
        for _ in 0..4 {
            assert_eq!(chat.public_send_gate(&admitted, ChatRoom::Help, now), None);
        }
        let muted = Some(ChatIntentResult {
            disposition: ChatDisposition::Muted,
            wait_seconds: 5,
        });
        assert_eq!(chat.public_send_gate(&admitted, ChatRoom::Help, now), muted);
        assert_eq!(
            chat.public_send_gate(&admitted, ChatRoom::AdvertisingRookgaard, now),
            muted
        );
        Ok(())
    }

    #[test]
    fn reaudit_mount_sound_selection_rejects_the_old_connection()
    -> Result<(), Box<dyn std::error::Error>> {
        let session =
            GameSessionId::decode(&[1, 144, 0, 0, 0, 1, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1])?;
        let chat = ChatRuntime::default();
        chat.admit_as(
            session,
            "Aela",
            None,
            SemanticTimeMicros::from_micros(1_000_000),
        );
        let mut old = peer(session, 1, false)?;
        old.continuity.selected_capabilities =
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities::select(
                oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[6, 7, 80, 288],
            )
            .ok_or("mount capability")?;
        assert!(chat.public_begin(old));
        assert!(
            chat.sessions
                .lock()
                .map_err(|_| "sessions poisoned")?
                .get(&session)
                .ok_or("session")?
                .mount_sounds
        );
        assert!(chat.public_begin(peer(session, 2, false)?));
        assert!(!chat.public_begin(old));
        assert!(
            !chat
                .sessions
                .lock()
                .map_err(|_| "sessions poisoned")?
                .get(&session)
                .ok_or("session")?
                .mount_sounds
        );
        Ok(())
    }

    #[test]
    fn public_old_read_cannot_restore_rooms_after_legacy_reconnect()
    -> Result<(), Box<dyn std::error::Error>> {
        let session =
            GameSessionId::decode(&[1, 144, 0, 0, 0, 1, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1])?;
        let chat = ChatRuntime::default();
        chat.admit_as(
            session,
            "Aela",
            None,
            SemanticTimeMicros::from_micros(1_000_000),
        );
        let old = peer(session, 1, true)?;
        let current = peer(session, 2, false)?;
        let facts = PublicChatFacts {
            role: crate::durability::chat_public::ChatRole {
                group_id: 4,
                account_type: 4,
                access: true,
            },
            level: 20,
            has_vocation: true,
            premium: false,
            guild_leader: false,
        };
        assert!(chat.public_begin(old));
        assert!(chat.public_update(&old, Some(facts)));
        let tutor_line = ChatLine::Room {
            room: ChatRoom::Tutor,
            speaker_name: "Aela".into(),
            text: "old queue".into(),
        };
        {
            let mut sessions = chat.sessions.lock().map_err(|_| "sessions poisoned")?;
            let entry = sessions.get_mut(&session).ok_or("chat session")?;
            entry.rooms.insert(ChatRoom::Tutor);
            entry.egress.push(tutor_line);
        }
        assert!(chat.public_begin(current));
        assert!(chat.public_update(&current, Some(facts)));
        // Complete the old SQL read after the newer legacy connection has admitted.
        assert!(!chat.public_update(&old, Some(facts)));
        assert!(!chat.public_begin(old));
        assert_eq!(chat.public_name(&old), None);
        assert_eq!(chat.public_set_room(&old, ChatRoom::Tutor, false), None);
        let line = ChatLine::Room {
            room: ChatRoom::Help,
            speaker_name: "Aela".into(),
            text: "current queue".into(),
        };
        {
            let mut sessions = chat.sessions.lock().map_err(|_| "sessions poisoned")?;
            let entry = sessions.get_mut(&session).ok_or("chat session")?;
            assert!(entry.public_rooms.matches(&current));
            assert_eq!(entry.egress.peek(), None);
            for room in [
                ChatRoom::Tutor,
                ChatRoom::Gamemaster,
                ChatRoom::GuildLeaders,
                ChatRoom::AdvertisingRookgaard,
            ] {
                assert!(!entry.public_rooms.can_join(room));
                assert!(!entry.rooms.contains(room));
            }
            entry.rooms.insert(ChatRoom::Help);
            entry.egress.push(line.clone());
        }
        assert_eq!(chat.accept_public_room_line(&old, &line), None);
        assert_eq!(chat.accept_public_room_line(&current, &line), Some(line));
        assert_eq!(chat.take_public_rooms_change(&old), None);
        assert!(
            chat.take_public_rooms_change(&current)
                .is_some_and(|rooms| rooms.contains(ChatRoom::Help))
        );
        let newer = peer(session, 3, true)?;
        assert!(chat.public_begin(newer));
        assert!(chat.public_update(&newer, Some(facts)));
        {
            let mut sessions = chat.sessions.lock().map_err(|_| "sessions poisoned")?;
            sessions
                .get_mut(&session)
                .ok_or("chat session")?
                .rooms
                .insert(ChatRoom::Tutor);
        }
        // A replaced legacy connection neither sends nor consumes the selected peer's bit 6.
        assert_eq!(chat.take_public_rooms_change(&current), None);
        assert!(
            chat.take_public_rooms_change(&newer)
                .is_some_and(|rooms| rooms.contains(ChatRoom::Tutor))
        );
        assert_eq!(chat.take_public_rooms_change(&newer), None);
        Ok(())
    }
}
