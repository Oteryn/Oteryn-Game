//! Independent Crystal odds and reward expectations through the fenced taming writer.
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id};
use super::item_look_fixtures::seed_main_backpack;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::account_achievement::{AchievementGrantRequest, AchievementSourceEvent};
use crate::durability::item_use::mount_taming::MountTamingRequest;
use crate::durability::item_use::{ItemUseFlaskPlan, ItemUseKind, ItemUseRequest};
use crate::foundation::WorldId;

struct DonorRow {
    item: &'static str,
    creature: &'static str,
    chance: u128,
    failure_effects: &'static [(bool, bool)],
    mount_grant: &'static str,
    achievement: &'static str,
}

// Crystal 201189f8 data-global/scripts/actions/mounts/mounts.lua:7,39,60,76–96,186–199.
// Each failure pair records (consumes tool, removes creature) in donor order.
const DONOR: [DonorRow; 3] = [
    DonorRow {
        item: "oteryn:item.tibia.i5907",
        creature: "oteryn:creature.bear",
        chance: 20,
        failure_effects: &[(false, true), (true, false), (false, false)],
        mount_grant: "oteryn:taming.war_bear",
        achievement: "oteryn:achievement/bearbaiting",
    },
    DonorRow {
        item: "oteryn:item.tibia.i30171",
        creature: "oteryn:creature.hibernal_moth",
        chance: 20,
        failure_effects: &[(false, false), (false, true)],
        mount_grant: "oteryn:taming.hibernal_moth",
        achievement: "oteryn:achievement/moth_whisperer",
    },
    DonorRow {
        item: "oteryn:item.tibia.i12549",
        creature: "oteryn:creature.panda",
        chance: 40,
        failure_effects: &[(true, true)],
        mount_grant: "oteryn:taming.tamed_panda",
        achievement: "oteryn:achievement/chequered_teddy",
    },
];

