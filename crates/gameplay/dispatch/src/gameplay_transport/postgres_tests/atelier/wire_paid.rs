//! Real command 424 -> the existing Atelier owner -> asset custody and receipt replay.
use super::super::premium_test_producer::producer as premium_test_producer;
use super::super::antidup;
use super::*;
use crate::gameplay_transport::atelier::checkout_probe::{BUSY, Read};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::{atelier as wire, wheel as wheel_wire};
use std::time::{Duration, Instant};

const ATELIER_WRITE_LOCK: &str = "LOCK TABLE game_character_atelier_state IN SHARE MODE";

#[path = "wire_paid/atelier_424.rs"]
mod atelier_424;
#[path = "wire_paid/reshape_choice.rs"]
mod atelier_v2_6475;

#[path = "wire_paid/audit.rs"]
mod audit;
#[path = "wire_paid/custody.rs"]
mod custody;
#[path = "wire_paid/outputs.rs"]
mod outputs;
#[path = "wire_paid/presentation.rs"]
mod presentation;
#[path = "wire_paid/reshape.rs"]
mod reshape;
#[path = "wire_paid/resources.rs"]
mod resources;
#[path = "wire_paid/wheel_presentation.rs"]
mod wheel_presentation;

#[derive(Clone, Copy, Debug)]
enum Case {
    Reveal,
    Reshape,
    ReshapeChoice,
    RefusalDetail(bool),
    Dismantle,
    NestedDismantle,
    SplitDismantle,
    FullDismantle,
    ManagedDismantle,
    ManagedNestedDismantle,
    ManagedFallbackDismantle,
    ManagedMainFallbackDismantle,
    FilteredManagedDismantle,
    SwitchDomain,
    GradeUp,
    NestedReveal,
    DeepNestedReveal,
    WholeNestedReveal,
    NestedRevealOrder,
    NestedGrade,
    PremiumRefresh(Option<Read>),
    NestedGold,
    WholeNestedGold,
    ManyNestedCoins,
    ManyBurnedCoins,
    StashGrade,
    SupremeStashGrade,
    MixedStashGrade,
    EmptyStashGrade,
    NoBackpackStashGrade,
    ThirtyFragments,
    InsufficientFragments,
    InsufficientGold,
    StashedReveal,
    ExAction,
    Resources,
    ResourcesUnselected,
}

impl Case {
    fn custody(self) -> bool {
        !matches!(
            self,
            Self::Reveal
                | Self::Reshape
                | Self::ReshapeChoice
                | Self::RefusalDetail(_)
                | Self::Dismantle
                | Self::SwitchDomain
                | Self::GradeUp
                | Self::PremiumRefresh(_)
                | Self::ExAction
                | Self::Resources
                | Self::ResourcesUnselected
        )
    }

    fn refuses(self) -> bool {
        matches!(
            self,
            Self::SwitchDomain
                | Self::InsufficientFragments
                | Self::InsufficientGold
                | Self::StashedReveal
                | Self::FullDismantle
        )
    }

    fn stashes(self) -> bool {
        matches!(
            self,
            Self::StashGrade
                | Self::SupremeStashGrade
                | Self::MixedStashGrade
                | Self::EmptyStashGrade
                | Self::NoBackpackStashGrade
                | Self::InsufficientFragments
                | Self::InsufficientGold
                | Self::StashedReveal
        )
    }
}

#[test]
fn atelier_wire_reveal_burns_one_gem_and_charges_once() -> TestResult {
    check(Case::Reveal)
}

#[test]
fn atelier_wire_6214_reshape_burns_fragments_and_replays_once() -> TestResult {
    check(Case::Reshape)
}

#[test]
fn atelier_wire_dismantle_mints_crystal_fragments_once() -> TestResult {
    check(Case::Dismantle)
}

#[test]
fn atelier_wire_dismantle_uses_nested_capacity_when_main_bag_is_full() -> TestResult {
    check(Case::NestedDismantle)
}

#[test]
fn atelier_wire_dismantle_splits_one_yield_between_partial_stacks() -> TestResult {
    check(Case::SplitDismantle)
}

#[test]
fn atelier_wire_full_carried_containers_refuse_dismantle_without_losing_gem() -> TestResult {
    check(Case::FullDismantle)
}

#[test]
fn atelier_wire_dismantle_prefers_managed_partial_stack_over_main_space() -> TestResult {
    check(Case::ManagedDismantle)
}

#[test]
fn atelier_wire_dismantle_searches_managed_subcontainers_before_main_space() -> TestResult {
    check(Case::ManagedNestedDismantle)
}

#[test]
fn atelier_wire_dismantle_falls_back_after_full_managed_subtree() -> TestResult {
    check(Case::ManagedFallbackDismantle)
}

#[test]
fn atelier_wire_managed_fallback_walks_main_subtree_before_ordinary_breadth_first() -> TestResult {
    check(Case::ManagedMainFallbackDismantle)
}

#[test]
fn atelier_wire_resource_balances_are_negotiated_live_and_read_only() -> TestResult {
    check(Case::Resources)
}

#[test]
fn atelier_wire_resource_balances_require_the_negotiated_capability() -> TestResult {
    check(Case::ResourcesUnselected)
}

#[test]
fn atelier_wire_filtered_managed_dismantle_still_uses_ordinary_destination() -> TestResult {
    check(Case::FilteredManagedDismantle)
}

#[test]
fn atelier_wire_retired_switch_domain_is_refused_without_a_write() -> TestResult {
    check(Case::SwitchDomain)
}

#[test]
fn atelier_wire_grade_up_burns_fragments_and_gold_once() -> TestResult {
    check(Case::GradeUp)
}

#[test]
fn atelier_wire_nested_gem_burns_and_replays_once() -> TestResult {
    check(Case::NestedReveal)
}

#[test]
fn atelier_wire_nested_discovery_reaches_the_next_container_level_once() -> TestResult {
    check(Case::DeepNestedReveal)
}

#[test]
fn atelier_wire_last_nested_gem_retires_and_removes_only_its_leaf() -> TestResult {
    check(Case::WholeNestedReveal)
}

#[test]
fn atelier_wire_reveal_follows_carried_container_display_order() -> TestResult {
    check(Case::NestedRevealOrder)
}

#[test]
fn atelier_wire_nested_fragments_upgrade_and_replay_once() -> TestResult {
    check(Case::NestedGrade)
}

#[test]
fn atelier_wire_nested_coins_pay_before_bank_and_make_change_once() -> TestResult {
    check(Case::NestedGold)
}

#[test]
fn atelier_wire_last_nested_coin_stack_retires_and_makes_change_once() -> TestResult {
    check(Case::WholeNestedGold)
}

#[test]
fn atelier_wire_lesser_reveal_reads_seventy_five_nested_coin_stacks() -> TestResult {
    check(Case::ManyNestedCoins)
}

#[test]
fn atelier_wire_large_grade_audit_burns_seventy_five_nested_coin_stacks() -> TestResult {
    check(Case::ManyBurnedCoins)
}

#[test]
fn atelier_wire_stash_fragments_upgrade_and_replay_once() -> TestResult {
    check(Case::StashGrade)
}

#[test]
fn atelier_wire_supreme_stash_fragments_upgrade_and_replay_once() -> TestResult {
    check(Case::SupremeStashGrade)
}

#[test]
fn atelier_wire_grade_uses_carried_fragments_before_stash_remainder() -> TestResult {
    check(Case::MixedStashGrade)
}

#[test]
fn atelier_wire_grade_can_spend_the_last_stash_fragment() -> TestResult {
    check(Case::EmptyStashGrade)
}

#[test]
fn atelier_cmd_424_upgrade_without_a_backpack_debits_supply_stash() -> TestResult {
    check(Case::NoBackpackStashGrade)
}

#[test]
fn atelier_wire_grade_three_consumes_thirty_nested_single_fragments() -> TestResult {
    check(Case::ThirtyFragments)
}

#[test]
fn atelier_wire_insufficient_combined_fragments_preserve_gold_and_custody() -> TestResult {
    check(Case::InsufficientFragments)
}

#[test]
fn atelier_wire_unaffordable_stash_upgrade_preserves_every_fragment() -> TestResult {
    check(Case::InsufficientGold)
}

#[test]
fn atelier_wire_reveal_does_not_consume_a_stashed_gem() -> TestResult {
    check(Case::StashedReveal)
}

#[test]
fn wheel_atelier_wire_share_fresh_exhaustion_but_keep_replay_and_queries_open() -> TestResult {
    check(Case::ExAction)
}

#[test]
fn atelier_paid_refusal_replays_after_top_up() -> TestResult {
    check_paid_refusal(Case::InsufficientGold, RefusalProbe::TopUp)
}

#[test]
fn atelier_paid_refusal_rejects_different_binding() -> TestResult {
    check_paid_refusal(Case::InsufficientGold, RefusalProbe::Mismatch)
}

#[test]
fn atelier_reveal_refusal_replays_after_top_up() -> TestResult {
    check_paid_refusal(Case::Reveal, RefusalProbe::TopUp)
}

#[test]
fn atelier_reshape_refusal_replays_after_top_up() -> TestResult {
    check_paid_refusal(Case::Reshape, RefusalProbe::TopUp)
}

