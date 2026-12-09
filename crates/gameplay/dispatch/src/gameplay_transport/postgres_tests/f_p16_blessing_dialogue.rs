use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id, pvp_source_death_fixture};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::npc_paid_travel_fixtures::{line, talk};
use super::rotten_blood_progression_fixtures::{current, place_npc};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::domain::CharacterId;
use crate::durability::character_death::PublicDeathCause;
use crate::durability::item_fee_burn::test_support::item;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::{
    COMMAND_TYPE_BLESSINGS_HOLDINGS, decode_holdings,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use std::sync::atomic::Ordering::Relaxed;

const TWIST: &str = "oteryn:blessing.twist_of_fate";
const REGULAR: &str = "oteryn:blessing.the_spiritual_shielding";
const PROMPT: &str = "Do you want to buy Twist of Fate at the price for your current level?";

#[derive(Clone, Copy)]
enum Scenario {
    PurchaseAndDeath,
    LostAcknowledgement,
    Expired,
    MismatchedFence,
    Closed,
    PremiumRequired,
    Price { level: i64, fee: i64 },
}

#[test]
fn f_p16_npc_twist_is_spent_on_pvp_death_and_same_session_keeps_regular_blessing() -> TestResult {
    run(
        "f_p16_npc_twist_is_spent_on_pvp_death_and_same_session_keeps_regular_blessing",
        Scenario::PurchaseAndDeath,
    )
}

#[test]
fn f_p16_reconnect_fences_lost_purchase_ack_and_replays_after_death_without_restoring_twist()
-> TestResult {
    run(
        "f_p16_reconnect_fences_lost_purchase_ack_and_replays_after_death_without_restoring_twist",
        Scenario::LostAcknowledgement,
    )
}

#[test]
fn f_p16_expired_blessing_quote_refuses_without_charging() -> TestResult {
    run(
        "f_p16_expired_blessing_quote_refuses_without_charging",
        Scenario::Expired,
    )
}

#[test]
fn f_p16_mismatched_blessing_quote_fence_refuses_without_charging() -> TestResult {
    run(
        "f_p16_mismatched_blessing_quote_fence_refuses_without_charging",
        Scenario::MismatchedFence,
    )
}

#[test]
fn f_p16_closed_dialogue_cannot_confirm_blessing_purchase() -> TestResult {
    run(
        "f_p16_closed_dialogue_cannot_confirm_blessing_purchase",
        Scenario::Closed,
    )
}

#[test]
fn f_p16_premium_blessing_requires_current_premium_at_confirmation() -> TestResult {
    run(
        "f_p16_premium_blessing_requires_current_premium_at_confirmation",
        Scenario::PremiumRequired,
    )
}

#[test]
fn f_p16_twist_fee_keeps_the_level_30_floor() -> TestResult {
    // https://tibia.fandom.com/wiki/Twist_of_Fate — 2,000 gold through level 30.
    run(
        "f_p16_twist_fee_keeps_the_level_30_floor",
        Scenario::Price {
            level: 30,
            fee: 2_000,
        },
    )
}

#[test]
fn f_p16_twist_fee_stays_capped_above_level_270() -> TestResult {
    // https://tibia.fandom.com/wiki/Twist_of_Fate — 50,000 gold from level 270 onward.
    run(
        "f_p16_twist_fee_stays_capped_above_level_270",
        Scenario::Price {
            level: 271,
            fee: 50_000,
        },
    )
}

fn run(name: &'static str, scenario: Scenario) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (content, pin) = activated_with_loot_tables(world, None);
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let dependencies = Dependencies::with_content(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let h = Harness::create_with_admission_seed(admin, "f_p16_dialogue", true, false).await?;
        let result: TestResult = async {
            use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
            use crate::gameplay_transport::connection::ControlLossResult;
            let lose_ack = matches!(scenario, Scenario::LostAcknowledgement);
            let recovery = if lose_ack {
                prepare_owned_session(&h).await?;
                Some(RecoverySource::start(&h).await?)
            } else {
                prepare_current_session(&h).await?;
                None
            };
            seed_world_policy(&h, 2).await?;
            let price_level = match scenario {
                Scenario::Price { level, .. } => Some(level),
                _ => None,
            };
            seed(&h, price_level).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut owner = dependencies.owner(&h, &authority);
            if let Some(source) = &recovery {
                owner.evidence = &source.evidence;
            }
            owner.active_generation = Some(content.active().ok_or("active content")?);
            let premium = SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
            owner.premium_coordinator = Some(&premium);
            let session = dependencies.admitted.game_session_id;
            owner.admit_premium(id(40), session);
            owner.states.test_owner_time.store(1, Relaxed);
            owner.runtime.lock().await.initialize_first_entry_position(dependencies.actor).map_err(debug)?;
            dependencies.initialize(&owner).await;
            let (npc_key, keyword, expected_prompt) = if matches!(scenario, Scenario::PremiumRequired) {
                ("oteryn:npc.eremo", "wisdom", "Do you want to buy The Wisdom of Solitude at the price for your current level?")
            } else {
                ("oteryn:npc.quentin", "twist of fate", PROMPT)
            };
            let npc = place_npc(&owner, dependencies.actor, session, npc_key).await?;
            let use_wire = matches!(scenario, Scenario::PurchaseAndDeath);
            if !use_wire && !lose_ack {
                talk(&owner, &dependencies, npc, 1, "hi").await?;
                let quote = talk(&owner, &dependencies, npc, 2, keyword).await?;
                assert_eq!(line(&quote), expected_prompt);
                assert!(!quote.inventory_changed);
            }

            let mut fence = current(&owner, session).await?.item_fence();
            match scenario {
                Scenario::Expired => owner.states.test_owner_time.store(30_000_001, Relaxed),
                Scenario::MismatchedFence => fence.character_lease_generation += 1,
                Scenario::Closed => {
                    let goodbye = talk(&owner, &dependencies, npc, 3, "bye").await?;
                    assert_eq!(
                            goodbye.conversation.ok_or("closed dialogue reply")?.open,
                        None
                    );
                    owner.states.test_owner_time.store(1_000_001, Relaxed);
                }
                _ => {}
            }

            let command = UseCommand { game_session_id: session, command_id: if lose_ack { 3 } else { 4 }, item_fence: Some(fence) };
            let confirmation = owner.npc_talk(
                dependencies.actor,
                command,
                NpcTalkIntent { npc_actor: npc, text: "yes".into() },
            );
            let mut admitted = dependencies.admitted;
            admitted.item_fence = Some(fence);
            admitted.continuity.connection_generation = fence.connection_generation.get();
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let paid = if use_wire {
                purchase_on_wire(&owner, &mut admitted, npc, None).await?;
                true
            } else if lose_ack {
                purchase_on_wire(&owner, &mut admitted, npc, Some(&h)).await?;
                super::maintain_ready(owner.root).await?;
                assert_eq!(
                    owner.lose_control_for_cause(admitted, std::time::Duration::ZERO, None).await,
                    ControlLossResult::Recorded
                );
                admitted = resume_same_session(
                    &owner, session, &RecoverySource::token(7)?, 10,
                    admitted.continuity.selected_capabilities.as_slice(),
                ).await?;
                assert_eq!(admitted.game_session_id, session);
                assert_eq!(admitted.continuity.connection_generation, fence.connection_generation.get() + 1);
                let stale = owner.resume_npc_bank(dependencies.actor, command).await.ok_or("fenced confirmation")?;
                assert!(stale.unknown);
                assert!(!stale.inventory_changed);
                true
            } else {
                let answer = confirmation.await;
                assert!(!answer.unknown);
                let (disposition, reply, paid) = match scenario {
                    Scenario::PurchaseAndDeath | Scenario::LostAcknowledgement | Scenario::Price { .. } => (NpcIntentDisposition::Ok, "You have received the blessing.", true),
                    Scenario::Expired | Scenario::MismatchedFence => (NpcIntentDisposition::Ok, "The offer has expired.", false),
                    Scenario::Closed => (NpcIntentDisposition::NoConversation, "", false),
                    Scenario::PremiumRequired => (NpcIntentDisposition::Ok, "You need current Premium for this service.", false),
                };
                assert_eq!(answer.disposition, disposition);
                assert_eq!(line(&answer), reply);
                assert_eq!(answer.inventory_changed, paid);
                paid
            };

            let fees: Vec<i64> = sqlx::query_scalar("SELECT fee_gold_units FROM game_item_fee_burns").fetch_all(&h.pool).await?;
            let bought: Vec<String> = sqlx::query_scalar("SELECT unnest(blessing_keys) FROM game_character_npc_purchase_receipts").fetch_all(&h.pool).await?;
            let held: Vec<String> = sqlx::query_scalar("SELECT blessing_key FROM game_character_blessings ORDER BY blessing_key").fetch_all(&h.pool).await?;
            if paid {
                // https://tibia.fandom.com/wiki/Twist_of_Fate — level 50 costs 6,000 gold.
                let expected_fee = match scenario {
                    Scenario::Price { fee, .. } => fee,
                    _ => 6_000,
                };
                assert_eq!(fees, [expected_fee]);
                assert_eq!(purse(&h).await?, 50_000 - expected_fee);
                assert_eq!(bought, [TWIST]);
                assert_eq!(held, [REGULAR, TWIST]);
                if matches!(scenario, Scenario::Price { .. }) {
                    return Ok(());
                }
                if use_wire {
                    let (status, bytes) = exchange(&owner, &mut admitted, 4, COMMAND_TYPE_BLESSINGS_HOLDINGS, &[]).await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    capture("holdings_before_death", &bytes)?;
                    let (status, bytes) = exchange(&owner, &mut admitted, 5, 388, &[134]).await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    capture("protection_before_death", &bytes)?;
                }
                pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
                sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
                    .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
                pvp_source_death_fixture::seed_ledger(&h.pool, 41, 60, true, Some(1), "0 seconds").await?;
                let mut request = death_request(90)?;
                request.held_blessings = held;
                request.public_cause = Some(PublicDeathCause::Player { character_id: id(60) });
                request.pvp_contributors = vec![PvpDeathContributor {
                    character_id: CharacterId::from_bytes(id(60)).map_err(debug)?,
                    kind: PvpContributorKind::Damage,
                    unjustified: true,
                }];
                let current = current(&owner, session).await?;
                let death = owner.settle_source_player_death(current, request, None, None).await.map_err(debug)?;
                assert_eq!(death.blessings_before, [REGULAR, TWIST]);
                assert_eq!(death.blessings_after, [REGULAR]);
                if lose_ack {
                    let retry = UseCommand { item_fence: Some(current.item_fence()), ..command };
                    for _ in 0..2 {
                        let replay = owner.resume_npc_bank(dependencies.actor, retry).await.ok_or("retained blessing reply")?;
                        assert!(!replay.unknown);
                        assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
                        assert_eq!(line(&replay), "You have received the blessing.");
                    }
                    let counts: (i64, i64, i64) = sqlx::query_as(
                        "SELECT (SELECT count(*) FROM game_item_fee_burns),
                                (SELECT count(*) FROM game_character_npc_purchase_receipts),
                                (SELECT count(*) FROM game_character_death_receipts)"
                    ).fetch_one(&h.pool).await?;
                    assert_eq!(counts, (1, 1, 1));
                    assert_eq!(purse(&h).await?, 44_000);
                }
                let mut after_death = current;
                after_death.expected_character_revision = death.committed_character_revision;
                assert!(owner.root.consume_pending_respawn(
                    owner.character, owner.holder, after_death, Some(death.occurrence)
                ).await.map_err(debug)?.is_some());
                admitted.item_fence = Some(current.item_fence());
                admitted.continuity.connection_generation = current.connection_generation.get();
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let number = admitted.continuity.next_command_id;
                let (status, bytes) = exchange(&owner, &mut admitted, number, COMMAND_TYPE_BLESSINGS_HOLDINGS, &[]).await?;
                assert_eq!(status, CommandStatus::Accepted);
                if use_wire {
                    capture("holdings_after_death", &bytes)?;
                    let (status, details) = exchange(&owner, &mut admitted, number + 1, 388, &[134]).await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    capture("protection_after_death", &details)?;
                    capture_relogin_snapshot(&owner, admitted).await?;
                }
                let holdings = decode_holdings(&bytes).ok_or("holdings reply")?;
                assert_eq!(holdings.len(), 8);
                for holding in holdings {
                    assert_eq!((holding.held, holding.store_copies), (holding.key == REGULAR, 0), "{}", holding.key);
                }
            } else {
                assert!(fees.is_empty());
                assert!(bought.is_empty());
                assert_eq!(held, [REGULAR]);
                assert_eq!(purse(&h).await?, 50_000);
            }
            Ok(())
        }.await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn seed(h: &Harness, price_level: Option<i64>) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    if let Some(level) = price_level {
        sqlx::query("UPDATE game_character_progression_state SET level=$2 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).bind(level).execute(&mut *tx).await?;
    }
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "{}{}",
        item(70, "oteryn:item.tibia.i2854", "definition-r1", 1),
        item(72, "oteryn:item.tibia.i3043", "definition-r1", 5),
    )))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,$2,'fixture')")
        .bind(id(41).as_slice()).bind(REGULAR).execute(&mut *tx).await?;
    tx.commit().await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now())")
        .execute(&h.pool)
        .await?;
    Ok(())
}

