//! Fandom Decaying Defender Outfits Quest/Spoiler, revision 1079023.
//! Prepare Premium, level, travel between NPCs, the detour fee and market items.
//! Campaign credit comes from native deaths, including the first Bakragore win.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack;
use super::qengine_voucher_stories_fixtures::{mask, quantity, use_native};
use super::soul_war_fixtures::current;
use super::w11_chain::prerequisite;
use super::w11_journey_session as session_fixture;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::currency::{COIN_STACK_MAXIMUM, Coin};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_encounters::bosses::endgame_entry::EntryRefusal;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::rotten_blood::{ACCESS_DOOR_TRACK, ACCESS_TRACK};
use oteryn_gameplay_quests::quest::rotten_blood::{ACCESS_PRICE, REQUIRED_LEVEL, RottenBloodBoss};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Rejected};
use std::time::Instant;

#[test]
fn decaying_defender_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = run_async_with_stack(256 << 20, async |admin| {
        reset();
        let h = Harness::create_quest_reward(admin, "decaying_defender", true).await?;
        eprintln!("POSTGRES_CASE_STARTED decaying_defender_outfits_full_journey db ready");
        let world = super::fixture::fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        // The inventory-only room does not offer carried USE. Bind the same
        // entry and NPC area to a bundle before negotiating capabilities.
        let room = pin.qualified_room();
        let start = room.entry_start();
        let x = u16::try_from(start.x)?;
        let y = u16::try_from(start.y)?;
        let terrain = crate::map::spell_tiles::tests::movement_arena::rectangle(
            (x, y),
            (x + 3, y + 2),
            -i8::try_from(start.floor)?,
        );
        let cells = terrain
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let room = super::rust_lottery_fixtures::bundle_action_room(room, &terrain, world, &cells)?;
        let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let mut deps = Dependencies::with_content_and_capacity(
            pin.clone(),
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            16,
        )?;
        deps.combat_room = Some(room);
        // Give the player spending money as starting inventory. The access
        // track, the fee burn and every boss credit must come from their owners.
        let crystal = Coin::Crystal;
        let mut coins = ACCESS_PRICE.div_ceil(crystal.worth());
        let mut stacks = Vec::new();
        while coins > 0 {
            let quantity = coins.min(u64::from(COIN_STACK_MAXIMUM));
            stacks.push((crystal.production_key(), i64::try_from(quantity)?));
            coins -= quantity;
        }
        // The accessories are market items, so they are part of the starting inventory too.
        let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
        let accessory = |bit| -> TestResult<&str> {
            let stage = callbacks
                .iter()
                .find(|c| {
                    c.quest == "oteryn:quest.decaying_defender_outfits_quest"
                        && c.outfit.as_ref().is_some_and(|o| o.addons == bit)
                })
                .ok_or("outfit stage")?;
            Ok(stage.carried_item.as_deref().ok_or("accessory")?)
        };
        let (wood_key, geode_key) = (accessory(1)?, accessory(2)?);
        stacks.extend([(wood_key, 1), (geode_key, 1), (geode_key, 1)]);
        super::item_look_fixtures::seed_main_backpack(&h, &stacks).await?;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        prepare_current_session(&h).await?;
        super::boss_activity_fixtures::issue_content_and_reset(&h, &pin).await?;
        let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = Some(&premium);
        let active = controller.active().ok_or("active generation")?;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        {
            let mut runtime = deps.runtime.lock().await;
            runtime.use_classic_creature_deaths().map_err(debug)?;
            active
                .native_gameplay()
                .ok_or("native")?
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
        }
        let catalogue =
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
        let mut admitted = deps.admitted;
        owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
        session_fixture::prepare(&deps, &owner, &mut admitted).await?;
        super::qengine_outfit_stories_fixtures::earn_level(
            &owner,
            &admitted,
            &authority,
            REQUIRED_LEVEL,
        )
        .await?;

        let session = admitted.game_session_id;
        let character = current(&owner, session).await?.character_id;
        let first_child = RottenBloodBoss::CHILDREN[0].creature_key();
        assert_eq!(
            prerequisite(&owner, admitted, first_child).await?,
            Err(EntryRefusal::QuestAccess)
        );
        // TibiaWiki Rotten Blood Quest/Spoiler (oldid 1107075), Method.
        let speakers: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/npcs/endgame-speakers.json"
        ))?;
        let speaker = |name: &str| speakers[name].as_str().ok_or("endgame speaker");
        let npcs = super::classic_quests_fixtures::install_npcs(
            &owner,
            &admitted,
            &[
                speaker("torkada")?,
                speaker("bloodshade_sacrifice")?,
                speaker("bloodshade_rotten")?,
            ],
            None,
            // The player stands at the west edge, so the speakers stand to the east.
            |i| (i, 1),
        )
        .await?;
        session_fixture::converse(
            &mut owner,
            admitted,
            npcs[0],
            30,
            &["hi", "expedition", "mission", "yes", "bye"],
        )
        .await?;
        let blessing = h
            .root
            .read_character_quest_state(&authority, character)
            .await
            .map_err(debug)?;
        assert_eq!(blessing.tracks().get(ACCESS_TRACK), Some(&1));
        assert_eq!(blessing.tracks().get(ACCESS_DOOR_TRACK), Some(&1));
        let npc = npcs[1];
        session_fixture::converse(
            &mut owner,
            admitted,
            npc,
            40,
            &["hi", "quest", "detour", "yes"],
        )
        .await?;
        assert_eq!(
            prerequisite(&owner, admitted, first_child).await?,
            Err(EntryRefusal::QuestAccess)
        );
        let fees = || {
            sqlx::query_scalar::<_, i64>(
                "SELECT burn.fee_gold_units FROM game_rotten_blood_access_fees access
                 JOIN game_item_fee_burns burn ON burn.cause_occurrence_id=access.fee_occurrence
                 WHERE access.character_id=encode($1,'hex')::uuid LIMIT 2",
            )
            .bind(character.as_bytes().as_slice())
            .fetch_all(&h.pool)
        };
        assert!(fees().await?.is_empty());
        session_fixture::converse(&mut owner, admitted, npc, 44, &["yes"]).await?;
        assert_eq!(fees().await?, [i64::try_from(ACCESS_PRICE)?]);

        session_fixture::converse(&mut owner, admitted, npc, 45, &["bye"]).await?;
        session_fixture::converse(&mut owner, admitted, npcs[2], 50, &["hi", "quest"]).await?;
        let access = h
            .root
            .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
            .await
            .map_err(debug)?;
        assert_eq!(access.access_stage(), 5);
        let outfit = "oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base";
        let outfit_rows = || async {
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT (SELECT count(*) FROM game_account_appearance_unlocks u
                  JOIN game_character_roots c USING(account_id)
                  WHERE c.character_id=encode($1,'hex')::uuid AND u.unlock_key=$2),
                  (SELECT count(*) FROM game_account_appearance_unlock_receipts
                  WHERE granting_character_id=encode($1,'hex')::uuid AND unlock_key=$2)",
            )
            .bind(character.as_bytes().as_slice())
            .bind(outfit)
            .fetch_one(&h.pool)
            .await
        };
        assert_eq!(outfit_rows().await?, (0, 0));
        let final_key = RottenBloodBoss::Bakragore.creature_key();
        for (index, boss) in RottenBloodBoss::CHILDREN.into_iter().enumerate() {
            assert_eq!(
                prerequisite(&owner, admitted, final_key).await?,
                Err(EntryRefusal::BossChain)
            );
            assert_eq!(
                prerequisite(&owner, admitted, boss.creature_key()).await?,
                Ok(())
            );
            super::creature_death_fixtures::death(
                &owner,
                &admitted,
                boss.creature_key(),
                120 + u64::try_from(index)?,
            )
            .await?;
            assert_eq!(outfit_rows().await?, (0, 0));
            let state = h
                .root
                .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
                .await
                .map_err(debug)?;
            assert!(state.holds_child(boss));
            assert_eq!(state.regular_taints(), u8::try_from(index + 1)?);
        }

        assert_eq!(prerequisite(&owner, admitted, final_key).await?, Ok(()));
        super::creature_death_fixtures::death(&owner, &admitted, final_key, 125).await?;
        let state = h
            .root
            .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
            .await
            .map_err(debug)?;
        assert!(state.final_taint() && state.completed());
        assert_eq!((state.regular_taints(), state.child_flags()), (0, 0));
        assert_eq!(outfit_rows().await?, (1, 1));
        let mut selected = admitted
            .continuity
            .selected_capabilities
            .as_slice()
            .to_vec();
        selected.extend([3, 4, 6, 11, 15, 18, 25]);
        selected.sort_unstable();
        selected.dedup();
        let offered = crate::gameplay_transport::appearance_change::offer::offered(
            owner.offered_capabilities(),
            owner.appearance_available(),
        );
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                &offered, &selected,
            )
            .ok_or("USE capabilities")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1)
        );
        admitted.item_fence = Some(current(&owner, session).await?.item_fence());
        owner.admit_quest_session(&admitted).await;
        let item = |key: &str| -> TestResult<u16> {
            Ok(key
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("accessory")?
                .parse()?)
        };
        let (wood, geode) = (item(wood_key)?, item(geode_key)?);
        // Crystal 201189f8 usable_outfit_items.lua:29-31.
        assert_eq!((wood, geode), (43899, 43900));
        let key = "oteryn:outfit.decaying_defender";
        let achievements = || {
            sqlx::query_scalar::<_,i64>(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/fully_decayed'"
        ).fetch_one(&h.pool)
        };
        mask(&owner, &admitted, key, 0).await?;
        use_native(&owner, &mut admitted, geode, Rejected).await?;
        assert_eq!(quantity(&h, geode).await?, 2);
        let premium = owner.premium_coordinator.take();
        use_native(&owner, &mut admitted, wood, Rejected).await?;
        owner.premium_coordinator = premium;
        assert_eq!(quantity(&h, wood).await?, 1);
        mask(&owner, &admitted, key, 0).await?;
        use_native(&owner, &mut admitted, wood, Committed).await?;
        assert_eq!(quantity(&h, wood).await?, 0);
        mask(&owner, &admitted, key, 1).await?;
        assert_eq!(achievements().await?, 0);
        use_native(&owner, &mut admitted, geode, Committed).await?;
        assert_eq!(quantity(&h, geode).await?, 1);
        mask(&owner, &admitted, key, 3).await?;
        assert_eq!(achievements().await?, 1);
        use_native(&owner, &mut admitted, geode, Rejected).await?;
        assert_eq!(quantity(&h, geode).await?, 1);
        assert_eq!(achievements().await?, 1);
        assert_eq!(outfit_rows().await?, (1, 1));
        let actual: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlocks ORDER BY unlock_key LIMIT 5",
        )
        .fetch_all(&h.pool)
        .await?;
        let mut expected = vec![outfit.to_owned()];
        expected.extend((0..=2).map(|bit| format!("{key}/quest-grant/{bit}")));
        expected.sort();
        assert_eq!(actual, expected);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED decaying_defender_outfits_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
