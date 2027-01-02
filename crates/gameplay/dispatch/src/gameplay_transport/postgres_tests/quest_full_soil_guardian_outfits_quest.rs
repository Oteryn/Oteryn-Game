//! Fandom Soil Guardian Outfits Quest/Spoiler. Only the crystalline tokens are bought
//! elsewhere. Gnomally supplies both direct vouchers and the package that rolls MA2.
use super::fixture::{Harness, debug, id};
use super::qengine_rewards_fixtures::wire_reward;
use super::qengine_voucher_stories_fixtures::{mask, mint_at, quantity, use_native};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_object::UseDisposition,
    world_spatial_entities::EntityRef,
};
use std::time::Instant;

const NAME: &str = "soil_guardian_outfits_full_journey";
const QUEST: &str = "oteryn:quest.soil_guardian_outfits_quest";
const OUTFIT: &str = "oteryn:outfit.soil_guardian";
const GNOMALLY: &str = "oteryn:npc.gnomally";

fn start() -> TestResult<Position> {
    let source: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/world/npc-placements/placements-00000-00055.json"),
    )?)?;
    let cell = &source["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|row| row["npc"] == GNOMALLY)
        .ok_or("Gnomally placement")?["cell"];
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value::<u16>(cell["y"].clone())? + 1,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

#[test]
fn soil_guardian_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario(
                start()?,
                None,
                true,
                16,
                |owner, admitted, h| Box::pin(play(owner, admitted, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

// The script-only quest has no journal track. Its stages are account unlocks.
async fn stage(h: &Harness, grants: i64) -> TestResult {
    let actual: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_appearance_unlock_receipts
          WHERE account_id=encode($1,'hex')::uuid AND source_kind='item_action'),
          (SELECT count(*) FROM game_account_achievements
          WHERE account_id=encode($1,'hex')::uuid AND achievement_key='oteryn:achievement/funghitastic')"
    ).bind(id(40).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(actual, (grants, i64::from(grants == 3)));
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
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
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let table = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let [npc] =
        super::classic_quests_fixtures::install_published(owner, admitted, [GNOMALLY], &table)
            .await?;
    let callbacks = reward_callbacks::load().map_err(debug)?;
    let at = start()?;
    let mut ordinal = 600;
    stage(h, 0).await?;
    // Crystal 201189f8 gnomally.lua:76,81,92. Buy a second cape voucher for
    // an independent duplicate USE after completion.
    for (suffix, token, price, item, before) in [
        ("soil-guardian-base", 16129, 20, 16252, 0),
        ("soil-guardian-first", 16128, 70, 16253, 1),
        ("gnomish-supply", 16128, 2, 15698, 2),
        ("soil-guardian-first", 16128, 70, 16253, 3),
    ] {
        let key = format!("oteryn:quest-reward/l9-{suffix}");
        let trade = callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or("Gnomally exchange")?;
        assert_eq!(trade.npc, GNOMALLY);
        if item != 15698 {
            assert_eq!(trade.quest, QUEST);
        }
        assert_eq!(trade.take.len(), 1);
        assert_eq!(trade.take[0].item, format!("oteryn:item.tibia.i{token}"));
        assert_eq!(trade.take[0].count, price);
        if before == 0 {
            assert_eq!(
                wire_reward(owner, admitted, npc, trade, false).await?.0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(quantity(h, item).await?, 0);
        }
        mint_at(owner, admitted, token, price, &mut ordinal, at).await?;
        assert_eq!(quantity(h, token).await?, i64::from(price));
        if item == 15698 {
            use super::classic_quests_fixtures::talk;

            // Crystal 201189f8 gnomally.lua:76,123 and items.xml:33637.
            talk(owner, admitted, npc, 949_990, "hi").await?;
            let quote = talk(owner, admitted, npc, 949_991, "supply").await?;
            assert_eq!(
                quote,
                ["Do you want to trade a gnomish supply package for 2 minor tokens?"]
            );
            talk(owner, admitted, npc, 949_992, "no").await?;
            assert_eq!(quantity(h, token).await?, i64::from(price));
            assert_eq!(quantity(h, item).await?, 0);
        }
        assert_eq!(
            wire_reward(owner, admitted, npc, trade, false).await?.0,
            NpcIntentDisposition::Ok
        );
        assert_eq!(quantity(h, token).await?, 0);
        assert_eq!(quantity(h, item).await?, 1);
        stage(h, before).await?;
        let voucher = if item == 15698 {
            open_package(owner, admitted, h, npc).await?;
            stage(h, 2).await?;
            16254
        } else {
            item
        };
        if before == 0 {
            let premium = owner.premium_coordinator.take();
            use_native(owner, admitted, voucher, UseDisposition::PremiumRequired).await?;
            owner.premium_coordinator = premium;
            assert_eq!(quantity(h, voucher).await?, 1);
            stage(h, 0).await?;
        }
        use_native(owner, admitted, voucher, UseDisposition::Committed).await?;
        // Duplicate USE commits refusal feedback without consuming the voucher.
        assert_eq!(quantity(h, voucher).await?, i64::from(before == 3));
        mask(
            owner,
            admitted,
            OUTFIT,
            [0, 1, 3, 3][usize::try_from(before)?],
        )
        .await?;
        stage(h, (before + 1).min(3)).await?;
    }
    let refused: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_consume_transform_records
         WHERE game_session_id=encode($1,'hex')::uuid AND recipe='oteryn:item-cosmetic.i16253.v1'
         AND effects #>> '{cosmetic,consumed}' = 'false'
         AND effects #>> '{cosmetic,feedback}' = 'You already own this outfit part.'",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(refused, 1);
    eprintln!("Soil Guardian: MB, MA1, package MA2, Funghitastic and duplicate refusal verified");
    Ok(())
}

async fn open_package(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
) -> TestResult {
    assert_eq!(quantity(h, 16254).await?, 0);
    let source: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE i.definition_production_key='oteryn:item.tibia.i15698'",
    )
    .fetch_one(&h.pool)
    .await?;
    let definition = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i15698".into(),
        revision_ref: "definition-r1".into(),
    };
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let wanted = "oteryn:item.tibia.i16254";
    let first = admitted.continuity.next_command_id;
    let witness = (first..first + 10000)
        .find(|command| {
            let draw = oteryn_gameplay_items::reward_bag::reward_bag_draw(
                *admitted.game_session_id.as_bytes(),
                *command,
                *source.as_bytes(),
            );
            oteryn_gameplay_items::reward_bag::reward_bag_conversion(native, &definition, draw)
                .is_some_and(|plan| {
                    plan.outputs
                        .iter()
                        .any(|(item, count)| item.production_key == wanted && *count == 1)
                })
        })
        .ok_or("reachable unchanged source rare-voucher draw")?;
    // Advance through real harmless NPC commands. Never rewrite a bag
    // identity, skip command admission or change a production probability.
    while admitted.continuity.next_command_id < witness {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let command = admitted.continuity.next_command_id;
        let payload = oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(
            &oteryn_protocol_oteryn::npc_service::NpcTalkIntent {
                npc_actor: npc,
                text: "hi".into(),
            },
        )
        .map_err(debug)?;
        super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 7, payload).await?;
        assert_eq!(
            admitted.continuity.next_command_id,
            command + 1,
            "ordinary admitted witness command"
        );
    }
    use_native(owner, admitted, 15698, UseDisposition::Committed).await?;
    assert_eq!(
        quantity(h, 15698).await?,
        0,
        "package consumed exactly once, including literal replay"
    );
    assert_eq!(
        quantity(h, 16254).await?,
        1,
        "rare voucher came from ordinary package USE, not a fixture MINT"
    );
    Ok(())
}