#[test]
fn atelier_reshape_offer_refusal_replays_after_top_up() -> TestResult {
    check_paid_refusal(Case::ReshapeChoice, RefusalProbe::TopUp)
}

#[test]
fn atelier_reveal_refusal_replays_after_lock() -> TestResult {
    check_paid_refusal(Case::Reveal, RefusalProbe::Lock)
}

#[test]
fn atelier_grade_refusal_replays_after_lock() -> TestResult {
    check_paid_refusal(Case::InsufficientGold, RefusalProbe::Lock)
}

#[test]
fn atelier_reshape_refusal_replays_after_premium_restore() -> TestResult {
    check_paid_refusal(Case::Reshape, RefusalProbe::Premium)
}

#[test]
fn atelier_reshape_offer_refusal_replays_after_premium_restore() -> TestResult {
    check_paid_refusal(Case::ReshapeChoice, RefusalProbe::Premium)
}

#[test]
fn atelier_paid_mismatches_keep_wheel_query_available() -> TestResult {
    for case in [Case::Reveal, Case::Reshape, Case::ReshapeChoice] {
        check_paid_refusal(case, RefusalProbe::Mismatch)?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefusalProbe {
    TopUp,
    Mismatch,
    Lock,
    Premium,
}

fn check_paid_refusal(case: Case, probe: RefusalProbe) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            scenario_with_retry(case, None, Some(probe)).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Atelier refusal PostgreSQL thread panic")??;
    eprintln!("ATELIER_REFUSAL POSTGRES_CASE_COMPLETED");
    Ok(())
}

#[test]
fn atelier_v2_route_preserves_distinct_writer_and_vessel_refusals() -> TestResult {
    check(Case::RefusalDetail(true))?;
    check(Case::RefusalDetail(false))
}

#[test]
fn atelier_wire_first_premium_refresh_initializes_once() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    check(Case::PremiumRefresh(None))
}

#[test]
fn atelier_wire_committed_refresh_retries_busy_projection() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    check(Case::PremiumRefresh(Some(Read::Projection)))
}

#[test]
fn atelier_wire_refresh_busy_fence_is_unavailable() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    check(Case::PremiumRefresh(Some(Read::Fence)))
}

