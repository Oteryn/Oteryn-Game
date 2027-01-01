//! Apply typed domain deltas to this connection after envelope validation.
use super::*;

/// Decode a stash reply with the stack metadata selected for its connection.
pub fn decode_stash_reply_with_stack_maximum(
    payload: &[u8],
    stack_maximum: bool,
) -> Result<stash::StashReply, SessionError> {
    let mut reply = stash::decode_stash_reply(payload)
        .map_err(|_| SessionError::Protocol(FoundationProtocolError::MalformedFrame))?;
    if !stack_maximum {
        for row in &mut reply.rows {
            row.stack_maximum = None;
        }
    }
    Ok(reply)
}

impl<S: SessionStream> Session<S> {
    /// Decode a stash reply using the stack metadata negotiated on this connection.
    pub fn decode_stash_reply(&self, payload: &[u8]) -> Result<stash::StashReply, SessionError> {
        decode_stash_reply_with_stack_maximum(
            payload,
            self.is_selected(stash::CAPABILITY_STASH_STACK_MAXIMUM_V1),
        )
    }

    /// The domain store: applies one validated `StateDelta` by its own domain. It must be based
    /// on exactly the stored revision, carry the domain's registered `delta_type` and, where the
    /// domain has one, the loaded `content_generation`. Nothing is stored unless every check and
    /// the typed decode pass.
    pub(crate) fn apply_state_delta(
        &mut self,
        server_sequence: u64,
        payload: &[u8],
    ) -> Result<SessionEvent, SessionError> {
        let delta = decode_state_delta(payload)?;
        let (domain_id, base_revision, new_revision) =
            (delta.domain_id, delta.base_revision, delta.new_revision);
        fn applied<T>(sequence: u64, base: u64, new: u64, value: T) -> AppliedDelta<T> {
            AppliedDelta {
                server_sequence: sequence,
                base_revision: base,
                new_revision: new,
                value,
            }
        }
        match domain_id {
            stash::DOMAIN_STASH
            | market::STATE_DOMAIN_MARKET
            | cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER => {
                if !capability_of_domain(domain_id).is_some_and(|id| self.is_selected(id)) {
                    return Err(SessionError::UnselectedDomain { domain_id });
                }
                let revision = self
                    .gated_revisions
                    .iter()
                    .find(|(id, _)| *id == domain_id)
                    .map_or(0, |(_, revision)| *revision);
                check_delta(&delta, 1, revision)?;
                let malformed = || SessionError::Protocol(FoundationProtocolError::MalformedFrame);
                let payload = match domain_id {
                    stash::DOMAIN_STASH => {
                        let reply = self.decode_stash_reply(delta.payload)?;
                        if self.is_selected(stash::CAPABILITY_STASH_STACK_MAXIMUM_V1) {
                            delta.payload.to_vec()
                        } else {
                            stash::encode_stash_reply(&reply).map_err(|_| malformed())?
                        }
                    }
                    market::STATE_DOMAIN_MARKET => {
                        market::decode_reply(delta.payload).map_err(|_| malformed())?;
                        delta.payload.to_vec()
                    }
                    _ => {
                        let tracker = cyclopedia_tracker::decode_snapshot(delta.payload)
                            .ok_or_else(malformed)?;
                        let previous = self
                            .gated_snapshot(domain_id)
                            .ok_or(SessionError::MissingDomain(domain_id))?;
                        let (mut bestiary, mut bosstiary) =
                            cyclopedia_tracker::decode_domain_snapshot(&previous.payload)
                                .ok_or_else(malformed)?;
                        if tracker.boss {
                            bosstiary = tracker;
                        } else {
                            bestiary = tracker;
                        }
                        cyclopedia_tracker::encode_domain_snapshot(&bestiary, &bosstiary)
                            .ok_or_else(malformed)?
                    }
                };
                let snapshot = GatedSnapshot {
                    domain_id,
                    snapshot_type: 1,
                    revision: new_revision,
                    payload,
                };
                self.gated_snapshots.retain(|row| row.domain_id != domain_id);
                self.gated_snapshots.push(snapshot.clone());
                match self
                    .gated_revisions
                    .iter_mut()
                    .find(|(id, _)| *id == domain_id)
                {
                    Some((_, revision)) => *revision = new_revision,
                    None => self.gated_revisions.push((domain_id, new_revision)),
                }
                if domain_id == cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER {
                    self.replay.cyclopedia_tracker_delta = Some(
                        replay_capture::RawReplayDelta::from_wire(server_sequence, &delta),
                    );
                }
                Ok(SessionEvent::GatedSnapshotReplaced(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    snapshot,
                )))
            }
            103 => crate::cast_chat::apply(self, server_sequence, payload),
            15 => crate::analyser_transport::apply(self, server_sequence, payload),
            100 => crate::spell_catalog::apply(self, server_sequence, payload),
            player_trade::STATE_DOMAIN_PLAYER_TRADE => {
                self.apply_trade_delta(server_sequence, delta)
            }
            npc_service::STATE_DOMAIN_NPC_CONVERSATION
            | npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW => {
                if !self.is_selected(npc_service::CAPABILITY_NPC_SERVICE_V1) {
                    return Err(SessionError::UnselectedDomain { domain_id });
                }
                let revision = self
                    .gated_revisions
                    .iter()
                    .find(|(id, _)| *id == domain_id)
                    .map_or(0, |(_, revision)| *revision);
                check_delta(&delta, 1, revision)?;
                let event = if domain_id == npc_service::STATE_DOMAIN_NPC_CONVERSATION {
                    let value = npc_service::decode_npc_conversation(delta.payload)
                        .map_err(|_| SessionError::SessionUnusable)?;
                    SessionEvent::NpcConversation(applied(
                        server_sequence,
                        base_revision,
                        new_revision,
                        value,
                    ))
                } else {
                    let value = npc_service::decode_npc_trade_window_with_stock(
                        delta.payload,
                        self.is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1),
                        self.is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1),
                        self.is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_SALE_STOCK_V1),
                    )
                        .map_err(|_| SessionError::SessionUnusable)?;
                    SessionEvent::NpcTradeWindow(applied(
                        server_sequence,
                        base_revision,
                        new_revision,
                        value,
                    ))
                };
                match self
                    .gated_revisions
                    .iter_mut()
                    .find(|(id, _)| *id == domain_id)
                {
                    Some((_, revision)) => *revision = new_revision,
                    None => self.gated_revisions.push((domain_id, new_revision)),
                }
                Ok(event)
            }
            52 => crate::pvp_expert::apply(self, server_sequence, payload),
            18 => crate::world_light::apply(self, server_sequence, payload),
            22 => crate::weather::apply(self, server_sequence, payload),
            19 | 20 | 101 | oteryn_protocol_oteryn::presentation::STATE_DOMAIN_ITEM_EFFECTS => crate::presentation::apply(self, server_sequence, payload),
            14 => crate::container_tree::apply(self, server_sequence, delta),
            16 => crate::quest_log_transport::apply(self, server_sequence, delta),
            40 => crate::server_save_countdown::apply(self, server_sequence, payload),
            23 => crate::tutorial_notices::apply(self, server_sequence, payload),
            oteryn_protocol_oteryn::achievement_notices::STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES => {
                crate::achievement_notices_transport::apply(self, server_sequence, payload)
            }
            oteryn_protocol_oteryn::zones_nologout::STATE_DOMAIN_SERVER_MESSAGES => {
                crate::server_messages::apply(self, server_sequence, payload)
            }
            17 => crate::map_transport::apply(self, server_sequence, payload),
            oteryn_protocol_oteryn::appearance::STATE_DOMAIN_APPEARANCE => {
                self.appearance_delta(server_sequence, delta)
            }
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY if self.entities.is_some() => {
                check_delta(
                    &delta,
                    world_spatial_entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    self.spatial_revision,
                )?;
                let fields =
                    world_spatial_entities::EntityFields::selected(self.selected_capabilities());
                let (entities_delta, lights, sidecar) =
                    world_spatial_entities::decode_world_spatial_entities_delta_with_sidecar(
                        delta.payload,
                        fields,
                    )?;
                let (icons, capacity, emblems) = match sidecar {
                    Some(world_spatial_entities::DeltaSidecar::PartyIcons(icons)) => {
                        (Some(icons), None, None)
                    }
                    Some(world_spatial_entities::DeltaSidecar::InventoryCapacity(capacity)) => {
                        (None, Some(capacity), None)
                    }
                    Some(world_spatial_entities::DeltaSidecar::GuildEmblems(emblems)) => {
                        (None, None, Some(emblems))
                    }
                    None => (None, None, None),
                };
                if entities_delta.content_generation != self.world_spatial.content_generation {
                    return Err(SessionError::ContentGenerationMismatch { domain_id });
                }
                let next = match &self.entities {
                    Some(stored) => stored.after(&entities_delta, &lights)?,
                    None => {
                        return Err(SessionError::UnselectedDomain { domain_id });
                    }
                };
                appearance_state::validate_entities(self.appearance.as_ref(), Some(&next))?;
                let player = |entity: &world_spatial_entities::EntityRef| {
                    next.get(entity)
                        .is_some_and(|entity| entity.kind == EntityKind::Player)
                };
                if icons.as_ref().is_some_and(|icons| icons.iter().any(|icon| !player(&icon.entity)))
                    || emblems
                        .as_ref()
                        .is_some_and(|emblems| emblems.iter().any(|emblem| !player(&emblem.entity)))
                {
                    return Err(SessionError::Protocol(FoundationProtocolError::MalformedFrame));
                }
                self.entities = Some(next);
                self.world_spatial.actor_position = entities_delta.actor_position;
                self.spatial_revision = new_revision;
                replay_capture::retain_delta(&mut self.replay.world_deltas, server_sequence, &delta);
                if let Some(icons) = icons {
                    return Ok(SessionEvent::PartyIcons(applied(server_sequence, base_revision, new_revision, icons)));
                }
                if let Some(emblems) = emblems {
                    return Ok(SessionEvent::GuildEmblems(applied(
                        server_sequence,
                        base_revision,
                        new_revision,
                        emblems,
                    )));
                }
                if let Some(capacity) = capacity {
                    return Ok(SessionEvent::InventoryCapacity(applied(
                        server_sequence,
                        base_revision,
                        new_revision,
                        capacity,
                    )));
                }
                Ok(SessionEvent::WorldSpatialEntities(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    entities_delta,
                )))
            }
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                check_delta(
                    &delta,
                    world_spatial::DELTA_TYPE_WORLD_SPATIAL_V1,
                    self.spatial_revision,
                )?;
                let observation = world_spatial::decode_world_spatial(delta.payload)?;
                if observation.content_generation != self.world_spatial.content_generation {
                    return Err(SessionError::ContentGenerationMismatch { domain_id });
                }
                self.world_spatial = observation;
                self.spatial_revision = new_revision;
                Ok(SessionEvent::WorldSpatial(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    observation,
                )))
            }
            world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY => {
                check_delta(
                    &delta,
                    world_object::DELTA_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    self.overlay_revision,
                )?;
                let entry = world_object::decode_world_object_overlay_delta(delta.payload)?;
                if entry.revision != new_revision {
                    return Err(SessionError::OverlayEntryRevisionMismatch {
                        new_revision,
                        entry_revision: entry.revision,
                    });
                }
                if entry.content_generation != self.world_spatial.content_generation {
                    return Err(SessionError::ContentGenerationMismatch { domain_id });
                }
                match self
                    .world_object_overlay
                    .iter_mut()
                    .find(|existing| existing.placement == entry.placement)
                {
                    Some(existing) => *existing = entry.clone(),
                    None => self.world_object_overlay.push(entry.clone()),
                }
                self.overlay_revision = new_revision;
                Ok(SessionEvent::WorldObjectOverlay(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    entry,
                )))
            }
            actor_spell::STATE_DOMAIN_ACTOR_VITALS => {
                check_delta(
                    &delta,
                    actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                    self.vitals_revision,
                )?;
                let vitals = actor_spell::decode_actor_vitals_delta(
                    delta.payload,
                    self.is_selected(actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1),
                )?;
                self.actor_vitals = Some(vitals);
                self.vitals_revision = new_revision;
                Ok(SessionEvent::ActorVitals(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    vitals,
                )))
            }
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE if self.is_selected(CAPABILITY_ATTACK_V1) => {
                check_delta(
                    &delta,
                    attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
                    self.combat_revision,
                )?;
                let state = attack::decode_actor_combat_state(delta.payload)
                    .map_err(SessionError::Attack)?;
                self.combat_state = Some(state);
                self.combat_revision = new_revision;
                Ok(SessionEvent::ActorCombatState(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    state,
                )))
            }
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE => {
                Err(SessionError::UnselectedDomain { domain_id })
            }
            STATE_DOMAIN_CHAT if self.chat.is_some() => {
                // Both delta types are registered for domain 12; each is checked against the
                // one stored revision and decoded before anything is stored.
                let delta_type = delta.delta_type;
                check_delta(&delta, delta_type, self.chat_revision)?;
                let (mut line_extra, mut list_extension) = (None, None);
                let event = match delta_type {
                    chat::DELTA_TYPE_CHAT_LINE_V1 => {
                        match chat_extended::decode_line(delta.payload, &self.selected_capabilities)?
                        {
                            chat_extended::Decoded::Line { line, extra } => {
                                line_extra = Some(extra);
                                SessionEvent::ChatLine(applied(
                                    server_sequence,
                                    base_revision,
                                    new_revision,
                                    line,
                                ))
                            }
                            chat_extended::Decoded::Notice(notice) => {
                                SessionEvent::ChatNotice(applied(
                                    server_sequence,
                                    base_revision,
                                    new_revision,
                                    notice,
                                ))
                            }
                        }
                    }
                    oteryn_protocol_oteryn::native_map_cues::DELTA_TYPE_NATIVE_MAP_CHAT_LINE_V1 => {
                        if !crate::presentation::native_basis(self) {
                            return Err(SessionError::SessionUnusable);
                        }
                        let line = guild_chat::decode_native_line(delta.payload, &self.selected_capabilities)?;
                        SessionEvent::ChatLine(applied(server_sequence, base_revision, new_revision, line))
                    }
                    oteryn_protocol_oteryn::vip_presence::DELTA_TYPE_VIP_PRESENCE_V1 => {
                        use oteryn_protocol_oteryn::vip_presence as wire;
                        if !self.is_selected(wire::CAPABILITY_VIP_PRESENCE_V1) {
                            return Err(SessionError::CapabilityNotSelected {
                                capability: wire::CAPABILITY_VIP_PRESENCE_V1,
                            });
                        }
                        let batch = wire::decode(delta.payload)?;
                        self.vip_presence =
                            Some(vip_presence::VipPresenceStore::new(batch.clone()));
                        SessionEvent::VipPresence(applied(
                            server_sequence,
                            base_revision,
                            new_revision,
                            batch,
                        ))
                    }
                    player_typing::DELTA_TYPE_PLAYER_TYPING_V1 => {
                        if !self.is_selected(player_typing::CAPABILITY_PLAYER_TYPING_V1) {
                            return Err(SessionError::CapabilityNotSelected {
                                capability: player_typing::CAPABILITY_PLAYER_TYPING_V1,
                            });
                        }
                        SessionEvent::PlayerTyping(applied(
                            server_sequence,
                            base_revision,
                            new_revision,
                            player_typing::decode_update(delta.payload)?,
                        ))
                    }
                    chat::private_channel::DELTA_TYPE_CHAT_CHANNEL_LIST_V1 => {
                        let (list, extension) =
                            chat_extended::decode_list(delta.payload, &self.selected_capabilities)?;
                        list_extension = extension;
                        SessionEvent::ChatChannelList(applied(
                            server_sequence,
                            base_revision,
                            new_revision,
                            list,
                        ))
                    }
                    chat::DELTA_TYPE_CHAT_ROOMS_V1 => {
                        let rooms = chat::decode_chat_rooms(delta.payload)?;
                        guild_chat::check_rooms(rooms, &self.selected_capabilities)?;
                        SessionEvent::ChatRooms(applied(
                            server_sequence,
                            base_revision,
                            new_revision,
                            rooms,
                        ))
                    }
                    _ => {
                        return Err(SessionError::UnregisteredDeltaType {
                            domain_id,
                            delta_type,
                        });
                    }
                };
                if let Some(log) = self.chat.as_mut() {
                    match &event {
                        SessionEvent::ChatLine(line) => {
                            log.push(line.value.clone(), line_extra.take().unwrap_or_default())
                        }
                        SessionEvent::ChatNotice(notice) => log.push_notice(notice.value.clone()),
                        SessionEvent::ChatRooms(rooms) => log.rooms = rooms.value,
                        SessionEvent::ChatChannelList(list) => {
                            log.private_channels = Some(list.value.clone());
                            log.channel_extension = list_extension.take();
                        }
                        _ => {}
                    }
                }
                self.chat_revision = new_revision;
                Ok(event)
            }
            STATE_DOMAIN_CHAT => Err(SessionError::UnselectedDomain { domain_id }),
            STATE_DOMAIN_CHARACTER_INVENTORY if self.inventory.is_some() => {
                if delta.npc_purchase_attribution.is_some()
                    && !self.is_selected(npc_service::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1)
                {
                    return Err(SessionError::UnselectedDomain { domain_id });
                }
                check_delta(
                    &delta,
                    item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    self.inventory_revision,
                )?;
                let value = item_view::decode_character_inventory_with_appearances(
                    delta.payload,
                    self.is_selected(item_view::CAPABILITY_ITEM_EQUIP_DROP_V1),
                    self.is_selected(item_view::CAPABILITY_ITEM_APPEARANCE_V1),
                )
                .map_err(SessionError::ItemView)?;
                self.inventory_npc_purchase_ids.clear();
                if let Some(attribution) = delta.npc_purchase_attribution {
                    self.inventory_npc_purchase_ids.extend(attribution.command_ids());
                    let delivered = &mut self.delivered_npc_purchases;
                    delivered.extend_from_slice(&self.inventory_npc_purchase_ids);
                    let excess = delivered.len().saturating_sub(MAX_DELIVERED_NPC_PURCHASES);
                    delivered.drain(..excess);
                }
                self.inventory = Some(value.clone());
                self.inventory_revision = new_revision;
                Ok(SessionEvent::Inventory(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    value,
                )))
            }
            STATE_DOMAIN_OPEN_CONTAINER if self.open_container.is_some() => {
                check_delta(
                    &delta,
                    item_view::DELTA_TYPE_OPEN_CONTAINER_V1,
                    self.container_revision,
                )?;
                let value = item_view::decode_open_container_for(
                    delta.payload,
                    self.is_selected(item_view::CAPABILITY_ITEM_APPEARANCE_V1),
                    self.is_selected(item_view::CAPABILITY_CORPSE_CONTAINER_48_V1),
                )
                .map_err(SessionError::ItemView)?;
                self.open_container = Some(value.clone());
                self.container_revision = new_revision;
                Ok(SessionEvent::OpenContainer(applied(
                    server_sequence,
                    base_revision,
                    new_revision,
                    value,
                )))
            }
            _ => Err(match capability_of_domain(domain_id) {
                Some(capability) if !self.is_selected(capability) => {
                    SessionError::UnselectedDomain { domain_id }
                }
                _ => SessionError::UnsupportedPushedDomain { domain_id },
            }),
        }
    }
}
