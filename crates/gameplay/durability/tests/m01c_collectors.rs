//! Collector delivery uses the production revision slot and reward/MINT transaction.
//! Native movement/death capture is supplied by registered receiver fixtures.
#![cfg(feature = "test-support")]
use oteryn_gameplay_character_recovery_fence as character_recovery_fence;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
#[allow(dead_code, reason = "reuse the existing canonical PostgreSQL harness")]
#[path = "../../../../apps/game-server/tests/support/bestiary_postgres_harness.rs"]
mod bestiary_postgres_harness;
#[allow(dead_code, reason = "reuse the native backpack and weight fixture")]
#[path = "../../../../apps/game-server/tests/support/engitem_reward_fixture.rs"]
mod reward_fixture;
use bestiary_postgres_harness as f;
use durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use durability::reward_claim_mint::QuestRewardAdmission;
use std::sync::Arc;

struct Premium([u8; 16]);
use durability::npc_purchase::{
    NpcPurchaseGate, NpcPurchaseRequest, PurchaseOutcome, PurchaseService, QuestBlessingOffer,
};
impl NpcPurchaseGate for Premium {
    async fn authorize(
        &self,
        _: &mut durability::item_mint_audit::Type2Transaction<'_>,
        account: [u8; 16],
        _: &PurchaseService,
    ) -> Result<bool, durability::DurabilityError> {
        Ok(account == self.0)
    }
    async fn authorize_quest_premium(
        &self,
        _: &mut durability::item_mint_audit::Type2Transaction<'_>,
        account: [u8; 16],
    ) -> Result<bool, durability::DurabilityError> {
        Ok(account == self.0)
    }
}

impl durability::quest_state::grizzly::GrizzlyPremiumGate for Premium {
    async fn task_permitted(
        &self,
        _tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account: [u8; 16],
    ) -> Result<bool, durability::DurabilityError> {
        Ok(account == self.0)
    }
}

// The reward owner independently checks the locked account's premium entitlement.
// Supply the same account-specific fixture authority to both production interfaces.
struct PremiumWeights<'a> {
    inner: reward_fixture::Weights<'a>,
    account: [u8; 16],
}
impl durability::item_transfer::ItemWeightLookup for PremiumWeights<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.inner.generation_digest()
    }
    fn wheel_premium_current(&self, account: [u8; 16]) -> bool {
        account == self.account
    }
    fn weight_of(
        &self,
        definition: &durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, durability::item_transfer::ItemWeightRefused> {
        self.inner.weight_of(definition)
    }
}

#[test]
fn m01c_pilgrimage_collector_delivers_twenty_platinum_once_postgres() -> f::TestResult {
    let Some(admin) = f::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            f::runtime()
                .map_err(f::debug)?
                .block_on(async {
                    let started = std::time::Instant::now();
                    let h = f::Harness::create(admin, "questpc3_m01c_collectors", true).await?;
                    let result = pilgrimage(&h).await;
                    h.cleanup().await?;
                    result?;
                    assert!(started.elapsed().as_secs_f64() > 0.01);
                    eprintln!(
                        "M01C_COLLECTOR POSTGRES_CASE_COMPLETED duration_ms={} success=true",
                        started.elapsed().as_millis()
                    );
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(f::debug)
        })?
        .join()
        .map_err(|_| "collector PostgreSQL thread")?
        .map_err(Into::into)
}

