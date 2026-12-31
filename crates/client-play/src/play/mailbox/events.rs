//! Session event reduction and coalescing before delivery to the shell.
use super::{Mailbox, ServerMessageInbox};
use oteryn_session::{ActorPosition, SessionEvent, WorldObjectOverlayEntry, WorldSpatialEntity};

/// Pushed deltas coalesced to latest state, so an undrained shell holds a bounded amount.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pushed {
    /// A committed activity switch invalidates the source view's queued actions.
    pub scope_changed: bool,
    pub scope_session: Option<[u8; 16]>,
    pub activity_scope: Option<oteryn_session::activity_scope::ActivityScopeSnapshot>,
    pub served_channel: Option<Option<oteryn_client_runtime::channel_list::ServedChannel>>,
    pub world_weather: Option<oteryn_session::world_weather::WorldWeather>,
    pub personal_map_marks: Option<
        Result<
            oteryn_client_ui::personal_map_marks::PersonalMapMarks,
            oteryn_session::CommandStatus,
        >,
    >,
    pub world_clock: Option<oteryn_session::world_clock::WorldClock>,
    pub achievements: Vec<oteryn_client_ui::achievement_notices::AchievementEarned>,
    pub sounds: Vec<crate::play::SoundCue>,
    pub visuals: Vec<oteryn_session::PresentationEventKind>,
    pub notices: Box<oteryn_client_ui::tutorial_notices::NoticePanel>,
    /// Latest complete live map window, reduced before publication.
    pub map: Option<Box<oteryn_session::world_map::WorldMapViewSnapshot>>,
    /// Transient domain-16 updates, reduced before publication to the shell.
    pub quests: Vec<oteryn_client_runtime::quest_log::QuestUpdate>,
    /// Transient domain-57 messages retained in order; they are never coalesced to one value.
    pub server_messages: ServerMessageInbox,
    /// The latest own-actor position pushed by domain 1.
    pub own: Option<ActorPosition>,
    /// The current own actor identity, replaced across activity handoffs.
    pub own_identity: Option<[u8; 16]>,
    /// The latest full list of the other visible entities, when it changed.
    pub entities: Option<Vec<WorldSpatialEntity>>,
    pub appearances: Option<Vec<oteryn_session::VisibleAppearance>>,
    /// The latest domain-2 entry per placement, in first-pushed order of placement.
    pub markers: Vec<WorldObjectOverlayEntry>,
    pub markers_reset: bool,
    pub motion_reset: bool,
    pub chat_reset: bool,
    pub chat_lines: Vec<oteryn_session::ChatLine>,
    pub chat_rooms: Option<oteryn_session::ChatRoomSet>,
    pub vip_presence: Option<oteryn_session::VipPresenceBatch>,
    /// N006: the own character took a hit from an attacker while attacking a target.
    pub own_hit_flash: bool,
    /// Everyone who wounded the own character since the last delivery, at most `MAX_ATTACKERS`.
    pub attackers: std::collections::BTreeSet<oteryn_session::EntityRef>,
    /// The latest guild emblem list under capability 509.
    pub guild_emblems: Option<Vec<oteryn_session::guild_emblem::GuildEmblem>>,
}

/// More attackers than this cannot stand around the player on the screen.
const MAX_ATTACKERS: usize = 256;

impl Pushed {
    pub(in crate::play) fn mark_attackers(
        &mut self,
        attackers: impl IntoIterator<Item = oteryn_session::EntityRef>,
    ) {
        for attacker in attackers {
            if self.attackers.len() < MAX_ATTACKERS {
                self.attackers.insert(attacker);
            }
        }
    }

