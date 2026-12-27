//! Character admission owners run while the authenticated source is still a
//! real active Channel session. No temporary Channel position is published.
use super::super::super::house_query::host::{AdmissionRefusal, AdmittedSession};
use super::super::super::house_query::host::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::character_last_position::ScopedLastPosition;
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::admission::source::{HouseSourceViews};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn select_house_source(
        &self,
        source: AdmittedSession,
        request: &FreshAdmissionCommitRequestV1,
    ) -> Result<Option<ScopedLastPosition>, AdmissionRefusal> {
        self.house().select_house_source(source, request).await
    }

    /// The source participants of a saved House that takes the Character back.
    pub(super) async fn prepare_house_source(
        &self,
        source: AdmittedSession,
    ) -> Result<HouseSourceViews, AdmissionRefusal> {
        use AdmissionRefusal::Unavailable;
        let budget = AdmissionRetryBudget::for_root(&source.game_session_id, self.root);
        let item = source.item_fence.ok_or(Unavailable)?;
        // Match the ordinary admission ordering. These session/account hooks
        // use the real source identity, before the later House handoff retires it.
        let account = source.controller.ok_or(Unavailable)?.account_id;
        self.admit_premium(account, source.game_session_id);
        self.admit_promotion(source.game_session_id, Some(item))
            .await?;
        self.refresh_login_titles(item.character_id, Some(item))
            .await;
        self.bind_house_source_progression(&source, &budget).await?;
        budget
            .retry_unavailable(async || {
                current_source(self, &source).await?;
                let fence = self
                    .current_quest_fence(source.game_session_id)
                    .await
                    .map_err(|_| Unavailable)?
                    .ok_or(Unavailable)?;
                self.root
                    .character_hazard(self.character, self.holder, fence, None)
                    .await
                    .map_err(|_| Unavailable)?
                    .map(|(_, selected, _)| selected)
                    .ok_or(Unavailable)
            })
            .await?;
        if !budget
            .retry_until(async || self.settle_channel_source_training(item).await)
            .await
        {
            return Err(Unavailable);
        }
        budget
            .retry_unavailable(async || {
                current_source(self, &source).await?;
                self.prepare_admission_prey(source, None)
                    .await
                    .map_err(|_| Unavailable)
            })
            .await?;
        self.finish_house_source_quests(&source, &budget).await?;
        budget
            .retry_unavailable(async || current_source(self, &source).await)
            .await?;
        Ok(HouseSourceViews { source })
    }

    pub(super) async fn install_house_source_views(
        &self,
        admitted: &AdmittedSession,
        prepared: HouseSourceViews,
    ) -> Result<(), AdmissionRefusal> {
        self.house()
            .install_house_source_views(admitted, prepared)
            .await
    }

    pub(in crate::gameplay_transport) async fn restore_house_admission_views(
        &self,
        admitted: &AdmittedSession,
        retired_source: Option<crate::foundation::GameSessionId>,
    ) -> Result<(), AdmissionRefusal> {
        self.house()
            .restore_house_admission_views(admitted, retired_source)
            .await
    }
}

async fn current_source(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    source: &AdmittedSession,
) -> Result<(), AdmissionRefusal> {
    oteryn_gameplay_dispatch_house::gameplay_transport::house_transfer::admission::source::current_source(&owner.house(), source).await
}
