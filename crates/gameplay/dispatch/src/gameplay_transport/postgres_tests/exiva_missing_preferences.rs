//! Find Person and the first settings write share the default preferences.
use super::full_world_support::*;
use crate::durability::spell_item_transaction as item_tx;
use crate::durability::spell_privacy::{
    ExivaDecision, ExivaPreferences, read_exiva_decision_in_transaction,
};
use oteryn_protocol_oteryn::exiva::{CAPABILITY_EXIVA_SETTINGS_V1, Request};

#[test]
fn missing_exiva_preferences_use_defaults_before_the_first_settings_write() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("exiva-missing-preferences", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "exiva_missing_preferences",
        |h,
         _request,
         _seal,
         _authority,
         world_id,
         native,
         _world,
         _cells,
         _room,
         _pin,
         _deps,
         _actor,
         session,
         owner,
         fence,
         admitted| {
            let character = fence.character_id;
            // Known ordinary role, with no preference record or relationships.
            sqlx::query("INSERT INTO game_character_spell_access(character_id,staff_access,source_policy,source_policy_digest) VALUES(encode($1,'hex')::uuid,false,'fixture',$2) ON CONFLICT(character_id) DO NOTHING")
            .bind(character.as_bytes().as_slice()).bind(native.source_digest().as_slice())
            .execute(&h.pool).await?;
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_spell_privacy WHERE character_id=encode($1,'hex')::uuid")
                    .bind(character.as_bytes().as_slice())
                    .fetch_one(&h.pool)
                    .await?,
                0
            );
            let digest = native.source_digest();
            let current = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("fence")?
                .item_fence();
            let permit = owner.spell_lane_permit().await?;
            let command = crate::foundation::CommandRef::new(
                session,
                crate::foundation::CommandId::new(1).map_err(debug)?,
            );
            let mut context = (&owner, permit);
            crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
                .map_err(debug)?
                .run_with_context(&mut context, move |holder, deadline, (owner, permit)| {
                    Box::pin(async move {
                        let mut tx =
                            item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                        let authority = item_tx::assert_spell_item_authority_in_transaction(
                            &mut tx,
                            permit,
                            owner.root,
                            owner.character,
                            owner.holder,
                            &current,
                            command,
                            digest,
                        )
                        .await
                        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                        let decision = read_exiva_decision_in_transaction(
                            &mut tx,
                            &authority,
                            *character.as_bytes(),
                        )
                        .await
                        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                        assert_eq!(decision, ExivaDecision::Denied);
                        Ok(())
                    })
                })
                .await?;
            drop(context);

            admitted.item_fence = Some(current);
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[CAPABILITY_EXIVA_SETTINGS_V1],
            )
            .ok_or("Exiva capability")?;
            let remove_absent_player = [vec![2], character.as_bytes().to_vec()].concat();
            let request = Request::decode(&remove_absent_player).ok_or("remove player request")?;
            assert_eq!(
                owner.exiva_settings(admitted, 1, request).await,
                Some(vec![1])
            );
            let (revision, preferences): (String, serde_json::Value) = sqlx::query_as(
            "SELECT revision::text, preferences FROM game_character_spell_privacy WHERE character_id=encode($1,'hex')::uuid",
        ).bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(revision, "1");
            assert_eq!(
                serde_json::from_value::<ExivaPreferences>(preferences)?,
                ExivaPreferences::source_initial_preferences()
            );
            Ok(())
        }
    )
}
