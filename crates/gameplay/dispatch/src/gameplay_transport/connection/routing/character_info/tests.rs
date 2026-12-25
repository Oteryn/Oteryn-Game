use super::*;
use crate::foundation::AuthenticatedTransportRefV1;
use crate::gameplay_transport::{
    AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity,
    character_info::CharacterInfoReply, connection::ControllerBinding,
};
use oteryn_protocol_oteryn::character_info::{COMMAND_TYPE_CHARACTER_INFO, CharacterInfoOperation};

struct Authority;

impl FreshAdmissionAuthority for Authority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn character_info(
        &self,
        _: AdmittedSession,
        operation: CharacterInfoOperation,
    ) -> CharacterInfoReply {
        match operation {
            CharacterInfoOperation::Unlock(title) | CharacterInfoOperation::Select(Some(title)) => {
                assert_eq!(title.name(), "Cleansing Conqueror");
                assert_eq!(title.name_for(true), "Cleansing Conqueress");
                CharacterInfoReply::Payload(vec![title.id()])
            }
            _ => CharacterInfoReply::Rejected,
        }
    }
}

#[test]
fn cleansing_conqueror_routes_unlock_and_selection() -> Result<(), Box<dyn std::error::Error>> {
    let (runtime, actor, session) =
        crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
    let admitted = AdmittedSession {
        game_session_id: session,
        world_id: runtime.binding().world_id(),
        channel_id: runtime.binding().channel_id().ok_or("channel")?,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: AuthenticatedTransportRefV1::decode(&[0x5a; 16])?,
            account_id: [0x5a; 16],
        }),
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(async {
            // The next stable Oteryn catalogue id after Big Boss.
            let title = 96;
            for tag in [2, 3] {
                let command = ClientCommandView {
                    command_id: 1,
                    command_type: COMMAND_TYPE_CHARACTER_INFO,
                    payload: &[tag, title],
                };
                let Dispatch::CharacterInfo(reply) = route(&Authority, &admitted, command).await
                else {
                    return Err("expected character info dispatch".into());
                };
                assert_eq!(reply, CharacterInfoReply::Payload(vec![title]));
            }
            Ok(())
        })
}