fn check(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Atelier wire PostgreSQL thread panic")??;
    eprintln!("ATELIER_{case:?} POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn query(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<wire::AtelierReply> {
    wire::decode_reply(&send_atelier(owner, admitted, wire::COMMAND_TYPE_ATELIER_QUERY, &[]).await?)
        .map_err(debug)
}

async fn premium_refresh(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<wire::v2::AtelierReply> {
    let reply = send_atelier(
        owner,
        admitted,
        wire::v2::COMMAND_TYPE_ATELIER_V2_QUERY,
        &wire::v2::encode_query(),
    )
    .await?;
    wire::v2::decode_reply(&reply).map_err(debug)
}

async fn footprint(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_atelier_item_records), \
         (SELECT count(*) FROM game_item_fee_burns), \
         (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid \
          AND world_id=encode($2,'hex')::uuid)",
    )
    .bind(id(40).as_slice())
    .bind(id(42).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

// A custody case must exercise real qualified input, not an UNKNOWN definition.
// Read the exact SQL definition/revision through the same native item-facts owner
// used by custody, before the input is nested or retired into the real stash.
async fn assert_scope_asset_qualification(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    case: Case,
) -> TestResult {
    use crate::durability::item_loop_move::ItemLoopContent;
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_transfer::ItemStackClass;
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use oteryn_gameplay_content::content::ReferenceItemField::Known;
    use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup;
    let (input, key, count, weight): (u8, &str, i64, Option<u32>) = match case {
        Case::NestedReveal
        | Case::DeepNestedReveal
        | Case::WholeNestedReveal
        | Case::NestedRevealOrder
        | Case::StashedReveal => (220, "oteryn:item.tibia.i44608", 2, Some(20)),
        Case::NestedGold
        | Case::WholeNestedGold
        | Case::ManyNestedCoins
        | Case::ManyBurnedCoins => (235, "oteryn:item.tibia.i3043", 100, None),
        Case::SupremeStashGrade => (232, "oteryn:item.tibia.i46626", 100, None),
        Case::NestedGrade
        | Case::StashGrade
        | Case::MixedStashGrade
        | Case::EmptyStashGrade
        | Case::NoBackpackStashGrade
        | Case::ThirtyFragments
        | Case::InsufficientFragments
        | Case::InsufficientGold
        | Case::NestedDismantle
        | Case::SplitDismantle
        | Case::FullDismantle
        | Case::ManagedDismantle
        | Case::ManagedNestedDismantle
        | Case::ManagedFallbackDismantle
        | Case::ManagedMainFallbackDismantle
        | Case::FilteredManagedDismantle => (229, "oteryn:item.tibia.i46625", 100, Some(5)),
        _ => return Err("expected a custody-scope case".into()),
    };
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native custody-scope content")?;
    let content = NativeItemWeights(native);
    for (seed, expected_key, expected_count, expected_weight) in [
        (210_u8, "oteryn:item.tibia.i2854", 1_i64, None),
        (input, key, count, weight),
    ] {
        let (family, production_key, revision_ref, quantity): (String, String, String, i64) =
            sqlx::query_as("SELECT definition_family,definition_production_key,definition_revision_ref,quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1")
                .bind(id(seed).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(production_key, expected_key);
        assert_eq!(quantity, expected_count);
        let definition = TypedDefinitionRef {
            family,
            production_key,
            revision_ref,
        };
        let facts = content
            .loop_facts(&definition)
            .ok_or("qualified custody-scope definition")?;
        assert_eq!(facts.definition, definition);
        if seed == input {
            let equipment = native
                .equipment_policy(&definition.production_key, &definition.revision_ref)
                .ok_or("native resource equipment policy")?;
            assert!(
                equipment.claims().iter().all(|(_, claim)| claim.is_err()),
                "this native resource has no equipment slot; do not fabricate an equipped fixture"
            );
            assert!(facts.weight.is_some_and(|weight| weight > 0));
            if let Some(weight) = expected_weight {
                assert_eq!(facts.weight, Some(weight));
            }
            assert!(matches!(
                facts.stack,
                ItemStackClass::Stackable {
                    proven_maximum: Some(100)
                }
            ));
            assert!(facts.container_capacity.is_none());
            if case.stashes() {
                let policy = native
                    .item_policy(&definition.production_key, &definition.revision_ref)
                    .ok_or("native fragment stash policy")?;
                let semantics = &policy.record().semantics;
                assert!(
                    matches!(&semantics.trade_restrictions,
                    Known(trade) if trade.marketable == Known(true)),
                    "the actual fragment must qualify for the existing stash owner"
                );
                assert!(!matches!(&semantics.container, Known(_)));
            }
        } else {
            assert!(facts.weight.is_some());
            assert!(matches!(facts.stack, ItemStackClass::NonStackable));
            assert!(facts.container_slot_equip_pattern);
            assert_eq!(facts.container_capacity, Some(20));
        }
    }
    Ok(())
}

async fn nest_asset(h: &Harness, input: u8, quantity: i64) -> TestResult {
    // Fixture custody only: the actual command below uses the restricted runtime
    // role. Copy the admitted backpack definition so this is a real native bag.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) SELECT encode($1,'hex')::uuid,world_id,definition_family,definition_production_key,definition_revision_ref,1,1,encode($1,'hex')::uuid FROM game_item_instances WHERE item_instance_id=encode($2,'hex')::uuid")
        .bind(id(250).as_slice()).bind(id(210).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,8,encode($1,'hex')::uuid)")
        .bind(id(250).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(210).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,placed_transaction_id FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(input).as_slice()).bind(id(250).as_slice()).execute(&mut *tx).await?;
    assert_eq!(
        sqlx::query(
            "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid"
        )
        .bind(id(input).as_slice())
        .execute(&mut *tx)
        .await?
        .rows_affected(),
        1
    );
    tx.commit().await?;
    let nested: i64 = sqlx::query_scalar("SELECT i.quantity FROM game_item_instances i JOIN game_item_nested_entries n USING(item_instance_id) JOIN game_item_container_entries b ON b.item_instance_id=n.parent_item_instance_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND b.parent_item_instance_id=encode($2,'hex')::uuid AND b.character_id=encode($3,'hex')::uuid")
        .bind(id(input).as_slice()).bind(id(210).as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        nested, quantity,
        "the real input exists inside a carried nested bag"
    );
    Ok(())
}

async fn stow_asset(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    input: u8,
    quantity: u32,
) -> TestResult {
    stow_asset_command(owner, admitted, input, quantity, 150).await
}

pub(super) async fn stow_asset_command(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    input: u8,
    quantity: u32,
    command_id: u64,
) -> TestResult {
    use crate::durability::character_stash::StashRequest;
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use oteryn_protocol_oteryn::stash::{StashAction, StashIntent, StashOutcome};
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native stash content")?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("stash lane")?;
    // Prepare the stash through its real atomic writer, using this admitted
    // fixture's resolved main-backpack item and current item fence.
    let receipt = owner
        .root
        .stash_conversion(
            &permit,
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("stash item fence")?,
            StashRequest {
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command_id).map_err(debug)?,
                ),
                intent: StashIntent {
                    page: 0,
                    action: StashAction::Stow(std::num::NonZeroU64::new(1).ok_or("stash handle")?),
                },
                wire: None,
                source: Some(id(input)),
                row_open: true,
                access_refusal: None,
            },
            native,
            &NativeItemWeights(native),
        )
        .await
        .map_err(debug)?;
    assert_eq!(receipt.outcome, StashOutcome::Committed);
    assert_eq!(u64::from(receipt.stowed_quantity), u64::from(quantity));
    Ok(())
}

async fn restore_gold(h: &Harness) -> TestResult {
    // Undo the fixture's artificial shortage before exercising the funded retry.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_account_bank_balances b SET balance=e.balance_after
          FROM game_account_bank_entries e WHERE b.last_entry_id=e.entry_id
           AND b.account_id=encode($1,'hex')::uuid AND b.world_id=encode($2,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .bind(id(42).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn scope_footprint(h: &Harness) -> TestResult<serde_json::Value> {
    // Include identities and quantities, not just row counts: a refused operation
    // must not burn/reparent an input or change the stash/bank/character revision.
    Ok(sqlx::query_scalar("SELECT jsonb_build_object( \
        'items',(SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i), \
        'main',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id) FROM game_item_container_entries e), \
        'nested',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id) FROM game_item_nested_entries e), \
        'equipped',(SELECT jsonb_agg(to_jsonb(e) ORDER BY character_id,slot) FROM game_character_equipment_slots e), \
        'equipment_state',(SELECT jsonb_agg(to_jsonb(e) ORDER BY character_id) FROM game_character_equipment_state e), \
        'stash',(SELECT jsonb_agg(to_jsonb(b) ORDER BY definition_key,definition_revision) FROM game_character_stash_balances b), \
        'bank',(SELECT jsonb_agg(to_jsonb(b) ORDER BY account_id,world_id) FROM game_account_bank_balances b), \
        'revision',(SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid), \
        'atelier',(SELECT state_json FROM game_character_atelier_state WHERE character_id=encode($1,'hex')::uuid), \
        'wheel',(SELECT to_jsonb(w) FROM game_character_wheel_state w WHERE character_id=encode($1,'hex')::uuid), \
        'wheel_receipts',(SELECT count(*) FROM game_character_wheel_receipts), \
        'receipts',(SELECT count(*) FROM game_character_atelier_receipts), \
        'custody',(SELECT count(*) FROM game_atelier_item_records), \
        'fees',(SELECT count(*) FROM game_item_fee_burns), \
        'stash_entries',(SELECT count(*) FROM game_character_stash_entries), \
        'quick_loot',(SELECT jsonb_agg(to_jsonb(q) ORDER BY character_id) FROM game_character_quick_loot_settings q), \
        'quick_categories',(SELECT jsonb_agg(to_jsonb(q) ORDER BY character_id,category) FROM game_character_quick_loot_categories q), \
        'quick_filters',(SELECT jsonb_agg(to_jsonb(q) ORDER BY character_id,accepted,item_production_key) FROM game_character_quick_loot_filters q))")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

#[test]
fn value_command_guard() -> TestResult {
    antidup::value_command_guard()
}

fn scenario(case: Case) -> TestResult {
    scenario_with_cut(case, None)
}

fn scenario_with_cut(case: Case, interrupt_commit: Option<bool>) -> TestResult {
    scenario_with_retry(case, interrupt_commit, None)
}

fn scenario_with_retry(
    case: Case,
    interrupt_commit: Option<bool>,
    probe: Option<RefusalProbe>,
) -> TestResult {
    run(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "atelier_paid_wire", true, false).await?;
        let contender =
            antidup::prepare_session_contender(&h, interrupt_commit == Some(false)).await?;
        let admission_request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let (channel_pin, resource_bundle) = if matches!(
            case,
            Case::Resources
                | Case::ResourcesUnselected
                | Case::Reshape
                | Case::ReshapeChoice
                | Case::RefusalDetail(_)
                | Case::PremiumRefresh(_)
        ) {
            let (channel_pin, bundle) = resources::bundle_fixture(&h, &pin, world).await?;
            (channel_pin, Some(bundle))
        } else {
            super::super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
            (pin.into_channel_parts().0, None)
        };
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let (consumer, clock, activation, entitlement) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let free_consumer = Arc::new(crate::premium::PremiumConsumer::default());
        let free = SpellPremiumCoordinator::new(
            Arc::clone(&free_consumer),
            Some(clock.clone()),
            Some(activation.clone()),
            Some(h.root.clone()),
        );
        let gate = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        let data = WheelGemData::embedded().map_err(debug)?;
        let ruleset =
            Arc::new(WheelRuleset::from_catalogue(data.revision(), data.wheel()).map_err(debug)?);
        let mut owner = deps.owner(&h, &authority);
        if let Some(bundle) = resource_bundle.as_ref() {
            owner.movement_cells = (bundle.movement_cells()).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(bundle));
        }
        if matches!(case, Case::ExAction | Case::Resources) {
            // The existing owner clock saturates elapsed future instants to zero.
            // Freeze this fixture across PostgreSQL awaits, so the forbidden window
            // is deterministic and does not depend on database or machine speed.
            owner.clock_origin = Instant::now()
                .checked_add(Duration::from_secs(3600))
                .ok_or("frozen ExAction clock")?;
        }
        owner.active_generation = generation.active();
        if resource_bundle.is_some() {
            assert!(
                owner.bundle_map().is_some(),
                "resource negotiation uses a qualified bundle"
            );
            assert!(
                owner
                    .offered_capabilities()
                    .iter()
                    .any(|capability| capability.id
                        == wire::resources::CAPABILITY_ATELIER_RESOURCES_V1),
                "both resource scenarios must actually offer capability 272"
            );
        }
        owner.wheel_ruleset = Some(Arc::clone(&ruleset));
        owner.premium_coordinator = Some(&gate);
        let session = deps.admitted.game_session_id;
        owner.admit_premium(id(40), session);
        fixture::eligible(&h.pool).await?;
        let purchase = fixture::prepare(&h).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        let promoted = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &gate)
            .await
            .map_err(debug)?;
        assert!(matches!(promoted, PurchaseOutcome::Committed(_)));
        if matches!(
            case,
            Case::ReshapeChoice | Case::RefusalDetail(_) | Case::PremiumRefresh(_)
        ) {
            fixture::higher_level(&h).await?;
        }
        fixture::paid_assets(&h).await?;
        super::super::tutorial_vitals_fixture::native_asset_revisions(
            &h,
            generation.active().ok_or("active native generation")?,
        )
        .await?;
        if matches!(case, Case::PremiumRefresh(_)) {
            owner.premium_coordinator = Some(&free);
        }
        super::super::tutorial_vitals_fixture::admit(&owner, &deps, &admission_request).await?;
        owner.admit_wheel_session(session).await;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        if matches!(
            case,
            Case::Resources
                | Case::Reshape
                | Case::ReshapeChoice
                | Case::RefusalDetail(_)
                | Case::PremiumRefresh(_)
        ) {
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        // Negotiate once before the first connection establishes authoritative
        // continuity; a later connection cannot widen this GameSession's set.
        use oteryn_protocol_oteryn::refusal_detail::{
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1,
        };
        let refusal_capabilities = [
            wire::CAPABILITY_WHEEL_ALLOCATION_V1,
            wire::v2::CAPABILITY_GEM_ATELIER_V2,
            wire::v2::CAPABILITY_GEM_RESHAPE_CHOICE,
            CAPABILITY_REFUSAL_DETAIL_V1,
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
        ];
        let capabilities: &[u32] = if let Case::RefusalDetail(selected) = case {
            &refusal_capabilities[..4 + usize::from(selected)]
        } else if matches!(case, Case::Resources) {
            &[
                wire::CAPABILITY_WHEEL_ALLOCATION_V1,
                wire::resources::CAPABILITY_ATELIER_RESOURCES_V1,
            ]
        } else if matches!(case, Case::ReshapeChoice) {
            &[
                wire::CAPABILITY_WHEEL_ALLOCATION_V1,
                wire::v2::CAPABILITY_GEM_ATELIER_V2,
                wire::v2::CAPABILITY_GEM_RESHAPE_CHOICE,
            ]
        } else if matches!(case, Case::Reshape | Case::PremiumRefresh(_)) {
            &[
                wire::CAPABILITY_WHEEL_ALLOCATION_V1,
                wire::v2::CAPABILITY_GEM_ATELIER_V2,
            ]
        } else {
            &[wire::CAPABILITY_WHEEL_ALLOCATION_V1]
        };
        admitted.continuity.selected_capabilities = if matches!(
            case,
            Case::Resources
                | Case::Reshape
                | Case::ReshapeChoice
                | Case::RefusalDetail(_)
                | Case::PremiumRefresh(_)
        ) {
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, capabilities)
                .await
        } else {
            SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
        }
        .ok_or("Atelier capabilities")?;
        if matches!(case, Case::Reshape | Case::ReshapeChoice) {
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::v2::CAPABILITY_GEM_ATELIER_V2),
                "the real bundle offer must negotiate Atelier v2 before the first request"
            );
        }
        if matches!(case, Case::Resources) {
            assert!(admitted.continuity.selected_capabilities.contains(148));
            assert!(admitted.continuity.selected_capabilities.contains(272));
        }
        if let Case::PremiumRefresh(fault) = case {
            let before = scope_footprint(&h).await?;
            assert!(before["atelier"].is_null());
            let initial = premium_refresh(&owner, &mut admitted).await?;
            assert!(!initial.premium);
            assert!(initial.refused && initial.revision == 0 && initial.gems.is_empty());
            assert_eq!(scope_footprint(&h).await?, before);

            free_consumer.prove_for_test(entitlement);
            let refreshed = if let Some(fault) = fault {
                let result = BUSY
                    .scope((fault, std::cell::Cell::new(false)), async {
                        let result = send_atelier_status(
                            &owner,
                            &mut admitted,
                            wire::v2::COMMAND_TYPE_ATELIER_V2_QUERY,
                            &wire::v2::encode_query(),
                        )
                        .await;
                        assert!(
                            BUSY.with(|(_, fired)| fired.get()),
                            "holder fault reached the real checkout"
                        );
                        result
                    })
                    .await;
                if fault == Read::Fence {
                    let Err(error) = result else {
                        return Err(
                            format!("busy fence returned a command result: {result:?}").into()
                        );
                    };
                    assert!(
                        error
                            .to_string()
                            .contains("result missing: AdmittedThenDisconnected"),
                        "{error}"
                    );
                    assert_eq!(scope_footprint(&h).await?, before);
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    return h.cleanup().await;
                }
                let (status, bytes) = result?;
                assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
                wire::v2::decode_reply(&bytes).map_err(debug)?
            } else {
                premium_refresh(&owner, &mut admitted).await?
            };
            assert!(refreshed.premium);
            assert!(
                !refreshed.refused,
                "the first current Premium refresh initializes Atelier"
            );
            let stored = super::stored(&h).await?;
            assert!(stored.revision > 0 && !stored.gems.is_empty());
            assert_eq!(refreshed.revision, stored.revision);
            assert_eq!(refreshed.gems.len(), stored.gems.len());
            let after = scope_footprint(&h).await?;
            assert_eq!(after["receipts"], 1);
            assert_eq!(premium_refresh(&owner, &mut admitted).await?, refreshed);
            assert_eq!(scope_footprint(&h).await?, after);

            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let mut before = query(&owner, &mut admitted).await?;
        assert_eq!(before.gems.len(), 8);
        assert_eq!(before.quality_quotes.len(), 3);
        assert_eq!(before.grade_quotes.len(), 6);
        if let Case::RefusalDetail(selected) = case {
            verify_refusals(&h, &mut owner, &mut admitted, &free, selected).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, Case::Reshape | Case::ReshapeChoice) {
            if let Some(probe) = probe {
                if probe == RefusalProbe::Premium {
                    owner.premium_coordinator = Some(&free);
                } else {
                    custody::remove_gold(&h).await?;
                }
                let request = wire::v2::ReshapeRequest {
                    occurrence: id(242),
                    expected_revision: before.revision,
                    gem: before
                        .gems
                        .iter()
                        .find(|gem| gem.quality == 1)
                        .ok_or("regular gem")?
                        .id,
                    position: 1,
                };
                let kind = wire::v2::COMMAND_TYPE_ATELIER_V2_RESHAPE;
                let dry = scope_footprint(&h).await?;
                let payload = wire::v2::encode_reshape(&request).map_err(debug)?;
                advance_ex_action(&mut owner)?;
                let refused = send_atelier(&owner, &mut admitted, kind, &payload).await?;
                let reply = wire::v2::decode_reply(&refused).map_err(debug)?;
                assert!(reply.refused && reply.in_temple);
                assert_eq!(reply.premium, probe != RefusalProbe::Premium);
                assert_eq!(scope_footprint(&h).await?, dry);
                if probe == RefusalProbe::Premium {
                    owner.premium_coordinator = Some(&gate);
                } else {
                    restore_gold(&h).await?;
                }
                let funded = scope_footprint(&h).await?;
                advance_ex_action(&mut owner)?;
                if probe == RefusalProbe::Mismatch {
                    let changed = wire::v2::encode_reshape(&wire::v2::ReshapeRequest {
                        expected_revision: request.expected_revision + 1,
                        ..request.clone()
                    })
                    .map_err(debug)?;
                    assert_eq!(
                        send_atelier_status(&owner, &mut admitted, kind, &changed).await?,
                        (oteryn_protocol_oteryn::CommandStatus::Rejected, Vec::new())
                    );
                    query_wheel(&owner, &mut admitted).await?;
                } else {
                    assert_eq!(
                        send_atelier(&owner, &mut admitted, kind, &payload).await?,
                        refused,
                        "the refused reshape must replay identical bytes after eligibility changes"
                    );
                }
                assert_eq!(scope_footprint(&h).await?, funded);
                advance_ex_action(&mut owner)?;
                let fresh = wire::v2::encode_reshape(&wire::v2::ReshapeRequest {
                    occurrence: id(243),
                    ..request
                })
                .map_err(debug)?;
                let fresh = send_atelier(&owner, &mut admitted, kind, &fresh).await?;
                let choice_selected = matches!(case, Case::ReshapeChoice);
                let (fresh, offer) =
                    wire::v2::decode_reply_for_session(&fresh, choice_selected).map_err(debug)?;
                assert!(!fresh.refused);
                assert_eq!(offer.is_some(), choice_selected);
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            owner.premium_coordinator = Some(&free);
            reshape::refused_without_premium(&h, &mut owner, &mut admitted, &before).await?;
            owner.premium_coordinator = Some(&gate);
            if matches!(case, Case::ReshapeChoice) {
                atelier_v2_6475::exercise(&h, &mut owner, &mut admitted).await?;
            } else {
                reshape::exercise(&h, &mut owner, &mut admitted, &before).await?;
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, Case::Resources | Case::ResourcesUnselected) {
            if matches!(case, Case::Resources) {
                presentation::check_read(&h, &owner, &mut admitted, &before).await?;
                assert!(admitted.continuity.selected_capabilities.contains(148));
                assert!(admitted.continuity.selected_capabilities.contains(272));
                wheel_presentation::check_read(&h, &owner, &mut admitted, &before).await?;
                resources::check(&h, &mut owner, &mut admitted, &before).await?;
            } else {
                resources::check_unselected(&h, &owner, &mut admitted).await?;
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if case.custody() {
            assert_scope_asset_qualification(&h, &owner, case).await?;
        }
        custody::prepare(&h, &mut owner, &mut admitted, case, &before).await?;
        outputs::prepare(&h, case).await?;
        if matches!(case, Case::ThirtyFragments) {
            before = query(&owner, &mut admitted).await?;
        }
        if matches!(case, Case::Reveal) && probe.is_some() {
            custody::remove_gold(&h).await?;
        }
        let scope_before = if case.custody() || case.refuses() || probe.is_some() {
            Some(scope_footprint(&h).await?)
        } else {
            None
        };
        // Gems have no domain; the subject is the first Regular gem of the reply.
        let gem = before
            .gems
            .iter()
            .find(|gem| gem.quality == 1)
            .ok_or("initial regular gem")?;
        let original_gem = gem.clone();
        let grade_kind = u8::from(matches!(case, Case::SupremeStashGrade));
        let grade_modifier = if grade_kind == 1 {
            0
        } else {
            *gem.modifiers.first().ok_or("wire modifier")?
        };
        let target_grade = if matches!(case, Case::ThirtyFragments) {
            3
        } else {
            1
        };
        let mutation = match case {
            Case::Resources
            | Case::ResourcesUnselected
            | Case::Reshape
            | Case::ReshapeChoice
            | Case::RefusalDetail(_)
            | Case::PremiumRefresh(_) => {
                return Err("resource query reached a mutation planner".into());
            }
            Case::Reveal
            | Case::NestedReveal
            | Case::DeepNestedReveal
            | Case::WholeNestedReveal
            | Case::NestedRevealOrder
            | Case::NestedGold
            | Case::WholeNestedGold
            | Case::StashedReveal
            | Case::ManyNestedCoins
            | Case::ExAction => wire::Mutation::Reveal { quality: 0 },
            Case::Dismantle
            | Case::NestedDismantle
            | Case::SplitDismantle
            | Case::FullDismantle
            | Case::ManagedDismantle
            | Case::ManagedNestedDismantle
            | Case::ManagedFallbackDismantle
            | Case::ManagedMainFallbackDismantle
            | Case::FilteredManagedDismantle => wire::Mutation::Dismantle { gem: gem.id },
            Case::SwitchDomain => wire::Mutation::SwitchDomain { gem: gem.id },
            Case::GradeUp
            | Case::NestedGrade
            | Case::StashGrade
            | Case::SupremeStashGrade
            | Case::MixedStashGrade
            | Case::EmptyStashGrade
            | Case::NoBackpackStashGrade
            | Case::ThirtyFragments
            | Case::ManyBurnedCoins
            | Case::InsufficientFragments
            | Case::InsufficientGold => wire::Mutation::GradeUp {
                kind: grade_kind,
                mod_id: grade_modifier,
            },
        };
        let request = wire::MutateRequest {
            occurrence: id(180),
            expected_revision: before.revision,
            mutation,
        };
        let payload = wire::encode_mutate(&request).map_err(debug)?;
        let bank_before = footprint(&h).await?.2;
        if case.custody() {
            assert!(
                owner
                    .refresh_and_apply_spell_access(deps.actor, session)
                    .await
                    .premium_gate()
                    .premium_current(),
                "custody case requires current Premium"
            );
            if !matches!(case, Case::InsufficientGold) {
                let required_gold = match request.mutation {
                    wire::Mutation::Reveal { .. } => 125_000,
                    wire::Mutation::SwitchDomain { .. } => 0,
                    wire::Mutation::Dismantle { .. } => 0,
                    _ if grade_kind == 1 => 5_000_000,
                    _ if target_grade == 3 => 30_000_000,
                    _ => 2_000_000,
                };
                assert!(
                    bank_before >= required_gold,
                    "custody case has enough real gold"
                );
            }
            // Expire every earlier window of this same monotonic owner. No fresh
            // Wheel/Atelier action runs between this point and the tested command.
            let previous_time = owner.owner_now().get();
            advance_ex_action(&mut owner)?;
            assert!(
                owner.owner_now().get().saturating_sub(previous_time) >= 490_000,
                "custody case must not be caused by ExAction exhaustion"
            );
        }
        let value_before = if interrupt_commit.is_some() {
            Some(antidup::totals(&h.pool).await?)
        } else {
            None
        };
        if interrupt_commit == Some(true) {
            antidup::interrupt(
                &h.pool,
                ATELIER_WRITE_LOCK,
                send_atelier(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_ATELIER_MUTATE,
                    &payload,
                ),
            )
            .await?;
            antidup::unchanged_after(
                &h.pool,
                value_before.as_ref().ok_or("pre-command totals")?,
                reconnect(&h, &owner, admitted),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let mutation = send_atelier(
            &owner,
            &mut admitted,
            wire::COMMAND_TYPE_ATELIER_MUTATE,
            &payload,
        );
        let reply_bytes = if let Some(request) = &contender {
            antidup::with_competing_session(&h.pool, request, ATELIER_WRITE_LOCK, mutation).await?
        } else {
            mutation.await?
        };
        let reply = wire::decode_reply(&reply_bytes).map_err(debug)?;
        if case.refuses() || probe.is_some() {
            assert!(reply.refused, "{case:?}");
            assert_eq!(
                scope_footprint(&h).await?,
                scope_before.ok_or("refusal snapshot")?,
                "{case:?} changed custody, stash, gold or a revision"
            );
            assert_eq!(query(&owner, &mut admitted).await?, before);
            let fee: Option<i64> = sqlx::query_scalar("SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_occurrence_id=encode($1,'hex')::uuid")
                .bind(request.occurrence.as_slice()).fetch_optional(&h.pool).await?;
            assert_eq!(fee, None);
            if probe == Some(RefusalProbe::Lock) {
                let gem = reply
                    .gems
                    .iter()
                    .find(|gem| !gem.locked)
                    .ok_or("unlocked gem")?;
                let lock = wire::encode_set_lock(&wire::SetLockRequest {
                    occurrence: id(182),
                    expected_revision: reply.revision,
                    gem: gem.id,
                    locked: true,
                })
                .map_err(debug)?;
                advance_ex_action(&mut owner)?;
                let locked = send_atelier(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_ATELIER_SET_LOCK,
                    &lock,
                )
                .await?;
                let locked = wire::decode_reply(&locked).map_err(debug)?;
                assert!(!locked.refused);
                assert_eq!(locked.revision, reply.revision + 1);
                assert!(
                    locked
                        .gems
                        .iter()
                        .any(|view| view.id == gem.id && view.locked)
                );
                let footprint = scope_footprint(&h).await?;
                advance_ex_action(&mut owner)?;
                assert_eq!(
                    send_atelier(
                        &owner,
                        &mut admitted,
                        wire::COMMAND_TYPE_ATELIER_MUTATE,
                        &payload
                    )
                    .await?,
                    reply_bytes,
                    "the intervening lock must not change the refused reply"
                );
                assert_eq!(scope_footprint(&h).await?, footprint);
            } else if let Some(probe) = probe {
                assert_eq!(bank_before, 0);
                restore_gold(&h).await?;
                let funded = scope_footprint(&h).await?;
                assert!(footprint(&h).await?.2 > bank_before);
                advance_ex_action(&mut owner)?;
                if probe == RefusalProbe::Mismatch {
                    let changed = wire::encode_mutate(&wire::MutateRequest {
                        expected_revision: request.expected_revision + 1,
                        ..request.clone()
                    })
                    .map_err(debug)?;
                    assert_eq!(
                        send_atelier_status(
                            &owner,
                            &mut admitted,
                            wire::COMMAND_TYPE_ATELIER_MUTATE,
                            &changed
                        )
                        .await?,
                        (oteryn_protocol_oteryn::CommandStatus::Rejected, Vec::new()),
                        "a recorded refusal binds the original intent"
                    );
                    query_wheel(&owner, &mut admitted).await?;
                } else {
                    assert_eq!(
                        send_atelier(
                            &owner,
                            &mut admitted,
                            wire::COMMAND_TYPE_ATELIER_MUTATE,
                            &payload
                        )
                        .await?,
                        reply_bytes,
                        "a bank top-up must not turn a refused occurrence into a paid action"
                    );
                }
                assert_eq!(scope_footprint(&h).await?, funded);
                advance_ex_action(&mut owner)?;
                let fresh = wire::encode_mutate(&wire::MutateRequest {
                    occurrence: id(181),
                    ..request
                })
                .map_err(debug)?;
                let fresh = send_atelier(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_ATELIER_MUTATE,
                    &fresh,
                )
                .await?;
                assert!(!wire::decode_reply(&fresh).map_err(debug)?.refused);
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        // P07 extends the earlier direct-backpack slice: real nested gems and
        // Supply Stash fragments now use this same atomic command and receipt.
        assert!(!reply.refused, "{case:?}");
        assert_eq!(reply.revision, before.revision + 1);
        assert!(reply.quality_quotes.is_empty() && reply.grade_quotes.is_empty());
        let stored = stored(&h).await?;
        assert_eq!(stored.revision, reply.revision);
        assert_eq!(stored.gold, 0);
        assert!(
            stored.unrevealed.is_empty() && stored.fragments.is_empty(),
            "paid resources stay with the existing item and stash owners"
        );
        let expected_fee = match case {
            Case::Resources
            | Case::ResourcesUnselected
            | Case::Reshape
            | Case::ReshapeChoice
            | Case::RefusalDetail(_)
            | Case::PremiumRefresh(_) => {
                return Err("resource query reached mutation verification".into());
            }
            Case::Reveal
            | Case::NestedReveal
            | Case::DeepNestedReveal
            | Case::WholeNestedReveal
            | Case::NestedRevealOrder
            | Case::NestedGold
            | Case::WholeNestedGold
            | Case::StashedReveal
            | Case::ManyNestedCoins
            | Case::ExAction => {
                assert_eq!(reply.gems.len(), before.gems.len() + 1);
                assert!(
                    reply
                        .gems
                        .iter()
                        .any(|gem| gem.id == id(180) && gem.quality == 0)
                );
                let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(220).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(
                    quantity,
                    if matches!(case, Case::WholeNestedReveal) {
                        0
                    } else {
                        1
                    }
                );
                Some(125_000_i64)
            }
            Case::Dismantle
            | Case::NestedDismantle
            | Case::SplitDismantle
            | Case::FullDismantle
            | Case::ManagedDismantle
            | Case::ManagedNestedDismantle
            | Case::ManagedFallbackDismantle
            | Case::ManagedMainFallbackDismantle
            | Case::FilteredManagedDismantle => {
                assert!(!reply.gems.iter().any(|gem| gem.id == original_gem.id));
                let (all_basic, count): (bool, i64) = sqlx::query_as("SELECT bool_and((l->>'key') IS NOT DISTINCT FROM 'oteryn:item.tibia.i46625'),sum((l->>'count')::int)::bigint FROM game_atelier_item_records r CROSS JOIN LATERAL jsonb_array_elements(r.outputs) l WHERE r.occurrence=encode($1,'hex')::uuid")
                    .bind(request.occurrence.as_slice()).fetch_one(&h.pool).await?;
                assert!(
                    all_basic,
                    "every regular-gem output must be a basic fragment"
                );
                assert!((2..=10).contains(&count));
                let quote = before
                    .quality_quotes
                    .iter()
                    .find(|quote| quote.quality == original_gem.quality)
                    .ok_or("dismantle quote")?;
                assert!(
                    (i64::from(quote.fragment_min)..=i64::from(quote.fragment_max))
                        .contains(&count)
                );
                None
            }
            Case::SwitchDomain => {
                return Err("retired Switch Domain reached mutation verification".into());
            }
            Case::GradeUp
            | Case::NestedGrade
            | Case::StashGrade
            | Case::SupremeStashGrade
            | Case::MixedStashGrade
            | Case::EmptyStashGrade
            | Case::NoBackpackStashGrade
            | Case::ThirtyFragments
            | Case::ManyBurnedCoins
            | Case::InsufficientFragments
            | Case::InsufficientGold => {
                assert!(reply.grades.iter().any(|grade| grade.kind == grade_kind
                    && grade.mod_id == grade_modifier
                    && grade.grade == target_grade));
                if matches!(
                    case,
                    Case::GradeUp | Case::NestedGrade | Case::ManyBurnedCoins
                ) {
                    let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(id(229).as_slice()).fetch_one(&h.pool).await?;
                    assert_eq!(quantity, 95);
                }
                Some(if grade_kind == 1 {
                    5_000_000
                } else if target_grade == 3 {
                    30_000_000
                } else {
                    2_000_000
                })
            }
        };
        let fee: Option<i64> = sqlx::query_scalar("SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_occurrence_id=encode($1,'hex')::uuid")
            .bind(request.occurrence.as_slice()).fetch_optional(&h.pool).await?;
        assert_eq!(fee, expected_fee);
        let advertised_fee = match case {
            Case::Resources
            | Case::ResourcesUnselected
            | Case::Reshape
            | Case::ReshapeChoice
            | Case::RefusalDetail(_)
            | Case::PremiumRefresh(_) => {
                return Err("resource query reached a paid quote".into());
            }
            Case::Reveal
            | Case::NestedReveal
            | Case::DeepNestedReveal
            | Case::WholeNestedReveal
            | Case::NestedRevealOrder
            | Case::NestedGold
            | Case::WholeNestedGold
            | Case::StashedReveal
            | Case::ManyNestedCoins
            | Case::ExAction => Some(
                before
                    .quality_quotes
                    .iter()
                    .find(|quote| quote.quality == 0)
                    .ok_or("lesser quote")?
                    .reveal_gold as i64,
            ),
            Case::Dismantle
            | Case::NestedDismantle
            | Case::SplitDismantle
            | Case::FullDismantle
            | Case::ManagedDismantle
            | Case::ManagedNestedDismantle
            | Case::ManagedFallbackDismantle
            | Case::ManagedMainFallbackDismantle
            | Case::FilteredManagedDismantle => None,
            Case::SwitchDomain => {
                return Err("retired Switch Domain reached a paid quote".into());
            }
            Case::GradeUp
            | Case::NestedGrade
            | Case::StashGrade
            | Case::SupremeStashGrade
            | Case::MixedStashGrade
            | Case::EmptyStashGrade
            | Case::NoBackpackStashGrade
            | Case::ThirtyFragments
            | Case::ManyBurnedCoins
            | Case::InsufficientFragments
            | Case::InsufficientGold => Some(
                before
                    .grade_quotes
                    .iter()
                    .find(|quote| quote.kind == grade_kind && quote.grade == target_grade)
                    .ok_or("basic grade quote")?
                    .gold as i64,
            ),
        };
        assert_eq!(
            fee, advertised_fee,
            "the committed debit matches the server's displayed quote"
        );
        custody::assert_result(&h, case, bank_before).await?;
        outputs::assert_result(&h, case, bank_before).await?;
        if interrupt_commit == Some(false) {
            let value_after = antidup::totals(&h.pool).await?;
            let value_before = value_before.as_ref().ok_or("pre-dismantle totals")?;
            assert_ne!(
                value_after["items"], value_before["items"],
                "no durable fragments"
            );
            assert_ne!(
                value_after["atelier"], value_before["atelier"],
                "no durable gem debit"
            );
            for (owner, balance) in value_before.as_object().ok_or("value snapshot")? {
                if !matches!(owner.as_str(), "items" | "atelier") {
                    assert_eq!(&value_after[owner], balance, "dismantle changed {owner}");
                }
            }
            antidup::unchanged_after(&h.pool, &value_after, reconnect(&h, &owner, admitted))
                .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, Case::SplitDismantle) {
            // A historical split output must remain valid when the full Atelier
            // migration chain is reapplied, including its earlier one-output era.
            let before_reapplication = scope_footprint(&h).await?;
            super::migration_reapplication(&h).await?;
            assert_eq!(
                scope_footprint(&h).await?,
                before_reapplication,
                "reapplication preserves split destinations, balances and revisions"
            );
        }
        if matches!(case, Case::ExAction) {
            exaction(
                &h,
                &mut owner,
                &mut admitted,
                &payload,
                &reply_bytes,
                &reply,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_millis(490))
            .ok_or("next fresh Atelier action")?;
        // Another command changes the current projection; replay must still return
        // this occurrence's retained result, rather than a newly synthesized response.
        let another = reply.gems.first().ok_or("remaining gem")?.id;
        let lock = wire::encode_set_lock(&wire::SetLockRequest {
            occurrence: id(181),
            expected_revision: reply.revision,
            gem: another,
            locked: true,
        })
        .map_err(debug)?;
        send_atelier(
            &owner,
            &mut admitted,
            wire::COMMAND_TYPE_ATELIER_SET_LOCK,
            &lock,
        )
        .await?;
        let current = query(&owner, &mut admitted).await?;
        assert_eq!(current.revision, reply.revision + 1);
        let unchanged = footprint(&h).await?;
        let unchanged_custody = scope_footprint(&h).await?;
        owner.active_generation = None;
        assert_eq!(
            send_atelier(
                &owner,
                &mut admitted,
                wire::COMMAND_TYPE_ATELIER_MUTATE,
                &payload
            )
            .await?,
            reply_bytes
        );
        assert_eq!(
            footprint(&h).await?,
            unchanged,
            "missing live resources cannot charge a replay"
        );
        assert_eq!(
            scope_footprint(&h).await?,
            unchanged_custody,
            "replay preserves every nested and stash quantity"
        );
        owner.active_generation = generation.active();
        owner.premium_coordinator = Some(&free);
        assert_eq!(
            send_atelier(
                &owner,
                &mut admitted,
                wire::COMMAND_TYPE_ATELIER_MUTATE,
                &payload
            )
            .await?,
            reply_bytes
        );
        assert_eq!(scope_footprint(&h).await?, unchanged_custody);
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_millis(490))
            .ok_or("fresh Premium refusal after ExAction")?;
        let unpaid = wire::encode_mutate(&wire::MutateRequest {
            occurrence: id(182),
            expected_revision: current.revision,
            mutation: wire::Mutation::Reveal { quality: 0 },
        })
        .map_err(debug)?;
        assert!(
            wire::decode_reply(
                &send_atelier(
                    &owner,
                    &mut admitted,
                    wire::COMMAND_TYPE_ATELIER_MUTATE,
                    &unpaid
                )
                .await?
            )
            .map_err(debug)?
            .refused
        );
        assert_eq!(
            footprint(&h).await?,
            unchanged,
            "Free refuses a fresh action and preserves the receipt"
        );
        assert_eq!(scope_footprint(&h).await?, unchanged_custody);
        let mut restarted = deps.owner(&h, &authority);
        restarted.clock_origin = owner.clock_origin;
        restarted.active_generation = generation.active();
        restarted.wheel_ruleset = Some(ruleset);
        restarted.premium_coordinator = Some(&gate);
        restarted.admit_premium(id(40), session);
        super::super::tutorial_vitals_fixture::admit(&restarted, &deps, &admission_request).await?;
        restarted.admit_wheel_session(session).await;
        // A reconstructed Channel owner has a new command stream. Retaining the
        // old CommandId without its session-owned high-water correctly fails closed;
        // the durable Atelier occurrence below remains the same across this reload.
        admitted.continuity = crate::gameplay_transport::connection::SessionContinuity::FRESH;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            restarted.offered_capabilities(),
            &[wire::CAPABILITY_WHEEL_ALLOCATION_V1],
        )
        .ok_or("reloaded Wheel capability")?;
        assert_eq!(query(&restarted, &mut admitted).await?, current);
        assert_eq!(
            send_atelier(
                &restarted,
                &mut admitted,
                wire::COMMAND_TYPE_ATELIER_MUTATE,
                &payload
            )
            .await?,
            reply_bytes
        );
        assert_eq!(footprint(&h).await?, unchanged);
        assert_eq!(scope_footprint(&h).await?, unchanged_custody);
        if matches!(case, Case::GradeUp) {
            let live = restarted
                .observe_actor_vitals(deps.actor, session)
                .await
                .ok_or("graded vitals")?
                .1;
            let fence = restarted
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("graded character fence")?;
            let crate::gameplay_transport::CastFactsLoad::Ready { facts, .. } =
                crate::gameplay_transport::load_character_cast_facts(
                    &h.root,
                    &authority,
                    fence.character_id,
                )
                .await
            else {
                return Err("graded Character base vitals".into());
            };
            assert_eq!(
                (live.max_health, live.max_mana),
                (facts.max_health + 5, facts.max_mana + 5),
            );
            let (cold_gate, client, producer) = cold_premium(&h).await?;
            let mut restored = Vec::new();
            let mut blocked_entry = None;
            let partial = Some((live.max_health - 1, live.max_mana - 1));
            for (saved, gate, client) in [
                (partial, &gate, None),
                (None, &gate, None),
                (partial, &cold_gate, Some(client)),
            ] {
                let (mut checkpoint, pin) = {
                    let runtime = deps.runtime.lock().await;
                    let cell = runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position();
                    (
                        restarted.placed_record(&runtime, cell),
                        runtime.content_pin().clone(),
                    )
                };
                if let Some((health, mana)) = saved {
                    checkpoint.record.vitals = Some(
                        crate::durability::character_last_position::LastVitals::new(health, mana)
                            .ok_or("valid saved pools")?,
                    );
                }
                assert_eq!(
                    h.root
                        .write_character_last_position(
                            &authority,
                            &h.node,
                            fence,
                            checkpoint.write_sequence,
                            checkpoint.record,
                        )
                        .await?,
                    crate::durability::character_last_position::LastPositionWrite::Written,
                );
                let cold_deps = Dependencies::with_content(
                    pin,
                    deps.room.clone(),
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                let mut cold = cold_deps.owner(&h, &authority);
                cold.active_generation = generation.active();
                cold.wheel_ruleset = restarted.wheel_ruleset.clone();
                cold.premium_coordinator = Some(gate);
                cold.premium = crate::premium::refresh::PremiumRefresher::new(
                    gate.consumer(),
                    h.root.clone(),
                    client,
                );
                let transport = crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16])
                    .map_err(debug)?;
                if std::ptr::eq(gate, &cold_gate) {
                    assert!(!gate.premium_gate(id(40)).await.premium_current());
                } else if saved.is_some() {
                    // Make only the Atelier read unavailable. Use the root's short lock
                    // budget to get a real failed read without using up the admission window.
                    let mut blocked = h.pool.begin().await?;
                    sqlx::query("LOCK TABLE game_character_atelier_state IN ACCESS EXCLUSIVE MODE")
                        .execute(&mut *blocked)
                        .await?;
                    let (outcome, _, _) = cold
                        .root
                        .with_periodic_lock_budget(Box::pin(cold.initialize_first_entry(
                            &admission_request,
                            session,
                            transport,
                            cold_deps.actor,
                        )))
                        .await;
                    blocked.rollback().await?;
                    blocked_entry = Some(outcome);
                }
                let budget =
                    crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, &h.root);
                let (outcome, _, _) = Box::pin(cold.enter_committed_actor(
                    &budget,
                    &admission_request,
                    session,
                    transport,
                    cold_deps.actor,
                ))
                .await;
                assert!(
                    matches!(
                        outcome,
                        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
                    ),
                    "{outcome:?}"
                );
                if cold.session_account(session).is_none() {
                    cold.admit_premium(id(40), session);
                }
                if std::ptr::eq(gate, &cold_gate) {
                    // Observe after the real pull succeeds even on BASE, where it starts
                    // after placement and therefore only raises the maxima.
                    tokio::time::timeout(Duration::from_secs(4), async {
                        while !gate.premium_gate(id(40)).await.premium_current() {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    })
                    .await?;
                }
                cold.admit_wheel_session(session).await;
                let vitals = cold
                    .observe_actor_vitals(cold_deps.actor, session)
                    .await
                    .ok_or("cold Channel vitals")?
                    .1;
                restored.push((vitals.health, vitals.mana));
            }
            assert_eq!(
                (blocked_entry, restored),
                (
                    Some(FirstEntryOutcome::RefusedUnavailable),
                    vec![
                        (live.max_health - 1, live.max_mana - 1),
                        (live.max_health, live.max_mana),
                        (live.max_health - 1, live.max_mana - 1),
                    ]
                ),
                "cold admission restores both explicit pools and NULL full pools at graded maxima",
            );
            assert!(
                producer.requests().len() >= 2,
                "retried the first failed pull"
            );
            eprintln!("WHEEL_COLD_VITALS POSTGRES_CASE_COMPLETED");
        }
        drop(restarted);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn cold_premium(
    h: &Harness,
) -> TestResult<(
    SpellPremiumCoordinator,
    crate::premium::client::PremiumSnapshotClient,
    premium_test_producer::TestProducer,
)> {
    use crate::premium::client::{PremiumClientConfig, PremiumSnapshotClient};
    use premium_test_producer::{Reply, TestPki, TestProducer, snapshot};
    use std::sync::atomic::{AtomicBool, Ordering};

    let (_, clock, activation, _) = purchase_fixture::current(id(40));
    let gate = SpellPremiumCoordinator::new(
        Default::default(),
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    assert!(!gate.premium_gate(id(40)).await.premium_current());
    let pki = TestPki::new();
    let first = AtomicBool::new(true);
    let producer = TestProducer::start(&pki, move |request| {
        if first.swap(false, Ordering::Relaxed) {
            Reply::status(503)
        } else {
            Reply::json(snapshot(
                request,
                7,
                &[
                    ("authority_issued_at", "2026-10-01T00:00:00Z".into()),
                    ("authority_valid_until", "2026-10-01T01:00:00Z".into()),
                    ("refresh_after", "2026-10-01T00:40:00Z".into()),
                ],
            ))
        }
    })
    .await;
    let client = PremiumSnapshotClient::new(&PremiumClientConfig {
        origin: producer.origin.clone(),
        identity_pem: pki.client_identity_pem.into_bytes(),
        platform_ca_pem: pki.ca_pem.into_bytes(),
    })?;
    Ok((gate, client, producer))
}

async fn reconnect(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let successor = antidup::relogin(h, admitted).await?;
    owner.admit_wheel_session(successor).await;
    Ok(())
}

async fn query_wheel(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<wheel_wire::WheelAllocationReply> {
    let payload = wheel_wire::encode_wheel_request(&wheel_wire::WheelAllocationRequest {
        action: 0,
        occurrence: [0; 16],
        expected_revision: 0,
        points: [0; wheel_wire::WHEEL_SLOTS],
        vessels: None,
    })
    .map_err(debug)?;
    wheel_wire::decode_wheel_reply(
        &send_atelier(
            owner,
            admitted,
            wheel_wire::COMMAND_TYPE_WHEEL_ALLOCATION,
            &payload,
        )
        .await?,
    )
    .map_err(debug)
}

async fn exaction(
    h: &Harness,
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    original_payload: &[u8],
    original_reply_bytes: &[u8],
    original_reply: &wire::AtelierReply,
) -> TestResult {
    assert_eq!(owner.owner_now().get(), 0);
    // ANSWER6544165094: the native pair projects one open. Both reads work
    // immediately after a committed paid action, while its shared gate is closed.
    let wheel_before = query_wheel(owner, admitted).await?;
    let atelier_before = query(owner, admitted).await?;
    assert!(!wheel_before.refused && !atelier_before.refused);
    assert_eq!(wheel_before.revision, 0);
    assert_eq!(atelier_before.revision, original_reply.revision);
    assert_eq!(atelier_before.quality_quotes.len(), 3);
    assert_eq!(atelier_before.grade_quotes.len(), 6);
    let untouched = scope_footprint(h).await?;

    let mut points = [0; wheel_wire::WHEEL_SLOTS];
    points[14] = 1; // Sorcerer core slot15; within this level60 Character's budget.
    let save = wheel_wire::encode_wheel_request(&wheel_wire::WheelAllocationRequest {
        action: 1,
        occurrence: id(183),
        expected_revision: wheel_before.revision,
        points,
        vessels: Some([None; wheel_wire::WHEEL_VESSELS]),
    })
    .map_err(debug)?;
    let refused = wheel_wire::decode_wheel_reply(
        &send_atelier(
            owner,
            admitted,
            wheel_wire::COMMAND_TYPE_WHEEL_ALLOCATION,
            &save,
        )
        .await?,
    )
    .map_err(debug)?;
    assert!(
        refused.refused,
        "Atelier's paid action exhausts Wheel save/vessels too"
    );
    assert_eq!(
        (refused.revision, refused.points),
        (wheel_before.revision, wheel_before.points)
    );

    let gem = atelier_before.gems.first().ok_or("remaining gem")?.id;
    let lock = wire::encode_set_lock(&wire::SetLockRequest {
        occurrence: id(184),
        expected_revision: atelier_before.revision,
        gem,
        locked: true,
    })
    .map_err(debug)?;
    assert!(
        wire::decode_reply(
            &send_atelier(owner, admitted, wire::COMMAND_TYPE_ATELIER_SET_LOCK, &lock,).await?
        )
        .map_err(debug)?
        .refused,
        "lock shares the same fresh-mutation limit"
    );
    let paid = wire::encode_mutate(&wire::MutateRequest {
        occurrence: id(185),
        expected_revision: atelier_before.revision,
        mutation: wire::Mutation::Reveal { quality: 0 },
    })
    .map_err(debug)?;
    assert!(
        wire::decode_reply(
            &send_atelier(owner, admitted, wire::COMMAND_TYPE_ATELIER_MUTATE, &paid,).await?
        )
        .map_err(debug)?
        .refused,
        "a second affordable reveal must still wait"
    );
    assert_eq!(owner.owner_now().get(), 0);
    assert_eq!(
        scope_footprint(h).await?,
        untouched,
        "exhaustion must precede fee, custody and revision writes"
    );

    assert_eq!(
        send_atelier(
            owner,
            admitted,
            wire::COMMAND_TYPE_ATELIER_MUTATE,
            original_payload,
        )
        .await?,
        original_reply_bytes,
        "the immutable receipt is recognized before the closed gate"
    );
    assert_eq!(query_wheel(owner, admitted).await?, wheel_before);
    assert_eq!(query(owner, admitted).await?, atelier_before);
    assert_eq!(scope_footprint(h).await?, untouched);

    // Move the same existing clock to the accepted side of 490ms without sleeping.
    // The gate unit test separately pins the exact 489999/490000us boundary.
    owner.clock_origin = Instant::now()
        .checked_sub(Duration::from_millis(490))
        .ok_or("advance ExAction clock")?;
    let accepted = wheel_wire::decode_wheel_reply(
        &send_atelier(
            owner,
            admitted,
            wheel_wire::COMMAND_TYPE_WHEEL_ALLOCATION,
            &save,
        )
        .await?,
    )
    .map_err(debug)?;
    assert!(
        !accepted.refused,
        "the previously throttled occurrence has no committed refusal receipt"
    );
    assert_eq!(accepted.revision, wheel_before.revision + 1);
    assert_eq!(accepted.points, points);
    assert_eq!(accepted.vessels, Some([None; wheel_wire::WHEEL_VESSELS]));
    let accepted_bytes = wheel_wire::encode_wheel_reply(&accepted).map_err(debug)?;
    assert_eq!(
        send_atelier(
            owner,
            admitted,
            wheel_wire::COMMAND_TYPE_WHEEL_ALLOCATION,
            &save,
        )
        .await?,
        accepted_bytes
    );
    assert!(!query_wheel(owner, admitted).await?.refused);
    let current = query(owner, admitted).await?;
    assert!(!current.refused);

    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_millis(490))
        .ok_or("next fresh lock")?;
    let lock = wire::encode_set_lock(&wire::SetLockRequest {
        occurrence: id(184),
        expected_revision: current.revision,
        gem,
        locked: true,
    })
    .map_err(debug)?;
    let locked = wire::decode_reply(
        &send_atelier(owner, admitted, wire::COMMAND_TYPE_ATELIER_SET_LOCK, &lock).await?,
    )
    .map_err(debug)?;
    assert!(!locked.refused);
    assert_eq!(locked.revision, current.revision + 1);
    assert!(
        locked
            .gems
            .iter()
            .any(|value| value.id == gem && value.locked)
    );
    let paid_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_atelier_item_records WHERE occurrence=encode($1,'hex')::uuid",
    )
    .bind(id(180).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(paid_receipts, 1);
    Ok(())
}

async fn verify_refusals<'a>(
    h: &Harness,
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'a, '_, '_>,
    admitted: &mut AdmittedSession,
    free: &'a SpellPremiumCoordinator,
    selected: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::CommandStatus;
    use oteryn_protocol_oteryn::refusal_detail::{
        REFUSAL_DETAIL_FIELD, RefusalDetail as Reason, command_refusal_detail_selected,
    };
    use wire::v2;
    let detail_field = |reason: Reason| [(REFUSAL_DETAIL_FIELD as u8) << 3, reason as u8];
    assert_eq!(
        command_refusal_detail_selected(admitted.continuity.selected_capabilities.as_slice()),
        selected
    );
    let board = send_atelier(owner, admitted, v2::COMMAND_TYPE_ATELIER_V2_QUERY, &[]).await?;
    let initial = v2::decode_reply(&board).map_err(debug)?;
    assert!(!initial.refused);
    assert_eq!(v2::encode_reply(&initial).map_err(debug)?, board);
    let gem = initial
        .gems
        .iter()
        .find(|gem| gem.quality == 1 && !gem.locked)
        .ok_or("regular gem")?
        .id;
    let lock = |occurrence, expected_revision, locked| {
        v2::encode_set_lock(&wire::SetLockRequest {
            occurrence: id(occurrence),
            expected_revision,
            gem,
            locked,
        })
        .map_err(debug)
    };
    let bytes = send_atelier(
        owner,
        admitted,
        v2::COMMAND_TYPE_ATELIER_V2_SET_LOCK,
        &lock(180, initial.revision, true)?,
    )
    .await?;
    let locked = v2::decode_reply(&bytes).map_err(debug)?;
    assert!(!locked.refused);
    let footprint = scope_footprint(h).await?;
    let mutate = v2::encode_mutate(&v2::MutateRequest {
        occurrence: id(181),
        expected_revision: locked.revision,
        mutation: v2::Mutation::Dismantle { gem },
    })
    .map_err(debug)?;
    let replace = v2::encode_replace_vessel(&v2::ReplaceVesselRequest {
        occurrence: id(182),
        expected_wheel_revision: locked.wheel_revision + 1,
        slot: 0,
        gem: Some(gem),
    })
    .map_err(debug)?;
    let paid_refusal = v2::encode_reshape(&v2::ReshapeRequest {
        occurrence: id(186),
        expected_revision: locked.revision,
        gem,
        position: 1,
    })
    .map_err(debug)?;
    let mut boards = Vec::new();
    for (kind, payload, reason) in [
        (
            v2::COMMAND_TYPE_ATELIER_V2_MUTATE,
            &mutate,
            Reason::GemLocked,
        ),
        (
            v2::COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL,
            &replace,
            Reason::StaleRevision,
        ),
        (
            v2::COMMAND_TYPE_ATELIER_V2_RESHAPE,
            &paid_refusal,
            Reason::GemLocked,
        ),
    ] {
        advance_ex_action(owner)?;
        let bytes = send_atelier(owner, admitted, kind, payload).await?;
        boards.push((kind, payload, bytes, detail_field(reason)));
    }
    let missing = v2::encode_resolve(v2::ResolveReshape {
        offer: id(183),
        take: true,
    });
    let resolve = send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &missing).await?;
    let invalid =
        send_atelier_status(owner, admitted, v2::COMMAND_TYPE_ATELIER_V2_QUERY, &[0xff]).await?;
    assert_eq!(invalid.0, CommandStatus::Rejected);
    assert_eq!(scope_footprint(h).await?, footprint);
    let mut details = Vec::new();
    for (_, _, bytes, suffix) in &boards {
        let body = bytes.strip_suffix(suffix.as_slice()).unwrap_or(bytes);
        let reply = v2::decode_reply(body).map_err(debug)?;
        assert!(reply.refused);
        assert_eq!(reply.revision, locked.revision);
        assert_eq!(reply.wheel_revision, locked.wheel_revision);
        assert_eq!(v2::encode_reply(&reply).map_err(debug)?, body);
        details.push(bytes.len() - body.len());
    }
    let suffix = detail_field(Reason::InvalidRequest);
    let resolution = resolve.strip_suffix(suffix.as_slice()).unwrap_or(&resolve);
    assert_eq!(resolution, [1]);
    details.push(resolve.len() - resolution.len());
    assert!(invalid.1.is_empty() || invalid.1 == detail_field(Reason::InvalidRequest));
    details.push(invalid.1.len());
    assert_eq!(
        details,
        [if selected { 2 } else { 0 }; 5],
        "Atelier refusal details"
    );

    advance_ex_action(owner)?;
    let unlocked = v2::decode_reply(
        &send_atelier(
            owner,
            admitted,
            v2::COMMAND_TYPE_ATELIER_V2_SET_LOCK,
            &lock(184, locked.revision, false)?,
        )
        .await?,
    )
    .map_err(debug)?;
    assert!(!unlocked.refused);
    let unlocked_footprint = scope_footprint(h).await?;
    // Dismantle reports a typed refusal, but only paid Atelier actions and
    // Replace Vessel retain refusal receipts.
    for (kind, payload, recorded, _) in boards
        .into_iter()
        .filter(|(kind, ..)| *kind != v2::COMMAND_TYPE_ATELIER_V2_MUTATE)
    {
        assert_eq!(
            send_atelier(owner, admitted, kind, payload).await?,
            recorded,
            "replay preserves the original board and negotiated detail after a live change"
        );
    }
    assert_eq!(scope_footprint(h).await?, unlocked_footprint);
    advance_ex_action(owner)?;
    let reshape = v2::encode_reshape(&v2::ReshapeRequest {
        occurrence: id(185),
        expected_revision: unlocked.revision,
        gem,
        position: 1,
    })
    .map_err(debug)?;
    let paid = send_atelier(
        owner,
        admitted,
        v2::COMMAND_TYPE_ATELIER_V2_RESHAPE,
        &reshape,
    )
    .await?;
    let (mut paid_board, offer) = v2::decode_choice_reply(&paid).map_err(debug)?;
    assert!(!paid_board.refused);
    let offer = offer.ok_or("paid reshape offer")?;
    let footprint = scope_footprint(h).await?;
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = Some(free);
    let replay = send_atelier(
        owner,
        admitted,
        v2::COMMAND_TYPE_ATELIER_V2_RESHAPE,
        &reshape,
    )
    .await?;
    paid_board.premium = false;
    assert_eq!(
        replay,
        v2::encode_choice_reply(&paid_board, Some(&offer)).map_err(debug)?
    );
    assert_eq!(scope_footprint(h).await?, footprint);
    owner.premium_coordinator = premium;
    let keep = v2::encode_resolve(v2::ResolveReshape {
        offer: offer.id,
        take: false,
    });
    for _ in 0..2 {
        assert_eq!(
            send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &keep).await?,
            [0]
        );
    }
    Ok(())
}
