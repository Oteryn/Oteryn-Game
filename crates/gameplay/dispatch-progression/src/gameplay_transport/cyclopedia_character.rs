//! Part of `gameplay_transport::cyclopedia_character`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::DurabilityError;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession,
};
use oteryn_protocol_oteryn::cyclopedia_character as wire;
use oteryn_protocol_oteryn::cyclopedia_character::achievements::{
    CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
    COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
};

/// A read stopped by a busy holder is asked again by the command loop instead of being refused.
#[track_caller]
fn unread(error: CharacterAuthorityError) {
    if let CharacterAuthorityError::Unavailable(error) = error {
        oteryn_gameplay_dispatch_core::gameplay_transport::flag_unread(error);
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static GENERAL_STATS_CHECKOUT_PROBE: std::cell::Cell<Option<std::sync::Arc<oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::HolderCheckoutProbe>>>;
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn cyclopedia_character_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> Result<Vec<u8>, ()> {
        let Some(fence) = admitted.item_fence else {
            return Err(());
        };
        if admitted.controller.is_none()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1)
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Err(());
        }
        let badge_now = || crate::gameplay_transport::character_info::badge_now_ms().ok_or(());
        match command_type {
            wire::COMMAND_TYPE_CYCLOPEDIA_BADGES => {
                if payload.first() == Some(&wire::badge_visibility::PREFIX) {
                    let request =
                        wire::badge_visibility::Request::decode(payload).map_err(|_| ())?;
                    self.root
                        .refresh_account_badges(self.character, self.holder, fence, badge_now()?)
                        .await
                        .map_err(|_| ())?;
                    return self
                        .root
                        .account_badge_visibility(
                            self.character,
                            self.holder,
                            fence,
                            command_id,
                            request,
                        )
                        .await
                        .map_err(|_| ())?
                        .encode()
                        .map_err(|_| ());
                }
                wire::decode_badges_request(payload).map_err(|_| ())?;
                let badges = self
                    .root
                    .refresh_account_badges(self.character, self.holder, fence, badge_now()?)
                    .await
                    .map_err(|_| ())?;
                wire::encode_badges(&badges).map_err(|_| ())
            }
            wire::blessings_dialog::COMMAND_TYPE_BLESSINGS_HOLDINGS => {
                if !payload.is_empty()
                    || !admitted
                        .continuity
                        .selected_capabilities
                        .contains(wire::blessings_dialog::CAPABILITY_BLESSINGS_DIALOG_V1)
                    || !admitted.continuity.selected_capabilities.contains(
                        oteryn_protocol_oteryn::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
                    )
                {
                    return Err(());
                }
                let holdings = self
                    .root
                    .read_blessings_holdings(self.character, self.holder, fence)
                    .await
                    .map_err(|_| ())?;
                wire::blessings_dialog::encode_holdings(&holdings).ok_or(())
            }
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER => {
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1)
                {
                    return Err(());
                }
                let request =
                    wire::achievements::FilteredRequest::decode(payload).map_err(|_| ())?;
                self.cyclopedia_achievement_page(
                    fence,
                    request.target,
                    request.page,
                    Some(request.completion),
                )
                .await
            }
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB => {
                if payload.first() == Some(&wire::guide::SELECTOR) {
                    let caps = admitted.continuity.selected_capabilities;
                    if !caps.contains(wire::guide::CAPABILITY_GUIDE_PROGRESS_V1) {
                        return Err(());
                    }
                    let mark = wire::guide::decode_request(payload).ok_or(())?;
                    // Basic topics, calendar and support are independent of gameplay capabilities.
                    let mut unlocked = wire::guide::TOPICS | (1 << 6) | (1 << 7);
                    for (bit, capability) in
                        [(4, 182), (5, 25), (8, 195), (9, 6), (10, 154), (11, 76)]
                    {
                        if caps.contains(capability) {
                            unlocked |= 1 << bit;
                        }
                    }
                    return self
                        .root
                        .character_guide_progress(
                            self.character,
                            self.holder,
                            fence,
                            unlocked,
                            mark,
                        )
                        .await
                        .map_err(unread)?
                        .encode()
                        .ok_or(());
                }
                if payload.first() == Some(&wire::blessings_dialog::SELECTOR) {
                    if payload != [wire::blessings_dialog::SELECTOR]
                        || !admitted
                            .continuity
                            .selected_capabilities
                            .contains(wire::blessings_dialog::CAPABILITY_BLESSINGS_DIALOG_V1)
                    {
                        return Err(());
                    }
                    let current = oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(
                        self,
                        admitted.game_session_id,
                        false,
                    )
                    .await
                    .ok_or(())?;
                    if current.connection_generation.get()
                        != admitted.continuity.connection_generation
                        || current.character_id != fence.character_id
                    {
                        return Err(());
                    }
                    let premium = self
                        .host
                        .session_premium_gate(admitted.game_session_id)
                        .await
                        .premium_current();
                    return self
                        .root
                        .read_blessings_dialog(self.character, self.holder, current, premium)
                        .await
                        .map_err(|_| ())?
                        .encode()
                        .ok_or(());
                }
                if payload.first() == Some(&wire::protection::SELECTOR) {
                    if payload != [wire::protection::SELECTOR] {
                        return Err(());
                    }
                    let current = oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(
                        self,
                        admitted.game_session_id,
                        false,
                    )
                    .await
                    .ok_or(())?;
                    if current.connection_generation.get()
                        != admitted.continuity.connection_generation
                        || current.character_id != fence.character_id
                    {
                        return Err(());
                    }
                    let premium = self
                        .host
                        .session_premium_gate(admitted.game_session_id)
                        .await
                        .premium_current();
                    return self
                        .root
                        .read_death_forecast(self.character, self.holder, current, premium)
                        .await
                        .map_err(|_| ())?
                        .encode()
                        .ok_or(());
                }
                if payload.first() == Some(&wire::items::filtered::SELECTOR) {
                    return self.cyclopedia_holdings(admitted, payload).await;
                }
                if payload.first() == Some(&wire::items::SELECTOR) {
                    let offset = wire::items::decode_request(payload).map_err(|_| ())?;
                    return self
                        .root
                        .read_cyclopedia_item_summary(self.character, self.holder, fence, offset)
                        .await
                        .map_err(|_| ())?
                        .encode()
                        .map_err(|_| ());
                }
                if matches!(
                    payload.first(),
                    Some(&wire::gallery::SELECTOR | &wire::gallery::owned::SELECTOR)
                ) {
                    return self.cyclopedia_gallery(admitted, payload).await;
                }
                if payload.first() == Some(&wire::offence::SELECTOR) {
                    let query = wire::offence::Query::decode(payload).map_err(|_| ())?;
                    let target = match query.target {
                        Some(bytes) => {
                            crate::domain::CharacterId::from_bytes(bytes).map_err(|_| ())?
                        }
                        None => fence.character_id,
                    };
                    if target == fence.character_id {
                        self.host
                            .refresh_cyclopedia_combat(
                                admitted.runtime_actor.ok_or(())?,
                                admitted.game_session_id,
                                Some(fence),
                            )
                            .await?;
                    }
                    return self
                        .root
                        .read_cyclopedia_offence(self.character, self.holder, fence, target, query)
                        .await
                        .map_err(unread)?
                        .encode()
                        .map_err(|_| ());
                }
                if payload.first() == Some(&wire::profile::SELECTOR) {
                    let target = match wire::profile::decode_request(payload).map_err(|_| ())? {
                        Some(bytes) => {
                            crate::domain::CharacterId::from_bytes(bytes).map_err(|_| ())?
                        }
                        None => fence.character_id,
                    };
                    if target == fence.character_id {
                        self.root
                            .refresh_account_badges(
                                self.character,
                                self.holder,
                                fence,
                                badge_now()?,
                            )
                            .await
                            .map_err(|_| ())?;
                    }
                    return self
                        .root
                        .read_cyclopedia_profile(self.character, self.holder, fence, target)
                        .await
                        .map_err(unread)?
                        .encode()
                        .map_err(|_| ());
                }
                if payload.first() == Some(&wire::achievements::SELECTOR) {
                    let request = wire::achievements::decode_request(payload).map_err(|_| ())?;
                    return self
                        .cyclopedia_achievement_page(fence, request.target, request.page, None)
                        .await;
                }
                let request = wire::decode_tab_request(payload).map_err(|_| ())?;
                let target = match request.target {
                    Some(bytes) => crate::domain::CharacterId::from_bytes(bytes).map_err(|_| ())?,
                    None => fence.character_id,
                };
                if matches!(
                    request.tab,
                    wire::CharacterTab::Offence
                        | wire::CharacterTab::Defence
                        | wire::CharacterTab::Misc
                ) && target == fence.character_id
                {
                    self.host
                        .refresh_cyclopedia_combat(
                            admitted.runtime_actor.ok_or(())?,
                            admitted.game_session_id,
                            Some(fence),
                        )
                        .await?;
                }
                let now =
                    oteryn_gameplay_dispatch_core::gameplay_transport::character_info::unix_now_ms(
                    );
                let budget = AdmissionRetryBudget::for_command(self.root);
                let (mut view, mut extension) = loop {
                    let attempt = {
                        #[cfg(any(test, feature = "test-support"))]
                        let probe = if request.tab == wire::CharacterTab::GeneralStats {
                            GENERAL_STATS_CHECKOUT_PROBE
                                .try_with(std::cell::Cell::take)
                                .ok()
                                .flatten()
                        } else {
                            None
                        };
                        #[cfg(any(test, feature = "test-support"))]
                        if let Some(probe) = &probe {
                            probe.pause().await;
                        }
                        let result = self
                            .root
                            .read_cyclopedia_character_tab_extended(
                                self.character,
                                self.holder,
                                fence,
                                target,
                                request.tab,
                                request.page,
                                now,
                            )
                            .await;
                        #[cfg(any(test, feature = "test-support"))]
                        if let Some(probe) = &probe
                            && matches!(&result, Err(CharacterAuthorityError::Unavailable(error)) if error.is_holder_unavailable())
                        {
                            probe.blocked();
                        }
                        result.map_err(|error| match error {
                            CharacterAuthorityError::Unavailable(error)
                                if error.is_holder_unavailable()
                                    || matches!(
                                        error,
                                        DurabilityError::RootPassDeadlineExceeded
                                    ) =>
                            {
                                AdmissionRefusal::Unavailable
                            }
                            _ => AdmissionRefusal::Rejected,
                        })
                    };
                    match attempt {
                        Ok(value) => break value,
                        Err(refusal) => {
                            if !budget.retries_unavailable(refusal).await {
                                return Err(());
                            }
                        }
                    }
                };
                drop(budget);
                // Each extension field reaches only a session that selected its capability.
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1)
                {
                    extension.vocation_id = None;
                }
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1)
                {
                    extension.deaths = None;
                }
                if let wire::TabView::StoreSummary(summary) = &mut view
                    && !admitted
                        .continuity
                        .selected_capabilities
                        .contains(wire::CAPABILITY_CYCLOPEDIA_STORE_FURNITURE_V1)
                {
                    summary.purchased_furniture = None;
                }
                if let wire::TabView::Combat(stats) = &view
                    && request.tab == wire::CharacterTab::Defence
                    && payload[3] & wire::combat::EXTENDED_RESISTANCES == 0
                {
                    return stats.encode_legacy_defence().map_err(|_| ());
                }
                let mut bytes = view.encode_extended(&extension).map_err(|_| ())?;
                if request.tab == wire::CharacterTab::GeneralStats
                    && admitted
                        .continuity
                        .selected_capabilities
                        .contains(wire::CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1)
                {
                    let speed = if target == fence.character_id {
                        self.host.cyclopedia_movement_speed(admitted, fence).await
                    } else {
                        None
                    };
                    wire::MovementSpeed::encode_suffix(speed, &mut bytes);
                }
                Ok(bytes)
            }
            _ => Err(()),
        }
    }
}
