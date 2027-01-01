//! Optional capability command exchange through the existing command sequencing owner.
use super::*;
use oteryn_protocol_oteryn::{depot_search, guild, guild_bank, guild_war, house, house_move_out};

#[path = "features/0011-world-interaction/protocol.rs"]
pub mod world_context;

#[path = "features/0064-target-move/protocol.rs"]
mod target_move;

#[path = "gated_result.rs"]
mod gated_result;

impl<S: SessionStream> Session<S> {
    /// Whether a subsequent command exchange may still use this session.
    pub fn is_usable(&self) -> bool {
        !self.unusable
    }

    /// `gated_command` that also returns the original server `CommandResult` envelope.
    pub async fn gated_command_with_frame(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<(GatedCommandResult, Vec<u8>), SessionError> {
        self.capture_command_result();
        let result = self.gated_command(capability, command_type, payload).await;
        let frame = self.take_command_result_capture();
        let result = result?;
        Ok((result, frame.ok_or(SessionError::SessionUnusable)?))
    }

    /// Sends a command type owned by `capability` and returns its raw `CommandResult`. Refused
    /// before anything is sent when the capability is not selected or does not own the type.
    /// Highscores queries report correlated operation-terminal refusals as `CommandRefused`.
    pub async fn gated_command(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
    ) -> Result<GatedCommandResult, SessionError> {
        self.gated_command_if(
            capability,
            command_type,
            payload,
            None::<fn() -> Option<()>>,
        )
        .await
    }

    /// Checks a caller-owned fence when the transport starts writing. The acquired guard
    /// orders the first byte with retirement and is released before waiting for any I/O.
    pub async fn gated_command_if<G>(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
        acquire: Option<impl Fn() -> Option<G>>,
    ) -> Result<GatedCommandResult, SessionError> {
        self.gated_command_with_progress(capability, command_type, payload, acquire, None)
            .await
    }

    /// Delivers the definitive result of a registered attempt even if Logout activates on wire.
    pub async fn gated_exchange_if<G>(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
        acquire: Option<impl Fn() -> Option<G>>,
        progress: &ExchangeProgress,
    ) -> Result<GatedCommandResult, SessionError> {
        self.gated_command_with_progress(capability, command_type, payload, acquire, Some(progress))
            .await
    }

    async fn gated_command_with_progress<G>(
        &mut self,
        capability: u32,
        command_type: u32,
        payload: &[u8],
        acquire: Option<impl Fn() -> Option<G>>,
        progress: Option<&ExchangeProgress>,
    ) -> Result<GatedCommandResult, SessionError> {
        self.ensure_usable()?;
        let parameter_cast = capability == actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2
            && command_type == actor_spell_v2::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2;
        let owned = parameter_cast
            || gated_routes()
                .any(|(id, commands, _)| id == capability && commands.contains(&command_type));
        let owned = owned
            || (capability_support::cyclopedia_raid_warning_query(
                capability,
                command_type,
                payload,
            ) && self
                .is_selected(property_services::cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1));
        if !owned || !self.is_selected(capability) {
            return Err(SessionError::CapabilityNotSelected { capability });
        }
        if command_type == forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN
            && !self.is_selected(item_forge::CAPABILITY_ITEM_FORGE_V1)
        {
            return Err(SessionError::CapabilityNotSelected {
                capability: item_forge::CAPABILITY_ITEM_FORGE_V1,
            });
        }
        let legacy = progress.is_none() && self.legacy_logout_results;
        let house = command_type == property_services::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER;
        // Raid subscribe and notice ack control the capability 92 server-message stream.
        if capability == oteryn_protocol_oteryn::raid_schedule::CAPABILITY_RAID_SCHEDULE_V1
            && matches!(
                command_type,
                oteryn_protocol_oteryn::raid_schedule::COMMAND_TYPE_RAID_SUBSCRIBE
                    | oteryn_protocol_oteryn::raid_schedule::COMMAND_TYPE_RAID_NOTICE_ACK
            )
            && !self
                .is_selected(oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1)
        {
            return Err(SessionError::CapabilityNotSelected {
                capability: oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
            });
        }
        let outcome = self
            .send_and_read_result_if(command_type, payload, acquire, progress)
            .await;
        let Some(result) = self.poison_on_error(outcome)? else {
            return Ok(GatedCommandResult {
                command_id: 0,
                status: CommandStatus::Rejected,
                server_sequence: 0,
                payload: Vec::new(),
            });
        };
        if legacy && !house {
            self.legacy_result_gate()?;
        }
        // Foundation's generic busy refusal precedes every typed result contract: the server
        // applied no effect, so no typed validator or projection reads its body. Typed adapters
        // read only an empty Rejected body as the plain refusal, so the body is dropped except
        // for the commands whose client handler or qualification loop reads the busy body itself.
        if result.is_busy() && !house {
            use oteryn_protocol_oteryn::{boss_encounter, cyclopedia, daily_boost, party_skull};
            let busy_aware = matches!(
                command_type,
                boss_encounter::COMMAND_TYPE_BOSS_DEFEATED
                    | boss_encounter::COMMAND_TYPE_BOSS_LEVER
                    | boss_encounter::COMMAND_TYPE_BOSS_TIMEOUT
                    | daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
                    | party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY
                    | cyclopedia::COMMAND_TYPE_SUBAREA_QUERY
            );
            let result = GatedCommandResult {
                command_id: result.command_id,
                status: result.status,
                server_sequence: result.server_sequence,
                payload: if busy_aware {
                    result.payload
                } else {
                    Vec::new()
                },
            };
            if parameter_cast {
                let outcome = self.publish_parameter_spell_result(&result);
                self.poison_on_error(outcome)?;
            }
            return Ok(result);
        }
        // A refusal detail must use the carrier this session negotiated; otherwise the reply is
        // malformed and no panel may act on it.
        if result.status == CommandStatus::Rejected {
            let detail = gated_result::refusal_detail(
                command_type,
                &result.payload,
                self.selected_capabilities(),
            )
            .map_err(|_| SessionError::SessionUnusable);
            self.poison_on_error(detail)?;
        }
        if !gated_result::conforms(
            command_type,
            result.status,
            &result.payload,
            self.selected_capabilities(),
        ) {
            return self.poison_on_error(Err(SessionError::SessionUnusable));
        }
        if result.status == CommandStatus::Rejected
            && result.error_code != 0
            && matches!(
                command_type,
                highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1 | highscores_catalogue::COMMAND_QUERY
            )
        {
            // An operation-terminal refusal has no typed result body.
            if !result.payload.is_empty() {
                return self.poison_on_error(Err(SessionError::SessionUnusable));
            }
            return Err(SessionError::CommandRefused {
                code: result.error_code,
            });
        }
        let result = GatedCommandResult {
            command_id: result.command_id,
            status: result.status,
            server_sequence: result.server_sequence,
            payload: result.payload,
        };
        self.poison_on_error(appearance_state::validate_result(command_type, &result))?;
        let validation = self.validate_native_reply(command_type, &result);
        self.poison_on_error(validation)?;
        if command_type == house::COMMAND_TYPE_HOUSE_QUERY
            && let Ok(query) = house::decode_house_query(payload)
            && query.acl.is_some()
        {
            let valid = match result.status {
                CommandStatus::DuplicateReplay if result.payload.is_empty() => true,
                CommandStatus::Accepted | CommandStatus::DuplicateReplay => valid_house_acl_reply(
                    &result.payload,
                    query.acl_rules,
                    self.is_selected(house::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1),
                ),
                CommandStatus::Rejected | CommandStatus::DuplicateOutcomeExpired => {
                    result.payload.is_empty()
                }
            };
            if !valid {
                return self.poison_on_error(Err(SessionError::SessionUnusable));
            }
        }
        if house {
            let handoff = self.house_handoff(payload, &result, progress).await;
            self.poison_on_error(handoff)?;
            if legacy && self.logout_gate.is_closed() {
                return Err(
                    if matches!(
                        result.status,
                        CommandStatus::Accepted | CommandStatus::DuplicateReplay
                    ) {
                        SessionError::ScopeChanged
                    } else {
                        SessionError::LogoutInterrupted { sent: true }
                    },
                );
            }
        }
        if parameter_cast {
            let outcome = self.publish_parameter_spell_result(&result);
            self.poison_on_error(outcome)?;
        }
        if capability == cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1
            && result.status == CommandStatus::Accepted
            && !payload.is_empty()
            && let Some(tracker) = cyclopedia_tracker::decode_snapshot(&result.payload)
            && tracker.boss == (command_type == cyclopedia_tracker::COMMAND_TYPE_BOSSTIARY_TRACKER)
            && let Some(domain) = self.gated_snapshots.iter_mut().find(|snapshot| {
                snapshot.domain_id == cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER
            })
            && let Some((bestiary, bosstiary)) =
                cyclopedia_tracker::decode_domain_snapshot(&domain.payload)
        {
            // The reply refreshes one tracker. Only server deltas advance the domain revision.
            let refreshed = if tracker.boss {
                cyclopedia_tracker::encode_domain_snapshot(&bestiary, &tracker)
            } else {
                cyclopedia_tracker::encode_domain_snapshot(&tracker, &bosstiary)
            };
            if let Some(refreshed) = refreshed {
                domain.payload = refreshed;
            }
        }
        Ok(result)
    }
    fn validate_native_reply(
        &self,
        command_type: u32,
        result: &GatedCommandResult,
    ) -> Result<(), SessionError> {
        let payload = &result.payload;
        if result.status == CommandStatus::Rejected && payload.is_empty() {
            return Ok(());
        }
        let malformed = || SessionError::from(FoundationProtocolError::MalformedEnvelope);
        let command_refusal_selected =
            refusal_detail::command_refusal_detail_selected(self.selected_capabilities());
        let valid = match command_type {
            house::COMMAND_TYPE_HOUSE_INTENT | house::COMMAND_TYPE_HOUSE_GUILD_ACL => {
                let (body, detail) = refusal_detail::split_command_refusal_detail(payload)
                    .map_err(SessionError::ItemView)?;
                detail.is_none()
                    || (command_refusal_selected
                        && result.status == CommandStatus::Accepted
                        && body == house::encode_house_result(house::HouseDisposition::Rejected, 0))
            }
            house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT
            | house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
            | house::COMMAND_TYPE_GUILDHALL_LEADERSHIP
                if result.status == CommandStatus::Rejected =>
            {
                command_refusal_selected
                    && matches!(
                        refusal_detail::split_command_refusal_detail(payload),
                        Ok(([], Some(_)))
                    )
            }
            house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT
            | house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY => {
                house_move_out::decode_house_move_out_reply(payload).is_ok()
            }
            house::COMMAND_TYPE_GUILDHALL_LEADERSHIP => {
                guild::decode_guild_intent_result(payload).is_ok()
            }
            guild_bank::COMMAND_TYPE_GUILD_BANK_INTENT
            | guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY => {
                let reply =
                    guild_bank::decode_guild_bank_reply(payload).map_err(|_| malformed())?;
                self.is_selected(guild_bank::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1)
                    || reply.entries.iter().all(|entry| {
                        matches!(entry.source, guild_bank::GuildBankEntrySource::Actor(_))
                    })
            }
            guild_war::COMMAND_TYPE_GUILD_WAR_INTENT => {
                let reply = guild_war::decode_guild_war_result(payload).map_err(|_| malformed())?;
                reply.stakes.is_none()
                    || self.is_selected(guild_war::CAPABILITY_GUILD_WAR_STAKES_V1)
            }
            depot_search::COMMAND_TYPE_DEPOT_SEARCH => {
                let reply = depot_search::decode_reply(payload).map_err(|_| malformed())?;
                self.is_selected(depot_search::CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1)
                    || reply
                        .results
                        .iter()
                        .all(|row| row.locations.is_empty() && !row.locations_truncated)
            }
            _ => true,
        };
        valid.then_some(()).ok_or_else(malformed)
    }

    fn publish_parameter_spell_result(
        &mut self,
        reply: &GatedCommandResult,
    ) -> Result<(), SessionError> {
        use actor_spell_v2::ParameterSpellCastResult;

        let result = if reply.status == CommandStatus::Rejected
            && (reply.payload.is_empty()
                || reply.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL)
        {
            ParameterSpellCastResult {
                disposition: SpellCastDisposition::Rejected,
                feedback: None,
                editor: None,
            }
        } else {
            actor_spell_v2::decode_parameter_spell_cast_result(&reply.payload)?
        };
        check_status_pairing(
            reply.command_id,
            reply.status,
            result.disposition == SpellCastDisposition::Rejected,
        )?;
        self.queue_event(SessionEvent::ParameterSpellCast {
            result,
            position: self.world_spatial().actor_position,
        })
    }
}

impl<S: SessionStream> Session<S> {
    /// Capture before submitting a sale or bed answer. Keep the key across re-admission.
    pub fn next_command_receipt_key(
        &self,
    ) -> Result<oteryn_protocol_oteryn::command_receipt::ReceiptKey, SessionError> {
        self.ensure_usable()?;
        let original_command_id = std::num::NonZeroU64::new(self.next_command_id)
            .filter(|id| id.get() < u64::MAX)
            .ok_or(SessionError::CommandIdExhausted)?;
        Ok(oteryn_protocol_oteryn::command_receipt::ReceiptKey {
            original_session: self.join_snapshot.game_session_id,
            original_command_id,
        })
    }