#[test]
fn crystal_taming_boundaries_charge_and_grant_the_donor_rewards() -> TestResult {
    const NAME: &str = "crystal_taming_boundaries_charge_and_grant_the_donor_rewards";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_appearance(admin, "s06_crystal_boundaries").await?;
        prepare_current_session(&h).await?;
        seed_main_backpack(&h, &DONOR.each_ref().map(|row| (row.item, 8))).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (controller, pin) =
            production_generation_with_pin(WorldId::decode(&id(42)).map_err(debug)?, "content-1")?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let cosmetics = controller
            .active()
            .and_then(|generation| generation.native_gameplay())
            .and_then(|generation| generation.cosmetics())
            .ok_or("native cosmetics")?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        let fence = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            deps.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?
        .item_fence();
        let mut command = 0u64;
        for row in DONOR {
            let n = u128::try_from(row.failure_effects.len())?;
            let edge = |index: usize| -> TestResult<u64> {
                Ok(u64::try_from(
                    ((row.chance * n + u128::try_from(index)?) << 64).div_ceil(100 * n),
                )?)
            };
            let mut draws = Vec::new();
            // Prior to each interior edge use the previous failure row, then
            // begin the next row at the edge itself.
            for (i, &effects) in row.failure_effects.iter().enumerate() {
                let outcome = u8::try_from(i + 1)?;
                let boundary = edge(i)?;
                if i > 0 {
                    draws.push((boundary - 1, outcome - 1, row.failure_effects[i - 1]));
                }
                draws.push((boundary, outcome, effects));
            }
            // Success owns the mount, so execute it after the failure probes.
            draws.push((edge(0)? - 1, 0, (true, true)));
            for (draw, outcome, (consumed, removed)) in draws {
                command += 1;
                let inventory = h
                    .root
                    .read_item_use_inventory(owner.character, owner.holder, fence)
                    .await
                    .map_err(debug)?;
                let source = &inventory
                    .backpack
                    .as_ref()
                    .ok_or("backpack")?
                    .entries
                    .iter()
                    .find(|entry| entry.item.definition.production_key == row.item)
                    .ok_or("taming tool")?
                    .item;
                let transaction_id = crate::operator_files::uuid_v7().map_err(debug)?;
                let achievement_keys = [row.achievement, "oteryn:achievement/natural_born_cowboy"];
                let item = ItemUseRequest {
                    kind: ItemUseKind::MountTaming,
                    command_id: command,
                    content_revision: inventory.content_revision,
                    ruleset_revision: inventory.ruleset_revision,
                    sim_revision: crate::content::native_gameplay::mount_taming::PROVENANCE.into(),
                    transaction_id,
                    event_id: crate::operator_files::uuid_v7().map_err(debug)?,
                    occurred_at_unix_ms: i64::try_from(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)?
                            .as_millis(),
                    )?,
                    server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
                    source_item_instance_id: source.item_instance_id,
                    source_definition: source.definition.clone(),
                    source_quantity_before: source.quantity,
                    flask: ItemUseFlaskPlan::None,
                };
                let binding = [u8::try_from(command)?; 32];
                let request = || MountTamingRequest {
                    item: item.clone(),
                    binding,
                    target_identity: id(177),
                    target_generation: command,
                    creature_key: row.creature.into(),
                    cosmetics: cosmetics.clone(),
                    draw,
                    station_escape_generation: None,
                    achievements: achievement_keys
                        .into_iter()
                        .map(|key| AchievementGrantRequest {
                            achievement_key: key.into(),
                            catalogue: owner.achievements.lookup(key),
                            source: AchievementSourceEvent {
                                kind: "mount_taming".into(),
                                event_id: transaction_id.to_vec(),
                            },
                        })
                        .collect(),
                };
                let receipt = h
                    .root
                    .commit_mount_taming(&authority, &h.node, fence, request())
                    .await
                    .map_err(debug)?
                    .ok_or("taming attempt receipt")?;
                assert_eq!(receipt.outcome, outcome, "{} draw {draw}", row.item);
                if outcome == 0 {
                    let replay = h
                        .root
                        .commit_mount_taming(&authority, &h.node, fence, request())
                        .await
                        .map_err(debug)?
                        .ok_or("replayed success receipt")?;
                    assert_eq!(replay.outcome, outcome);
                }
                let stored: (bool, bool, String) = sqlx::query_as(
                    "SELECT consumed_transaction_id IS NOT NULL, removed, draw::text
                     FROM game_mount_taming_attempts WHERE attempt_id=encode($1,'hex')::uuid",
                )
                .bind(transaction_id.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    stored,
                    (consumed, removed, draw.to_string()),
                    "{}",
                    row.item
                );
                let remaining: i64 = sqlx::query_scalar(
                    "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
                ).bind(source.item_instance_id.as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(remaining, i64::from(source.quantity) - i64::from(consumed));
                let grants: Vec<String> = sqlx::query_scalar(
                    "SELECT unlock_key FROM game_account_appearance_unlock_receipts
                     WHERE grant_occurrence_id=encode($1,'hex')::uuid",
                )
                .bind(transaction_id.as_slice())
                .fetch_all(&h.pool)
                .await?;
                let earned: Vec<String> = sqlx::query_scalar(
                    "SELECT achievement_key FROM game_account_achievement_grant_requests
                     WHERE source_kind='mount_taming' AND source_event_id=$1 ORDER BY achievement_key",
                ).bind(transaction_id.as_slice()).fetch_all(&h.pool).await?;
                if outcome == 0 {
                    assert_eq!(grants, [row.mount_grant]);
                    assert_eq!(earned, achievement_keys);
                    for key in achievement_keys {
                        let count: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
                        ).bind(key).fetch_one(&h.pool).await?;
                        assert_eq!(count, 1, "{key}");
                    }
                } else {
                    assert!(grants.is_empty());
                    assert!(earned.is_empty());
                }
            }
        }
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM game_mount_taming_attempts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(rows, i64::try_from(command)?);
        let unlocks: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlocks")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(unlocks, i64::try_from(DONOR.len())?);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}
