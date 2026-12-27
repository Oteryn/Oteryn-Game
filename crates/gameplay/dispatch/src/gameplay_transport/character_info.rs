//! CHARACTER-INFO-1 transport seam. Native owners resolve identity and facts.
use oteryn_protocol_oteryn::character_info::CharacterInfoOperation;
#[cfg(test)]
use oteryn_protocol_oteryn::character_info::CharacterTitle;

use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::character_info::unix_now_ms;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::character_info::offered;

macro_rules! authority_methods {
    () => {
        fn character_info_available(&self) -> bool {
            false
        }
        fn character_info(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _operation: oteryn_protocol_oteryn::character_info::CharacterInfoOperation,
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::character_info::CharacterInfoReply,
        > {
            async { $crate::gameplay_transport::character_info::CharacterInfoReply::Rejected }
        }
    };
}
pub(super) use authority_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_login_titles(
        &self,
        character: crate::domain::CharacterId,
        item_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) {
        self.progression()
            .refresh_login_titles(character, item_fence)
            .await;
    }

    pub(super) async fn refresh_marked_titles(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) {
        self.progression()
            .refresh_marked_titles(actor, session)
            .await;
    }

    pub(super) async fn retry_house_login_awards(&self, admitted: AdmittedSession) {
        self.progression().retry_house_login_awards(admitted).await;
    }

    pub(super) async fn character_info_command(
        &self,
        admitted: AdmittedSession,
        operation: CharacterInfoOperation,
    ) -> CharacterInfoReply {
        self.progression()
            .character_info_command(admitted, operation)
            .await
    }
}

macro_rules! composed_methods {
    () => {
        fn character_info_available(&self) -> bool {
            true
        }
        async fn character_info(
            &self,
            admitted: connection::AdmittedSession,
            operation: oteryn_protocol_oteryn::character_info::CharacterInfoOperation,
        ) -> character_info::CharacterInfoReply {
            self.character_info_command(admitted, operation).await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::character_info::{CharacterInfoReply, DecodeError, decode};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn every_operation_fits_registered_limit() -> Result<(), Box<dyn std::error::Error>> {
        let registry: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../docs/contracts/protocol-oteryn/v1/registry/command_types/0113-character-info.json"
        )))?;
        let maximum = registry["max_payload_bytes"]
            .as_u64()
            .ok_or("registered payload limit")? as usize;
        let mut visible = vec![1];
        visible.extend_from_slice(&[1; 16]);
        visible.extend_from_slice(&[0, 0, 50]);
        let mut look = vec![4];
        look.extend_from_slice(&[1; 16]);
        for payload in [
            vec![5],
            vec![0, 0, 0, 50],
            visible,
            vec![2, 1],
            vec![3, 0],
            vec![3, 4],
            look,
        ] {
            let operation = decode(&payload).map_err(|_| "invalid operation fixture")?;
            let encoded = oteryn_protocol_oteryn::encode_client_command(
                1,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: 1,
                    command_type:
                        oteryn_protocol_oteryn::character_info::COMMAND_TYPE_CHARACTER_INFO,
                    payload: &payload,
                },
            )?;
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&encoded)?;
            let command = envelope.client_command(1)?;
            assert_eq!(
                u64::from(command.command_type),
                registry["id"].as_u64().ok_or("command id")?
            );
            assert!(command.payload.len() <= maximum, "{payload:?}");
            assert_eq!(decode(command.payload), Ok(operation));
        }
        assert_eq!(maximum, 20);
        Ok(())
    }
    #[test]
    fn bounds_pages() {
        assert!(decode(&[0, 0, 0, 0]).is_err());
        assert!(decode(&[0, 0, 0, 51]).is_err());
    }
    #[test]
    fn selection_clear() {
        assert_eq!(decode(&[3, 0]), Ok(CharacterInfoOperation::Select(None)));
    }
    /// PAR-P12: the Global-named titles keep their registered wire ids.
    #[test]
    fn p12_global_titles_keep_wire_ids() {
        for (raw, title) in [
            (1, CharacterTitle::AdeptArmorer),
            (2, CharacterTitle::AdeptEnhancer),
            (3, CharacterTitle::Globetrotter),
            (4, CharacterTitle::ReigningDromeChampion),
            // Monk pilgrimage reward: Crystal data-global/npc/enpa_deia_pema.lua.
            (5, CharacterTitle::PensiveWanderer),
        ] {
            assert_eq!(decode(&[2, raw]), Ok(CharacterInfoOperation::Unlock(title)));
            assert_eq!(
                decode(&[3, raw]),
                Ok(CharacterInfoOperation::Select(Some(title)))
            );
        }
        assert_eq!(decode(&[2, 0]), Err(DecodeError));
        // P12a appends titles after 43; the next value outside the catalogue remains invalid.
        let unknown = oteryn_protocol_oteryn::character_info::TITLE_COUNT as u8 + 1;
        assert_eq!(decode(&[2, unknown]), Err(DecodeError));
        assert_eq!(decode(&[3, unknown]), Err(DecodeError));
    }
}
