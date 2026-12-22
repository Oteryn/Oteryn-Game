use super::super::{
    TestResult, client_e2e_runtime as support, death_ml_loss_composed_fixtures::current_fence,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, fresh_capability_selection};
use oteryn_client_runtime::{raw_feature, spell};
use oteryn_protocol_oteryn::{
    actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
    appearance::{CAPABILITY_APPEARANCE_V1, Look},
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use oteryn_session::{CommandStatus, SpellCastDisposition};
use std::time::Duration;

#[test]
fn client_e2e_c17c_creature_illusion_changes_the_visible_outfit_after_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::creature_illusion_case(
        stringify!(client_e2e_c17c_creature_illusion_changes_the_visible_outfit_after_refusal),
        false,
        async |h, owner, mut admitted, spell| {
            let session = admitted.game_session_id;
            admitted.item_fence = Some(current_fence(owner, session).await?.item_fence());
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let capabilities = &[
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_APPEARANCE_V1,
                CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
            ];
            admitted.continuity.selected_capabilities =
                fresh_capability_selection(owner, capabilities)
                    .await
                    .ok_or("appearance capabilities")?;
            assert_eq!(
                admitted.continuity.selected_capabilities.as_slice(),
                capabilities
            );
            let native = owner
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or("active generation")?;
            let donor = native
                .policies()
                .by_registration_name("Purple Butterfly")
                .ok_or("butterfly policy")?;
            let appearance = native
                .spell_appearances()
                .and_then(|looks| {
                    looks.for_creature(&donor.definition_key, &donor.definition_revision)
                })
                .ok_or("butterfly look")?;
            let expected = Look::Outfit {
                look_type: appearance.look_type(),
                colours: appearance.selection().colours,
                addons: appearance.selection().addons,
            };

            let clock =
                super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
            let start = owner.owner_now().get();
            clock.set(start);
            support::play_selected(owner, admitted, async |mut client| {
                let own = *client.world_entities().ok_or("initial visible entities")?.own_identity();
                let look = |client: &oteryn_session::Session<_>| {
                    client.visible_appearances().into_iter().find(|view| view.entity.entity.identity == own).and_then(|view| view.look)
                };
                let initial = look(&client).ok_or("initial client outfit")?;
                assert_ne!(initial, expected);
                let mana = client.actor_vitals().ok_or("initial mana")?.mana;
                let missing = spell::parameter_cast(spell, None).ok_or("empty illusion intent")?;
                assert_eq!(raw_feature::send(&mut client, &missing).await?.status, CommandStatus::Rejected);
                assert!(client.take_events().into_iter().any(|event| matches!(
                    event,
                    oteryn_session::SessionEvent::ParameterSpellCast { result, .. }
                    if result.disposition == SpellCastDisposition::Rejected
                        && result.feedback.as_ref().is_some_and(|feedback| feedback.text == "A creature with this name does not exist.")
                )));
                assert_eq!(look(&client), Some(initial));
                assert_eq!(client.actor_vitals().ok_or("refused vitals")?.mana, mana);

                clock.set(start + 3_000_000);
                let cast = spell::parameter_cast(spell, Some("Purple Butterfly".into())).ok_or("illusion intent")?;
                assert_eq!(raw_feature::send(&mut client, &cast).await?.status, CommandStatus::Accepted);
                let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
                while look(&client).as_ref() != Some(&expected)
                    || !client.actor_vitals().is_some_and(|vitals| vitals.mana == mana - 100)
                {
                    let remaining = deadline.checked_duration_since(tokio::time::Instant::now())
                        .ok_or("timed out waiting for the illusion outfit and mana cost")?;
                    client.wait_for_events(remaining).await?;
                }
                Ok(())
            }).await?;
            let paid: i64 = sqlx::query_scalar(
                "SELECT count(cost_transaction_id) FROM game_spell_parameter_results WHERE game_session_id=encode($1,'hex')::uuid",
            ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(paid, 1);
            Ok(())
        },
    )
}
