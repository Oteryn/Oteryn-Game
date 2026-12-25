//! Invalid appearance intents leave durable appearance and taming state alone.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::quest_world_callbacks_fixtures::wire;
use super::{Dependencies, TestResult, prepare_current_session, revision};
use crate::content::native_gameplay::test_support::cosmetics_fixture::{
    activated_with_optional_cosmetics, cosmetics_test_packet,
};
use crate::domain::appearance::{AppearanceContent, Sex};
use crate::foundation::{CharacterId, CharacterLease, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::character_gameplay_fence;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::appearance::{self, Change, ChangeResult, Selection};

#[test]
fn framed_apply_rejects_invalid_selections_without_writing() -> TestResult {
    const NAME: &str = "framed_apply_rejects_invalid_selections_without_writing";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let harness = Harness::create_appearance(admin, "s06_apply_refusal").await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        // This fixture's admitted Character is male. Offer the starter addon only
        // to female Characters, retaining the same two-look outfit for both sexes.
        let authoring = &mut packet["authoring"];
        authoring["document"]["outfits"][0]["starter_addons_female"] = 1.into();
        authoring["document"]["outfits"][0]["starter_addons_male"] = 0.into();
        for promotion in authoring["promotions"].as_array_mut().ok_or("promotions")? {
            match promotion["path"].as_str() {
                Some("/outfits/0/starter_addons_female") => promotion["value"] = 1.into(),
                Some("/outfits/0/starter_addons_male") => promotion["value"] = 0.into(),
                _ => {}
            }
        }
        let (controller, pin) = activated_with_optional_cosmetics(
            WorldId::decode(&id(42)).map_err(debug)?,
            None,
            Some(&serde_json::to_vec(&packet)?),
        );
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = controller.active();
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = character_gameplay_fence::current(&owner, admitted.game_session_id, false)
            .await
            .ok_or("current gameplay fence")?;
        admitted.item_fence = Some(fence.item_fence());
        let offered = crate::gameplay_transport::appearance_change::offer::offered(
            owner.offered_capabilities(),
            owner.appearance_available(),
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[6, appearance::CAPABILITY_APPEARANCE_V1])
                .ok_or("appearance capability")?;
        let initial = owner
            .appearance_observation(deps.actor, admitted.game_session_id, vec![])
            .await
            .ok_or("initial catalogue")?
            .catalogue;
        let option = initial.outfits.first().ok_or("available starter outfit")?;
        let valid = Change {
            context: initial.context,
            expected_root_revision: initial.root_revision,
            prior: initial.selected,
            selection: Selection {
                outfit_key: option.key.clone(),
                colours: [1, 2, 3, 4],
                addons: 0,
                mount_key: None,
            },
            content_revision: "content-1".into(),
        };
        let mut palette = valid.clone();
        palette.selection.colours[0] = u16::try_from(initial.palette.len())?;
        let mut addon = valid.clone();
        addon.selection.addons = 2;
        assert_eq!(option.permitted_addons & addon.selection.addons, 0);
        let mut opposite_sex_addon = valid.clone();
        opposite_sex_addon.selection.addons = 1;
        let (_, active) = owner.appearance_context().ok_or("appearance content")?;
        assert!(active.addon_is_starter(&option.key, Sex::Female, 1));
        assert!(!active.addon_is_starter(&option.key, Sex::Male, 1));
        assert_eq!(
            option.permitted_addons & opposite_sex_addon.selection.addons,
            0
        );
        let mut out_of_range_addon = valid.clone();
        out_of_range_addon.selection.addons = 4;
        let mut content = valid.clone();
        content.content_revision = "stale-content".into();
        let mut mount = valid.clone();
        mount.selection.mount_key = Some("oteryn:mount.does-not-exist".into());
        let mut unearned_mount = valid.clone();
        let mount_key = "oteryn:mount.proposed".to_owned();
        assert!(active.mount_exists(&mount_key));
        assert!(!initial.mounts.contains(&mount_key));
        unearned_mount.selection.mount_key = Some(mount_key);
        let unchanged = durable_counts(&harness).await?;
        for (case, payload) in [
            ("malformed", vec![0xff]),
            ("palette index", palette.encode().map_err(debug)?),
            ("unearned addon", addon.encode().map_err(debug)?),
            (
                "opposite-sex starter addon",
                opposite_sex_addon.encode().map_err(debug)?,
            ),
            (
                "out-of-range addon bit",
                out_of_range_addon.encode().map_err(debug)?,
            ),
            ("unearned mount", unearned_mount.encode().map_err(debug)?),
            ("content revision", content.encode().map_err(debug)?),
            ("unknown mount", mount.encode().map_err(debug)?),
        ] {
            let command = admitted.continuity.next_command_id;
            let reply = wire(
                &owner,
                &mut admitted,
                command,
                appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
                payload,
            )
            .await?;
            assert_eq!(
                ChangeResult::decode(&reply).map_err(debug)?,
                ChangeResult::Rejected,
                "{case}"
            );
            assert_eq!(
                revision(&harness).await?,
                valid.expected_root_revision,
                "{case}"
            );
            assert_eq!(durable_counts(&harness).await?, unchanged, "{case}");
        }
        let command = admitted.continuity.next_command_id;
        let reply = wire(
            &owner,
            &mut admitted,
            command,
            appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
            valid.encode().map_err(debug)?,
        )
        .await?;
        assert_eq!(
            ChangeResult::decode(&reply).map_err(debug)?,
            ChangeResult::Committed(valid.expected_root_revision + 1),
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn durable_counts(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_appearance),
                (SELECT count(*) FROM game_character_appearance_receipts),
                (SELECT count(*) FROM game_account_appearance_unlocks),
                (SELECT count(*) FROM game_mount_taming_attempts)",
    )
    .fetch_one(&h.pool)
    .await?)
}
