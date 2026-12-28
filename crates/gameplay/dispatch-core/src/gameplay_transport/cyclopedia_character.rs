//! Core part of `gameplay_transport::cyclopedia_character`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod gallery;
pub mod holdings;

use super::connection::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::cyclopedia_character as wire;
use wire::achievements::Completion;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn cyclopedia_achievement_page(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        target: Option<[u8; 16]>,
        page: u8,
        completion: Option<Completion>,
    ) -> Result<Vec<u8>, ()> {
        let target = match target {
            Some(bytes) => crate::domain::CharacterId::from_bytes(bytes).map_err(|_| ())?,
            None => fence.character_id,
        };
        let (name, facts) = self
            .root
            .read_cyclopedia_achievement_facts(
                self.character,
                self.holder,
                fence,
                target,
                completion.is_some(),
            )
            .await
            .map_err(|_| ())?;
        let page = self
            .achievements
            .achievement_page(
                &facts,
                u32::from(page),
                completion.unwrap_or(Completion::Completed),
            )
            .map_err(|_| ())?;
        wire::achievements::AchievementPage {
            character: *target.as_bytes(),
            name,
            page,
        }
        .encode()
        .map_err(|_| ())
    }
}