async fn seed_world_policy(h: &Harness, world_type: i16) -> TestResult {
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'f-p16')")
        .bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;
    Ok(())
}

#[test]
fn f_p16_death_forecast_matches_world_skull_level_and_blessing_loss_matrix() -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character::protection::Consumption::{Regular, Twist};

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_p16_forecast", true, false).await?;
        let result: TestResult = async {
            prepare_current_session(&h).await?;
            super::atelier_fixtures::fixture::eligible(&h.pool).await?;
            seed_world_policy(&h, 1).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let fence = current(&owner, deps.admitted.game_session_id).await?;
            let regular = [
                REGULAR,
                "oteryn:blessing.the_embrace_of_tibia",
                "oteryn:blessing.the_fire_of_the_suns",
                "oteryn:blessing.the_spark_of_the_phoenix",
                "oteryn:blessing.the_wisdom_of_solitude",
                "oteryn:blessing.blood_of_the_mountain",
                "oteryn:blessing.heart_of_the_mountain",
            ];
            // https://www.tibia.com/gameguides/?subtopic=manual&section=characters
            // §5.1.11 gives the blessing reductions. The Oteryn 2026-10-29
            // ruling applies them to a full Tibia level span.
            // https://tibia.fandom.com/wiki/Twist_of_Fate gives consumption priority.
            //
            // Each outcome gives XP lost, blessing consumption, and the equipment
            // and container loss probabilities in per mille.
            let cases = [
                ((1_i16, 30_i64, 0_u8, false, false), (40_700, Regular, 100, 1_000), None),
                ((2, 50, 1, true, false), (108_284, Regular, 70, 700), Some((108_284, Twist, 70, 700))),
                ((2, 50, 5, true, true), (70_620, Regular, 1_000, 1_000), Some((70_620, Regular, 1_000, 1_000))),
                ((3, 120, 7, true, false), (308_968, Regular, 0, 0), Some((308_968, Twist, 0, 0))),
                ((4, 50, 1, false, false), (108_284, Regular, 70, 700), Some((110_273, Regular, 70, 700))),
                ((5, 23, 7, false, true), (10_208, Regular, 1_000, 1_000), Some((18_560, Regular, 0, 0))),
            ];
            let outcome = |row: oteryn_protocol_oteryn::cyclopedia_character::protection::Scenario| {
                assert!(!row.amulet_consumed);
                (row.experience_lost, row.consumption, row.equipment_per_mille, row.container_per_mille)
            };
            for (label @ (world, level, count, twist, skull), pve, pvp) in cases {
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query("UPDATE game_spell_field_world_policies SET world_type=$1")
                    .bind(world).execute(&mut *tx).await?;
                sqlx::query("UPDATE game_character_progression_state SET level=$1,total_experience=100000000")
                    .bind(level).execute(&mut *tx).await?;
                sqlx::query("DELETE FROM game_character_blessings").execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) SELECT encode($1,'hex')::uuid,k,'fixture' FROM unnest($2::text[]) k")
                    .bind(id(41).as_slice()).bind(&regular[..usize::from(count)]).execute(&mut *tx).await?;
                if twist {
                    sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,$2,'fixture')")
                        .bind(id(41).as_slice()).bind(TWIST).execute(&mut *tx).await?;
                }
                sqlx::query("DELETE FROM game_character_pvp_state").execute(&mut *tx).await?;
                if skull {
                    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,clock_timestamp()+interval '1 day')")
                        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
                }
                tx.commit().await?;
                let forecast = h.root.read_death_forecast(&authority, &h.node, fence, false).await.map_err(debug)?;
                assert_eq!(forecast.level, u32::try_from(level)?);
                assert_eq!((forecast.regular_blessings, forecast.twist, forecast.red_or_black), (count, twist, skull), "{label:?}");
                assert_eq!(outcome(forecast.pve), pve, "{label:?}");
                assert_eq!(forecast.pvp.map(outcome), pvp, "{label:?}");
            }
            Ok(())
        }.await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_p16_death_forecast_matches_world_skull_level_and_blessing_loss_matrix"
        );
        Ok(())
    })
}