    /// Read a committed sell-all by its original command key.
    pub async fn npc_shop_receipt(
        &mut self,
        key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
    ) -> Result<Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply>, SessionError> {
        use oteryn_protocol_oteryn::npc_shop as wire;

        self.command_receipt(
            wire::CAPABILITY_NPC_SHOP_RECEIPT_V1,
            wire::CAPABILITY_NPC_SHOP_V1,
            wire::COMMAND_TYPE_NPC_SHOP,
            &wire::encode_receipt_query(key),
            wire::ReceiptReply::decode,
        )
        .await
    }

    /// Read historical sleep evidence without touching the current modal.
    pub async fn bed_sleep_receipt(
        &mut self,
        key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
    ) -> Result<Option<oteryn_protocol_oteryn::server_modal::BedReceiptReply>, SessionError> {
        use oteryn_protocol_oteryn::server_modal as wire;

        self.command_receipt(
            wire::CAPABILITY_BED_RECEIPT_V1,
            wire::CAPABILITY_SERVER_MODAL_V1,
            wire::COMMAND_TYPE_SERVER_MODAL_QUERY,
            &wire::encode_bed_receipt_query(key),
            wire::BedReceiptReply::decode,
        )
        .await
    }

    async fn command_receipt<T>(
        &mut self,
        extension: u32,
        parent: u32,
        kind: u32,
        payload: &[u8],
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Option<T>, SessionError> {
        if !self.is_selected(extension) {
            return Err(SessionError::CapabilityNotSelected {
                capability: extension,
            });
        }
        let result = self.gated_command(parent, kind, payload).await?;
        if result.status == CommandStatus::Rejected {
            return Ok(None);
        }
        self.poison_on_error(
            decode(&result.payload)
                .map(Some)
                .ok_or_else(|| FoundationProtocolError::MalformedEnvelope.into()),
        )
    }
}

fn valid_house_acl_reply(
    body: &[u8],
    rules_requested: bool,
    guild_snapshot_selected: bool,
) -> bool {
    if rules_requested {
        (guild_snapshot_selected && house::decode_house_acl_rules_snapshot(body).is_ok())
            || matches!(house::decode_house_acl_reply(body, false), Ok(None))
    } else {
        house::decode_house_acl_reply(body, guild_snapshot_selected).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn house_acl_rules_reply_requires_request_and_capability() -> Result<(), String> {
        let snapshot = house::HouseAclSnapshot {
            member_names: Vec::new(),
            revision: 7,
            members: vec![],
            guild_selectors: None,
        };
        let rules = house::HouseAclRules {
            lines: vec!["!House Member".into(), "House *".into()],
            ordered: true,
        };
        let body = house::encode_house_acl_rules_snapshot(&snapshot, &rules)
            .map_err(|error| format!("{error:?}"))?;
        assert!(valid_house_acl_reply(&body, true, true));
        assert!(!valid_house_acl_reply(&body, false, true));
        assert!(!valid_house_acl_reply(&body, true, false));
        let legacy =
            house::encode_house_acl_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
        assert!(valid_house_acl_reply(&legacy, false, false));
        assert!(!valid_house_acl_reply(&legacy, true, true));
        let refused = house::encode_house_result(house::HouseDisposition::Rejected, 0);
        assert!(valid_house_acl_reply(&refused, true, true));
        Ok(())
    }
}
