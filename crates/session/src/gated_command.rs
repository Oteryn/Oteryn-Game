//! Optional capability command exchange through the existing command sequencing owner.
use super::*;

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
            self.legacy_result_gate(command_type)?;
        }
        // A refusal detail must use the carrier this session negotiated; otherwise the reply is
        // malformed and no panel may act on it.
        if result.status == CommandStatus::Rejected {
            let detail = oteryn_protocol_oteryn::refusal_detail::check_negotiated_refusal_detail(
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
        use property_services::house;
        if command_type == house::COMMAND_TYPE_HOUSE_QUERY
            && house::decode_house_query(payload).is_ok_and(|query| query.acl.is_some())
        {
            let valid = match result.status {
                CommandStatus::DuplicateReplay if result.payload.is_empty() => true,
                CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                    house::decode_house_acl_reply(
                        &result.payload,
                        self.is_selected(house::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1),
                    )
                    .is_ok()
                }
                CommandStatus::Rejected | CommandStatus::DuplicateOutcomeExpired => {
                    result.payload.is_empty()
                }
            };
            if !valid {
                return self.poison_on_error(Err(SessionError::SessionUnusable));
            }
        }
        if house {
            let handoff = self.house_handoff(payload, &result).await;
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
    fn publish_parameter_spell_result(
        &mut self,
        reply: &GatedCommandResult,
    ) -> Result<(), SessionError> {
        use actor_spell_v2::ParameterSpellCastResult;

        let result = if reply.status == CommandStatus::Rejected && reply.payload.is_empty() {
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
