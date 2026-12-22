use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    condition_status as condition_offer,
    connection::{AdmittedSession, FreshAdmissionAuthority},
    world_required_capabilities::offered_for_scope,
};
use oteryn_client_runtime::{
    condition_status, raw_feature,
    spell::{SpellFeedback, cast_selected},
};
use oteryn_client_ui::condition_status::{ConditionStatusPanel, panel_text, request};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_session::CommandStatus;
use std::num::NonZeroU32;

#[test]
fn client_e2e_c17b_invisibility_appears_in_conditions_and_cannot_be_recast() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::invisibility_case::<false>(true)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult<(u32, u32)> {
    let capabilities = &[
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        condition_status::CAPABILITY_CONDITION_STATUS_V1,
    ];
    // This native entry fixture has no bundle map, so its base offer omits condition status.
    let offered = condition_offer::offered(
        offered_for_scope(true, owner.active_generation),
        owner.condition_status_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, capabilities)
            .ok_or("condition status capability")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );

    let clock = super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
    clock.set(owner.owner_now().get());
    support::play_selected(owner, admitted, async move |mut client| {
        let mut feedback = SpellFeedback::default();
        let before = client.actor_vitals().ok_or("pre-invisibility vitals")?.mana;
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell cast"));
        let paid = client.actor_vitals().ok_or("invisibility mana")?.mana;
        assert!(paid < before);
        cast_selected(&mut client, &mut feedback, spell, false).await?;
        assert_eq!(feedback.text(), Some("Spell is cooling down"));
        assert_eq!(
            client
                .actor_vitals()
                .ok_or("refused invisibility vitals")?
                .mana,
            paid
        );

        let mut panel = ConditionStatusPanel {
            selected: true,
            ..ConditionStatusPanel::default()
        };
        let result = raw_feature::send(
            &mut client,
            &raw_feature::FeatureCommand {
                capability: condition_status::CAPABILITY_CONDITION_STATUS_V1,
                kind: condition_status::COMMAND_TYPE_CONDITION_STATUS_QUERY,
                payload: request(&mut panel).ok_or("condition refresh")?,
            },
        )
        .await?;
        assert_eq!(result.status, CommandStatus::Accepted);
        assert!(panel.finish(true, &result.payload));
        assert!(panel_text(&panel).contains("Invisible"));
        assert!(
            panel.snapshot.as_ref().is_some_and(|status| status
                .conditions
                .iter()
                .any(|condition| condition.icon == 9
                    && (1..=200_000).contains(&condition.remaining_ms)))
        );
        Ok((before, paid))
    })
    .await
}