    /// Folds `newer` over `self`: its position and entries win.
    pub(super) fn absorb(&mut self, newer: Self) {
        if newer.activity_scope.is_some() {
            *self = Self::default();
        }
        if newer.scope_changed {
            self.personal_map_marks = None;
        }
        self.scope_changed |= newer.scope_changed;
        self.scope_session = newer.scope_session.or(self.scope_session);
        self.activity_scope = newer.activity_scope.or(self.activity_scope.take());
        self.motion_reset |= newer.motion_reset;
        crate::play::feature_0023_presentation::protocol::absorb_visuals(
            &mut self.visuals,
            newer.visuals,
        );
        crate::play::feature_0023_presentation::protocol::absorb_sounds(
            &mut self.sounds,
            newer.sounds,
        );
        for text in newer.notices.tutorial {
            self.notices
                .apply(oteryn_client_runtime::tutorial_notices::Notice::Tutorial(
                    text,
                ));
        }
        self.notices.save_minutes = newer.notices.save_minutes.or(self.notices.save_minutes);
        self.served_channel = newer.served_channel.or(self.served_channel);
        self.world_clock = newer.world_clock.or(self.world_clock);
        self.world_weather = newer.world_weather.or(self.world_weather);
        self.personal_map_marks = newer.personal_map_marks.or(self.personal_map_marks.take());
        self.map = newer.map.or(self.map.take());
        self.own = newer.own.or(self.own);
        self.own_identity = newer.own_identity.or(self.own_identity);
        self.entities = newer.entities.or(self.entities.take());
        self.appearances = newer.appearances.or(self.appearances.take());
        self.server_messages.append(newer.server_messages);
        self.achievements.extend(newer.achievements);
        if newer.chat_reset {
            self.chat_lines.clear();
            self.chat_reset = true;
        }
        self.chat_lines.extend(newer.chat_lines);
        self.chat_rooms = newer.chat_rooms.or(self.chat_rooms);
        self.vip_presence = newer.vip_presence.or(self.vip_presence.take());
        self.own_hit_flash |= newer.own_hit_flash;
        self.mark_attackers(newer.attackers);
        self.guild_emblems = newer.guild_emblems.or(self.guild_emblems.take());
        if newer.markers_reset {
            self.markers.clear();
            self.markers_reset = true;
        }
        self.quests.extend(newer.quests);
        for entry in newer.markers {
            self.set_marker(entry);
        }
    }
}

impl Mailbox {
    /// `entities` are as the server sent them; the shell gets them in the native frame.
    pub(in crate::play) fn entities(&mut self, entities: Vec<WorldSpatialEntity>) {
        oteryn_client_ui::player_typing::protocol::retain_visible(
            &mut self.player_typing,
            &entities,
        );
        self.retain_live_status_targets(&entities);
        let native = self.native_entities(&entities);
        self.pushed.entities = Some(native);
        self.gone_actors.note(&self.entities_wire, &entities);
        self.entities_wire = entities;
    }