async fn pilgrimage(h: &f::Harness) -> f::TestResult {
    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        version,
        oteryn_gameplay_durability::CANONICAL_POSTGRES_SERVER_VERSION_NUM
    );
    eprintln!("M01C_COLLECTOR POSTGRES_CONNECTED version={version}");
    let (controller, _) =
        oteryn_gameplay_content::content::native_gameplay::test_support::activated_with_loot_tables(
            f::scope()?.world_id(),
            None,
        );
    let native = controller
        .active()
        .and_then(|a| a.native_gameplay())
        .ok_or("native content")?;
    let weights = reward_fixture::Weights(native);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(f::id(f::WORLD).as_slice()).bind(f::id(f::CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(f::id(f::WORLD).as_slice()).bind(f::id(f::CHANNEL).as_slice()).bind(native.source_digest().as_slice()).bind([2_u8;32].as_slice()).bind([3_u8;32].as_slice()).execute(&h.pool).await?;
    let seal = h.recovery.seal_current().map_err(f::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(f::debug)?;
    reward_fixture::equip_backpack(h, &authority, native, &weights).await?;
    let catalogue = Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(f::debug)?
            .catalogue()
            .clone(),
    );
    assert!(
        catalogue
            .transition("oteryn:quest-reward/m01c-pilgrimage-s8")
            .is_some(),
        "production collector must be registered"
    );
    let account:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(f::id(f::CHARACTER).as_slice()).fetch_one(&h.pool).await?;
    let premium = Premium(account.try_into().map_err(|_| "account UUID")?);
    let weights = PremiumWeights {
        inner: weights,
        account: premium.0,
    };
    let sequencer = durability::character_revision_sequencer::CharacterRevisionSequencer::new();
    let mut slot = sequencer.acquire(f::fence(1)?.character_id).await;
    let admission = QuestRewardAdmission {
        selected_fish: None,
        native,
        weights: &weights,
        fee_payment: None,
        actor_conditions: None,
        carried_use: None,
        creature_use: None,
        peer_use: None,
    };
    let request = |stage: u8, command: u64| -> f::TestResult<QuestTransitionRequest> {
        Ok(QuestTransitionRequest {
            transition_key: format!("oteryn:quest-reward/m01c-pilgrimage-s{stage}"),
            cause: QuestCause::Command(reward_fixture::command(command)?),
        })
    };
    let early = slot
        .commit_quest_reward(
            &h.root,
            &authority,
            &h.node,
            f::fence(1)?,
            request(8, 20000)?,
            Arc::clone(&catalogue),
            admission,
            &premium,
        )
        .await
        .map_err(f::debug)?;
    assert!(
        matches!(early, QuestTransitionOutcome::Refused(_)),
        "early collector must refuse"
    );
    let character = f::id(f::CHARACTER);
    let (bag,level):(Vec<u8>,i64)=sqlx::query_as("SELECT uuid_send(b.item_instance_id),s.level FROM game_item_container_slots b JOIN game_character_progression_state s USING(character_id) WHERE b.character_id=encode($1,'hex')::uuid").bind(character.as_slice()).fetch_one(&h.pool).await?;
    let backpack: [u8; 16] = bag.try_into().map_err(|_| "backpack UUID")?;
    let blessings =
        oteryn_gameplay_content::content::blessing_catalogue::BlessingCatalogue::load()?;
    let purchase = |stage: u8, index: u8| -> f::TestResult<NpcPurchaseRequest> {
        let transition = format!("oteryn:quest-reward/m01c-pilgrimage-s{stage}");
        let callback = catalogue
            .authored_bindings()
            .ok_or("bindings")?
            .reward_callbacks()
            .find(|c| c.key == transition)
            .ok_or("visit")?;
        let terms = callback.blessing_purchase.as_ref().ok_or("price")?;
        let price = if let Some(b) = blessings
            .blessings
            .iter()
            .find(|b| b.service == terms.service)
        {
            b.price(u32::try_from(level)?) - terms.discount_gold
        } else {
            0
        };
        Ok(NpcPurchaseRequest {
            command: reward_fixture::command(20100 + u64::from(index))?,
            occurrence: f::id(80 + index),
            transaction_id: f::id(90 + index),
            event_id: f::id(100 + index),
            account: premium.0,
            npc_key: callback.npc.clone(),
            npc_identity: f::id(110 + index),
            npc_generation: 1,
            quest_stage: Some(QuestBlessingOffer {
                catalogue: catalogue.clone(),
                transition,
                price,
            }),
            service: PurchaseService::Blessing(terms.service.clone()),
            coins: durability::item_fee_burn::test_support::request(10 + index, price.max(1))?
                .change,
            expected_backpack: Some(backpack),
            occurred_at_unix_ms: 1_790_000_000_000,
        })
    };
    let out_of_order = slot
        .commit_npc_purchase(
            &h.root,
            &authority,
            &h.node,
            f::fence(1)?,
            purchase(3, 0)?,
            &premium,
        )
        .await
        .map_err(f::debug)?;
    assert!(matches!(out_of_order, PurchaseOutcome::Refused(_)));
    for stage in 1..=8_u8 {
        if (2..8).contains(&stage) {
            if stage == 2 {
                let bypass = slot
                    .commit_quest_reward(
                        &h.root,
                        &authority,
                        &h.node,
                        f::fence(2)?,
                        request(2, 20002)?,
                        Arc::clone(&catalogue),
                        admission,
                        &premium,
                    )
                    .await;
                assert!(matches!(
                    bypass,
                    Err(durability::character_progression::CharacterProgressionError::InvalidInput)
                ));
            }
            let buy = purchase(stage, stage)?;
            let price = buy.quest_stage.as_ref().ok_or("offer")?.price;
            if price > 0 {
                let seed = 120 + stage * 2;
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    durability::item_fee_burn::test_support::item(
                        seed,
                        "oteryn:item.tibia.i3035",
                        "definition-r1",
                        u32::try_from(price / 100)?,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
                sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) SELECT character_id,item_instance_id,encode($2,'hex')::uuid,world_id,1,encode($3,'hex')::uuid FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid").bind(character.as_slice()).bind(f::id(seed).as_slice()).bind(f::id(seed+1).as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            for attempt in [buy.clone(), buy] {
                let result = slot
                    .commit_npc_purchase(
                        &h.root,
                        &authority,
                        &h.node,
                        f::fence(u64::from(stage))?,
                        attempt,
                        &premium,
                    )
                    .await
                    .map_err(f::debug)?;
                assert!(
                    matches!(result,PurchaseOutcome::Committed(ref receipt) if receipt.price==price)
                );
            }
        } else {
            let req = request(stage, 20010 + u64::from(stage))?;
            let result = slot
                .commit_quest_reward(
                    &h.root,
                    &authority,
                    &h.node,
                    f::fence(u64::from(stage))?,
                    req.clone(),
                    Arc::clone(&catalogue),
                    admission,
                    &premium,
                )
                .await
                .map_err(f::debug)?;
            assert!(
                matches!(result, QuestTransitionOutcome::Committed(_)),
                "stage {stage}: {result:?}"
            );
            let replay = slot
                .commit_quest_reward(
                    &h.root,
                    &authority,
                    &h.node,
                    f::fence(u64::from(stage))?,
                    req,
                    Arc::clone(&catalogue),
                    admission,
                    &premium,
                )
                .await
                .map_err(f::debug)?;
            assert!(matches!(
                replay,
                QuestTransitionOutcome::AlreadyCommitted(_)
            ));
        }
        let coins:i64=sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.definition_production_key='oteryn:item.tibia.i3035' AND i.lifecycle=1")
            .bind(f::id(f::CHARACTER).as_slice()).bind(f::id(f::WORLD).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(
            coins,
            if stage == 8 { 20 } else { 0 },
            "value only at collector completion"
        );
    }
    let again = slot
        .commit_quest_reward(
            &h.root,
            &authority,
            &h.node,
            f::fence(9)?,
            request(8, 20030)?,
            Arc::clone(&catalogue),
            admission,
            &premium,
        )
        .await
        .map_err(f::debug)?;
    assert!(
        matches!(again, QuestTransitionOutcome::Refused(_)),
        "new command cannot claim a second reward"
    );
    let completed:bool=sqlx::query_scalar("SELECT completed_character_revision=9 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.pilgrimage_of_ashes'")
        .bind(f::id(f::CHARACTER).as_slice()).fetch_one(&h.pool).await?;
    assert!(completed);
    eprintln!(
        "M01C_PILGRIMAGE ordered8 early_refused reordered_refused platinum20 completion9 replay_once"
    );
    Ok(())
}

#[test]
fn m01c_stampede_collector_requires_five_native_kills_and_grants_once_postgres() -> f::TestResult {
    let Some(admin) = f::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            f::runtime()
                .map_err(f::debug)?
                .block_on(async {
                    let started = std::time::Instant::now();
                    let h = f::Harness::create(admin, "questpc3_m01c_stampede", true).await?;
                    let result = stampede(&h).await;
                    h.cleanup().await?;
                    result?;
                    assert!(started.elapsed().as_secs_f64() > 0.01);
                    eprintln!(
                        "M01C_COLLECTOR POSTGRES_CASE_COMPLETED duration_ms={} success=true",
                        started.elapsed().as_millis()
                    );
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(f::debug)
        })?
        .join()
        .map_err(|_| "collector PostgreSQL thread")?
        .map_err(Into::into)
}

async fn stampede(h: &f::Harness) -> f::TestResult {
    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        version,
        oteryn_gameplay_durability::CANONICAL_POSTGRES_SERVER_VERSION_NUM
    );
    eprintln!("M01C_COLLECTOR POSTGRES_CONNECTED version={version}");
    let (controller, pin) =
        oteryn_gameplay_content::content::native_gameplay::test_support::activated_with_loot_tables(
            f::scope()?.world_id(),
            None,
        );
    let native = controller
        .active()
        .and_then(|a| a.native_gameplay())
        .ok_or("native content")?;
    let frame_binding = pin.frame_binding().digest();
    let client_artifact = pin.identity().client_artifact_digest();
    prove_stampede_native_spawn(native, pin.into_channel_pin())?;
    let weights = reward_fixture::Weights(native);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(f::id(f::WORLD).as_slice()).bind(f::id(f::CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(f::id(f::WORLD).as_slice()).bind(f::id(f::CHANNEL).as_slice()).bind(native.source_digest().as_slice()).bind(client_artifact.as_slice()).bind(frame_binding.as_slice()).execute(&h.pool).await?;
    let seal = h.recovery.seal_current().map_err(f::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(f::debug)?;
    reward_fixture::equip_backpack(h, &authority, native, &weights).await?;
    let catalogue = Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(f::debug)?
            .catalogue()
            .clone(),
    );
    assert!(
        catalogue
            .transition("oteryn:quest-reward/m01c-stampede-collector")
            .is_some(),
        "production collector must be registered"
    );
    let account:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(f::id(f::CHARACTER).as_slice()).fetch_one(&h.pool).await?;
    let premium = Premium(account.try_into().map_err(|_| "account UUID")?);
    let weights = PremiumWeights {
        inner: weights,
        account: premium.0,
    };
    let sequencer = durability::character_revision_sequencer::CharacterRevisionSequencer::new();
    let mut slot = sequencer.acquire(f::fence(1)?.character_id).await;
    let admission = QuestRewardAdmission {
        selected_fish: None,
        native,
        weights: &weights,
        fee_payment: None,
        actor_conditions: None,
        carried_use: None,
        creature_use: None,
        peer_use: None,
    };

    let finish = |id| -> f::TestResult<QuestTransitionRequest> {
        Ok(QuestTransitionRequest {
            transition_key: "oteryn:quest-reward/m01c-stampede-collector".into(),
            cause: QuestCause::Command(reward_fixture::command(id)?),
        })
    };
    let early = slot
        .commit_quest_reward(
            &h.root,
            &authority,
            &h.node,
            f::fence(1)?,
            finish(21000)?,
            Arc::clone(&catalogue),
            admission,
            &premium,
        )
        .await
        .map_err(f::debug)?;
    assert!(matches!(early, QuestTransitionOutcome::Refused(_)));
    let lane = durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(f::scope()?)
        .await
        .map_err(f::debug)?;
    let context = durability::quest_world_callback::QuestWorldContext {
        map_revision: "map-1".into(),
        content_revision: format!(
            "sha256:{}",
            native
                .source_digest()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        placement_context: frame_binding.to_vec(),
        reset_epoch: 0,
        actor_placement: f::id(17),
        movement_revision: 1,
        party: Vec::new(),
    };
    let entry = QuestTransitionRequest {
        transition_key: "oteryn:quest-world/m01c-stampede-entry".into(),
        cause: QuestCause::Step(reward_fixture::command(21001)?),
    };
    for replay in [false, true] {
        let outcome = slot
            .commit_world_callback_with_items(
                &h.root,
                &authority,
                &h.node,
                f::fence(1)?,
                entry.clone(),
                Arc::clone(&catalogue),
                &lane,
                context.clone(),
                Some(native),
                None,
                &premium,
            )
            .await
            .map_err(f::debug)?;
        assert!(
            if replay {
                matches!(outcome, QuestTransitionOutcome::AlreadyCommitted(_))
            } else {
                matches!(outcome, QuestTransitionOutcome::Committed(_))
            },
            "trial entry replay={replay}: {outcome:?}"
        );
    }
    let observed_database_micros: i64 =
        sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    let party = Arc::new(foundation::PartySnapshot {
        world: f::id(f::WORLD),
        character: f::id(f::CHARACTER),
        party_id: None,
        revision: None,
        leader: None,
        shared_xp_enabled: false,
        members: Vec::new(),
        observed_database_micros,
    });
    let hash = catalogue
        .definition_hash("oteryn:quest.stampede_mini_world_change")
        .ok_or("Stampede definition")?;
    for n in 0..5_u8 {
        use durability::quest_state::native_kills::{NativeDeathSource, NativeQuestDeath};
        let death = NativeQuestDeath {
            transition: "oteryn:quest-transition/native-kills/m01c-stampede-elephant".into(),
            creature: "oteryn:creature.terrified_elephant".into(),
            observed_revision: 2 + u64::from(n),
            definition_hash: Some(hash),
            source: NativeDeathSource::Party(Arc::clone(&party)),
        };
        let cause = QuestCause::CreatureDeath(
            durability::character_progression::ExperienceRewardOccurrence::from_bytes(f::id(
                170 + n,
            ))
            .map_err(f::debug)?,
        );
        for replay in [false, true] {
            let outcome = slot
                .commit_native_quest_kill_with_admission(
                    &h.root,
                    &authority,
                    &h.node,
                    f::fence(2 + u64::from(n))?,
                    cause,
                    &death,
                    Arc::clone(&catalogue),
                    &premium,
                )
                .await
                .map_err(f::debug)?;
            assert!(
                if replay {
                    matches!(outcome, QuestTransitionOutcome::AlreadyCommitted(_))
                } else {
                    matches!(outcome, QuestTransitionOutcome::Committed(_))
                },
                "elephant {n} replay={replay}: {outcome:?}"
            );
        }
        if n < 4 {
            let early = slot
                .commit_quest_reward(
                    &h.root,
                    &authority,
                    &h.node,
                    f::fence(3 + u64::from(n))?,
                    finish(21010 + u64::from(n))?,
                    Arc::clone(&catalogue),
                    admission,
                    &premium,
                )
                .await
                .map_err(f::debug)?;
            assert!(
                matches!(early, QuestTransitionOutcome::Refused(_)),
                "collector before five kills: {early:?}"
            );
        }
    }
    for replay in [false, true] {
        let outcome = slot
            .commit_quest_reward(
                &h.root,
                &authority,
                &h.node,
                f::fence(7)?,
                finish(21020)?,
                Arc::clone(&catalogue),
                admission,
                &premium,
            )
            .await
            .map_err(f::debug)?;
        assert!(
            if replay {
                matches!(outcome, QuestTransitionOutcome::AlreadyCommitted(_))
            } else {
                matches!(outcome, QuestTransitionOutcome::Committed(_))
            },
            "collector replay={replay}: {outcome:?}"
        );
    }
    let duplicate = slot
        .commit_quest_reward(
            &h.root,
            &authority,
            &h.node,
            f::fence(8)?,
            finish(21021)?,
            Arc::clone(&catalogue),
            admission,
            &premium,
        )
        .await
        .map_err(f::debug)?;
    assert!(matches!(duplicate, QuestTransitionOutcome::Refused(_)));
    let (grants, completed):(i64,bool)=sqlx::query_as("SELECT (SELECT count(*) FROM game_account_achievements WHERE account_id=(SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid) AND achievement_key='oteryn:achievement/trail_of_the_ape_god'), completed_character_revision=8 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.stampede_mini_world_change'").bind(f::id(f::CHARACTER).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(grants, 1);
    assert!(completed);
    eprintln!(
        "M01C_STAMPEDE native_entry kills5 early_refused achievement_once completed8 replay_stable"
    );
    Ok(())
}

fn prove_stampede_native_spawn(
    native: &oteryn_gameplay_content::content::native_gameplay::NativeGameplayState,
    pin: foundation::ChannelContentPin,
) -> f::TestResult {
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    let mut runtime = foundation::ChannelRuntimeV1::from_committed_assignment(
        f::scope()?.world_id(),
        foundation::ChannelId::decode(&f::id(f::CHANNEL)).map_err(f::debug)?,
        foundation::NodeId::decode(&f::id(98)).map_err(f::debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(f::debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(f::debug)?;
    let key = "oteryn:creature.terrified_elephant";
    let health = runtime
        .companion_policy(key)
        .map_err(f::debug)?
        .maximum_health;
    assert!(
        health > 0,
        "trial creature needs an admitted native health policy"
    );
    let monsters: Vec<_> = [
        (32850, 32673),
        (32851, 32672),
        (32852, 32673),
        (32853, 32672),
        (32854, 32673),
    ]
    .into_iter()
    .map(|(x, y)| {
        (
            key,
            health,
            foundation::MovementLocalPosition { x, y, floor: 7 },
        )
    })
    .collect();
    let actors = runtime
        .commit_quest_creature_spawn(&monsters)
        .map_err(f::debug)?;
    assert_eq!(actors.len(), 5);
    for (actor, (_, _, position)) in actors.into_iter().zip(monsters) {
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(f::debug)?
                .position(),
            position
        );
    }
    eprintln!("M01C_STAMPEDE native_factory_spawned5 artifact_policies_admitted");
    Ok(())
}
