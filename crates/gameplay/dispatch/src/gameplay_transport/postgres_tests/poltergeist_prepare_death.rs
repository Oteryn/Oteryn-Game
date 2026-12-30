//! The published room and a real source death grant the base, then existing item use grants both addons.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult};
use crate::foundation::{
    ChannelRuntimeV1, CharacterId, CharacterLease, GameSessionId, MovementLocalPosition,
    OwnerDamageCommand,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use crate::content::prepare_death_reward;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use std::{num::NonZeroU64, sync::Arc};

#[test]
fn poltergeist_prepare_death_spectator_grants_once_and_redeems_both_vouchers() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::reset();
        let rule = prepare_death_reward::prepare_death_reward("oteryn:creature.the_pale_worm")
            .ok_or("Poltergeist rule")?;
        let candidate = crate::content::bosses::activity_template::captured_boss_levers()
            .map_err(debug)?
            .into_iter()
            .find(|row| row.creature_key.as_deref() == Some(rule.creature))
            .ok_or("Pale Worm lever")?;
        let [x, y, floor] = *candidate.entry_positions.first().ok_or("Pale Worm entry")?;
        let (scene, bundle, entry_pin) =
            super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
                MovementLocalPosition {
                    x,
                    y,
                    floor: i16::try_from(floor)?,
                },
            )?;
        let template = scene
            .controller
            .qualify_activity_template(&scene.room, &scene.room, "content-1", &candidate)
            .map_err(debug)?;
        let active = scene.controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let deps = Dependencies::with_content_and_capacity(
            scene.pin.clone(),
            scene.room.clone(),
            native.spell_book().clone(),
            16,
        )?;
        // A voucher grants its addon only to a Character with a creation sex.
        let h = Harness::create_quest_reward(admin, "poltergeist_prepare_death", false).await?;
        let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        super::srx3_soul_war_world_fixture_fixtures::issue_world_pins(
            &h, &entry_pin, &scene.pin, &bundle,
        )
        .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        owner.active_generation = Some(active);
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&scene.room));
        owner.quest_catalogue = Some(Arc::new(
            load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 8).await?;

        let boss_at = template.boss_position();
        let death_position = MovementLocalPosition {
            x: boss_at.x,
            y: boss_at.y,
            floor: i16::try_from(boss_at.z)?,
        };
        // An unattributed damage binding starts with its occurrence and a NUL.
        for (kill, binding) in [
            (
                b"poltergeist:first".as_slice(),
                b"poltergeist:first\0damage".as_slice(),
            ),
            (b"poltergeist:repeat", b"poltergeist:repeat\0damage"),
        ] {
            let now = owner.owner_now();
            let boss = {
                let mut runtime = owner.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                let [min_x, min_y, _, _, source_floor] = rule.room;
                let outside = positioned_player(
                    &mut runtime,
                    80,
                    MovementLocalPosition {
                        x: min_x - 1,
                        y: min_y,
                        floor: i16::try_from(source_floor)?,
                    },
                )?;
                let health = runtime
                    .companion_policy(rule.creature)
                    .map_err(debug)?
                    .maximum_health;
                let boss = runtime
                    .admit_source_pinned_lab_creature(death_position, rule.creature, health)
                    .map_err(debug)?;
                // Only an installed policy gives the boss a native death notice.
                runtime
                    .install_creature_policy(boss, rule.creature)
                    .map_err(debug)?;
                let hit = runtime
                    .borrow_exact_actor_commit_at_us(now.get())
                    .commit_damage(
                        boss,
                        OwnerDamageCommand {
                            target: rule.creature.as_bytes(),
                            occurrence: kill,
                            binding,
                            damage: health,
                        },
                    )
                    .map_err(debug)?;
                assert_eq!(hit.health_after, 0);
                let late = positioned_player(&mut runtime, 81, death_position)?;
                let notice = runtime
                    .next_source_creature_death()
                    .map_err(debug)?
                    .ok_or("PrepareDeath notice")?;
                let source = runtime
                    .begin_source_creature_death(&notice)
                    .map_err(debug)?;
                assert!(!source.has_reward_damage_credit());
                assert_eq!(source.prepare_players().len(), 1);
                assert_eq!(
                    source.prepare_players()[0].session,
                    admitted.game_session_id
                );
                runtime.remove_test_actor(outside).map_err(debug)?;
                runtime.remove_test_actor(late).map_err(debug)?;
                boss
            };
            super::srx3_native_source_cast_fixtures::drain_source_death(&owner, boss, now).await?;
        }

        // Repeated spectator deaths grant the outfit atomically. Only the
        // subsequent campaign report can grant the achievement.
        assert!(rule.achievement.is_none());
        let (received, outfits, achievements, atomic): (i64, i64, i64, bool) = sqlx::query_as(
            "SELECT q.value,
                (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$2),
                (SELECT count(*) FROM game_account_achievement_grant_requests WHERE character_id=q.character_id AND achievement_key=$3),
                q.xmin=o.xmin
             FROM game_character_quest_tracks q
             JOIN game_account_appearance_unlock_receipts o ON o.granting_character_id=q.character_id
             WHERE q.track_key=$1 AND o.unlock_key=$2",
        ).bind(rule.received_track).bind(rule.outfit_grant).bind("oteryn:achievement/beyonder")
            .fetch_one(&h.pool).await?;
        assert_eq!((received, outfits, achievements, atomic), (1, 1, 0, true));

        // Both source addons are Premium outfits.
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), admitted.game_session_id);
        let vouchers = ["oteryn:item.tibia.i32630", "oteryn:item.tibia.i32631"];
        super::item_look_fixtures::seed_main_backpack(&h, &vouchers.map(|key| (key, 1))).await?;
        for offset in 0..vouchers.len() {
            let command_id = u64::try_from(offset)? + 1;
            let reply = owner
                .use_event_item(
                    deps.actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id,
                        item_fence: admitted.item_fence,
                    },
                    UseIntent {
                        target: UseTarget::Item(
                            NonZeroU64::new(command_id + 1).ok_or("voucher handle")?,
                        ),
                        use_with: None,
                        use_with_map_item: None,
                        use_with_position: None,
                    },
                    Some(ItemKey::Instance(id(71 + u8::try_from(offset)?))),
                    false,
                )
                .await
                .map_err(|_| "native voucher use")?
                .ok_or("voucher result")?;
            assert_eq!(reply.disposition, UseDisposition::Committed);
        }
        let addons: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_appearance_unlocks
              WHERE unlock_key IN ('oteryn:item-grant.outfit.1270-1271.addon1','oteryn:item-grant.outfit.1270-1271.addon2')",
        ).fetch_one(&h.pool).await?;
        assert_eq!(addons, 2);
        let achievement: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/mainstreet_nightmare'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(achievement, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn positioned_player(
    runtime: &mut ChannelRuntimeV1,
    seed: u8,
    position: MovementLocalPosition,
) -> TestResult<crate::foundation::ExactActorRef> {
    let session = GameSessionId::decode(&id(seed)).map_err(debug)?;
    let character = CharacterId::decode(&id(seed + 10)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    let lease = CharacterLease::new(character, 1).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, lease)
        .map_err(debug)?;
    runtime
        .initialize_pinned_test_position(actor, position)
        .map_err(debug)?;
    Ok(actor)
}
