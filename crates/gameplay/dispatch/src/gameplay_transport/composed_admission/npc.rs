use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn open_snapshot_chat(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        chat: bool,
        npc: bool,
    ) -> Result<oteryn_protocol_oteryn::chat::ChatRoomSet, AdmissionRefusal> {
        let report = |stage: &'static str| {
            crate::gameplay_transport::operator_event(&format!("event=join_chat_refused stage={stage}"));
        };
        let session = admitted.game_session_id;
        let (speaker, sex) = if self.states.chat.knows(session) {
            let sex = if npc {
                self.npc_speaker_sex(session).await
            } else {
                None
            };
            (None, sex)
        } else {
            let retry = AdmissionRetryBudget::for_foreground_command(self.root)
                .map_err(|_| {
                    report("foreground_demand");
                    AdmissionRefusal::Unavailable
                })?;
            let (facts, limiter) = Box::pin(self.chat_admission_details_observed(session, &retry))
                .await
                .map_err(|(reason, cause)| {
                    let stage = match reason {
                        AdmissionRefusal::Rejected => "speaker_rejected",
                        AdmissionRefusal::Unavailable => "speaker_unavailable",
                        _ => "speaker_other",
                    };
                    let deadline_elapsed = crate::durability::holder_deadline()
                        .is_some_and(|deadline| tokio::time::Instant::now() >= deadline);
                    crate::gameplay_transport::operator_event(&format!(
                        "event=join_chat_refused stage={stage} cause={cause} holder_deadline_elapsed={deadline_elapsed}"
                    ));
                    AdmissionRefusal::Unavailable
                })?;
            let sex = if npc { facts.sex } else { None };
            (
                Some((
                    facts.name.as_str().to_owned(),
                    *facts.character.as_bytes(),
                    facts.level,
                    limiter,
                )),
                sex,
            )
        };
        // Keep the generation owner through every synchronous mutation. Recovery
        // publishes its successor generation under this same lock.
        let _transport = self
            .await_current_join_transport(actor, admitted)
            .await
            .ok_or_else(|| {
                report("transport");
                AdmissionRefusal::Rejected
            })?;
        if !self.states.chat.knows(session) {
            let (name, character, level, limiter) = speaker.ok_or_else(|| {
                report("speaker_missing");
                AdmissionRefusal::Unavailable
            })?;
            self.states
                .chat
                .admit_limiter(session, &name, Some(character), limiter);
            self.states.chat.admit_level(session, level);
        }
        if chat {
            self.states.chat.refresh(session);
        }
        if npc {
            self.reset_npc_session(session, sex);
        }
        Ok(self.states.chat.show_rooms(session))
    }

    pub(in crate::gameplay_transport) async fn open_npc_session(&self, session: GameSessionId) {
        // A client without chat still has a conversation state, held with the chat session.
        if !self.states.chat.knows(session) {
            self.chat_open(session).await;
        }
        let sex = self.npc_speaker_sex(session).await;
        self.reset_npc_session(session, sex);
    }

    async fn npc_speaker_sex(
        &self,
        session: GameSessionId,
    ) -> Option<crate::domain::appearance::Sex> {
        let fence = self
            .root
            .observe_current_gameplay_fence(self.character, session, true)
            .await
            .ok()??;
        self.root
            .read_character_sex(self.character, fence.character_id)
            .await
            .ok()
    }

    fn reset_npc_session(
        &self,
        session: GameSessionId,
        sex: Option<crate::domain::appearance::Sex>,
    ) {
        if let Some(sex) = sex {
            self.states.chat.set_female_npc_speaker(
                session,
                matches!(sex, crate::domain::appearance::Sex::Female),
            );
        }
        self.states.npc_conversations.cancel_bank(session);
        self.states.chat.set_npc_service(session);
    }
}