    pub(in crate::play) fn push_events(&mut self, mut events: Vec<SessionEvent>) {
        let received_at = tokio::time::Instant::now();
        oteryn_client_ui::party_membership_notices::observed(
            &self.party,
            &mut self.party_notice_refresh,
            events
                .iter()
                .filter(|event| matches!(event, SessionEvent::PartyMembershipNotice(_)))
                .count(),
        );
        let ambient_stop = events
            .iter()
            .rposition(|event| matches!(event, SessionEvent::ActivityScope(_)))
            .and_then(|index| {
                events.drain(..index).rfind(|event| {
                    matches!(
                        event,
                        SessionEvent::Presentation(delta)
                            if matches!(delta.value.as_slice(), [oteryn_session::PresentationEvent {
                                kind: oteryn_session::PresentationEventKind::AmbientSound { cue_id: 0 },
                                ..
                            }])
                    )
                })
            });
        // A full replacement puts its snapshot events before the domain records.
        // The join MOTD shares the replacement sequence and does not advance a revision.
        let replacement = events.iter().enumerate().rev().find_map(|(index, event)| {
            if let SessionEvent::GatedSnapshotReplaced(delta) = event
                && delta.value.domain_id
                    == oteryn_session::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE
            {
                Some((index, delta.server_sequence))
            } else {
                None
            }
        });
        if let Some((index, sequence)) = replacement {
            events
                .extract_if(..index, |event| {
                    if let SessionEvent::ServerMessage(delta) = event {
                        delta.server_sequence != sequence
                            || delta.base_revision != delta.new_revision
                    } else {
                        // Presentation cues and notice categories are transient and never part
                        // of a join snapshot.
                        matches!(
                            event,
                            SessionEvent::Presentation(_) | SessionEvent::ServerMessageCategory(_)
                        )
                    }
                })
                .for_each(drop);
        }
        if let Some(stop) = ambient_stop {
            // The scope event clears the source projection. Apply its ambient stop
            // just after the barrier so any destination ambient cue can replace it.
            events.insert(1, stop);
        }
        self.console_events(&events);
        self.activity_scope_events(&events);
        self.live_status_visibility(&events);
        self.channel_list_events(&events);
        self.appearance_events(&events);
        self.pvp_expert_events(&events);
        self.cyclopedia_discovery_events(&events);
        self.inventory_events(&events);
        self.container_events(&events);
        crate::play::feature_0060_player_trade::protocol::reduce(&mut self.player_trade, &events);
        crate::play::feature_local_spell_action_bar::protocol::vitals_events(self, &events);
        self.death_protection_events(&events);
        self.dialogue_events(&events);
        crate::play::feature_0232_team_finder_members::protocol::notices(
            &mut self.discovery.teams,
            &events,
        );
        self.npc_shop_events(&events);
        for event in &events {
            if let SessionEvent::ServerSaveCountdown(delta) = event {
                let duration =
                    std::time::Duration::from_secs(u64::from(delta.value.minutes_remaining) * 60);
                // The server rounds the remaining interval up to a whole minute.
                // Repeated notices for this epoch can tighten its upper bound.
                let epoch = delta.value.ending_epoch;
                if let Some(bound) = received_at.into_std().checked_add(duration) {
                    let upper = self
                        .reward_reset
                        .filter(|(previous, _)| *previous == epoch)
                        .map_or(bound, |(_, previous)| previous.min(bound));
                    self.reward_reset = Some((epoch, upper));
                }
            }
            if let SessionEvent::GatedSnapshotReplaced(delta) = event
                && delta.value.domain_id == 1
            {
                self.pushed.motion_reset = true;
            }
            if let SessionEvent::ContainerViews(update) = event {
                crate::play::feature_0230_browse_field::protocol::replace_views(
                    &mut self.browse_field,
                    update.value.clone(),
                );
            }
            if let SessionEvent::PlayerTyping(update) = event {
                oteryn_client_ui::player_typing::protocol::reduce(
                    &mut self.player_typing,
                    update.value,
                );
            }
        }
        crate::play::feature_0010_analyser::protocol::reduce(self, &events);
        crate::play::feature_0134_party_skull::protocol::reduce(
            &mut self.properties.party_skull,
            &events,
        );
        crate::play::feature_0287_actor_spell_catalog::protocol::reduce(self, &events);
        crate::play::feature_0291_cast_chat::protocol::reduce(self, &events);
        self.mount_actor_published(&events);
        self.coalesce_events(events);
        self.check_server_messages();
        let notices = std::mem::take(&mut self.pushed.achievements);
        self.reduce_achievement_notices(notices);
        for text in std::mem::take(&mut self.pushed.notices.tutorial) {
            // The server's walk refusal (USE-AUTOWALK-1 canonical text).
            if text == "There is no way." {
                oteryn_client_ui::target_move::no_way(&mut self.target_walk);
                // OTClient `textmessage.lua` shows it as a failure message, not as a tutorial.
                #[cfg(bevy_shell)]
                {
                    self.window_notice(
                        crate::play::feature_local_text_messages::view::NoticeKind::System,
                        text,
                    );
                    continue;
                }
            }
            self.notices
                .apply(oteryn_client_runtime::tutorial_notices::Notice::Tutorial(
                    text,
                ));
        }
        if let Some(minutes) = self.pushed.notices.save_minutes.take() {
            self.notices
                .apply(oteryn_client_runtime::tutorial_notices::Notice::ServerSave { minutes });
        }
        let deltas = std::mem::take(&mut self.pushed.quests);
        crate::play::feature_0016_quest_log::protocol::reduce(self, deltas);
        crate::play::feature_0240_chat_party_room::protocol::reset_if_replaced(self);
        for line in std::mem::take(&mut self.pushed.chat_lines) {
            oteryn_client_ui::party::push_feedback(&mut self.party, &line);
            oteryn_client_ui::chat_party_room::push_line(&mut self.chat_party_room, line);
        }
        if let Some(rooms) = self.pushed.chat_rooms.take() {
            oteryn_client_ui::chat_party_room::replace_rooms(&mut self.chat_party_room, rooms);
        }
        if let Some(presence) = self.pushed.vip_presence.take() {
            if self.social_channel_selected {
                let notices = oteryn_client_ui::social_channel::presence_notices(
                    &self.party.channel_names,
                    &self.vip_presence.presence,
                    &presence,
                );
                for notice in notices {
                    self.vip_channel_notice_serial += 1;
                    let serial = self.vip_channel_notice_serial;
                    self.vip_channel_notices.push((serial, notice));
                }
            }
            self.chat.console.communication.vip_names = presence
                .entries
                .iter()
                .map(|entry| entry.name.to_lowercase())
                .collect();
            self.chat_private.communication = self.chat.console.communication.clone();
            self.chat_party_room.communication = self.chat.console.communication.clone();
            self.vip_presence_confirmed_at = Some(received_at);
            oteryn_client_ui::vip_presence::replace(&mut self.vip_presence, presence);
        }
        if let Some(position) = self.pushed.own
            && let (Ok(x), Ok(y), Ok(floor)) = (
                u16::try_from(position.x),
                u16::try_from(position.y),
                i8::try_from(position.floor),
            )
        {
            self.hireling.target = Some((x, y, floor));
        }
    }
}