async fn purchase_on_wire(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    npc: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    lose_ack: Option<&Harness>,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{self as wire, MessageType, npc_service};
    use tokio::io::AsyncWriteExt;

    let requested = [3, 4, 6, 199, 382, 503, 584, 629];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &requested)
            .ok_or("purchase capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        requested
    );
    let before = *admitted;
    let generation = before.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let body = super::e2e_eqp_wire::read_snapshot_body(&mut client, generation).await?;
        if lose_ack.is_none() {
            capture("startup", &body)?;
        }
        for (id, text, reply, capture_name) in [
            (1, "hi", None, "greeting"),
            (2, "twist of fate", Some(PROMPT), "quote"),
            (
                3,
                "yes",
                Some("You have received the blessing."),
                "purchase",
            ),
        ] {
            let payload = npc_service::encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            write_frame(
                &mut client,
                &wire::encode_client_command(
                    generation,
                    &wire::ClientCommandValue {
                        command_id: id,
                        command_type: npc_service::COMMAND_TYPE_NPC_TALK_INTENT,
                        payload: &payload,
                    },
                )
                .map_err(debug)?,
            )
            .await?;
            if let Some(h) = lose_ack.filter(|_| id == 3) {
                // Wait for visibility from an independent connection, then discard the
                // transport and its unread reply before any acknowledgement is applied.
                while !sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM game_character_npc_purchase_receipts)",
                )
                .fetch_one(&h.pool)
                .await?
                {
                    tokio::task::yield_now().await;
                }
                drop(client);
                return Ok(());
            }
            let (mut accepted, mut dialogue, mut inventory) = (false, false, id != 3);
            while !(accepted && dialogue && inventory) {
                let frame = read_frame(&mut client).await?;
                let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result =
                            wire::decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(
                            (result.command_id, result.status),
                            (id, CommandStatus::Accepted)
                        );
                        assert_eq!(
                            npc_service::decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok
                        );
                        accepted = true;
                    }
                    MessageType::StateDelta => {
                        let delta = wire::decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == npc_service::STATE_DOMAIN_NPC_CONVERSATION && accepted
                        {
                            let value = npc_service::decode_npc_conversation(delta.payload)
                                .map_err(debug)?;
                            assert_eq!(
                                value.open,
                                Some((npc, npc_service::NpcConversationState::Open))
                            );
                            if let Some(reply) = reply {
                                assert_eq!(value.lines, [reply]);
                            }
                            if lose_ack.is_none() {
                                capture(capture_name, delta.payload)?;
                            }
                            dialogue = true;
                        }
                        if delta.domain_id == 9 && id == 3 {
                            capture("purse_after", delta.payload)?;
                            inventory = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result?;
    let current = match end {
        ConnectionEnd::AdmittedThenDisconnected(current) => current,
        ConnectionEnd::AdmittedThenClosed(current, _) if lose_ack.is_some() => current,
        _ => return Err(format!("purchase wire ended {end:?}").into()),
    };
    *admitted = current;
    Ok(())
}

async fn capture_relogin_snapshot(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use tokio::io::AsyncWriteExt;

    if std::env::var_os("OTERYN_F_P16_CAPTURE_DIR").is_none() {
        return Ok(());
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let body = super::e2e_eqp_wire::read_snapshot_body(
            &mut client,
            admitted.continuity.connection_generation,
        )
        .await?;
        capture("relogin", &body)?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result
}

async fn purse(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(i.quantity * CASE i.definition_production_key
             WHEN 'oteryn:item.tibia.i3031' THEN 1
             WHEN 'oteryn:item.tibia.i3035' THEN 100
             WHEN 'oteryn:item.tibia.i3043' THEN 10000
             ELSE 0 END),0)::bigint
           FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
          WHERE e.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

fn capture(name: &str, payload: &[u8]) -> TestResult {
    if let Some(directory) = std::env::var_os("OTERYN_F_P16_CAPTURE_DIR") {
        std::fs::write(std::path::Path::new(&directory).join(name), payload)?;
    }
    Ok(())
}
