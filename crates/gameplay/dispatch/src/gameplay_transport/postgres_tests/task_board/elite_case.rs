//! T201: native combat, existing fenced XP/dust owner, and literal Task Board commands.
use super::*;
use oteryn_gameplay_quests::quest::task_board::full::{self as rules, TaskBoardAction};

async fn elite(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    enabled: bool,
) -> TestResult<wire::full::Reply> {
    let first = admitted.continuity.next_command_id;
    let (_, results) = serve_attempt_kind(
        owner,
        admitted,
        first,
        &[full_request(19, u16::from(enabled), "")],
        wire::full::COMMAND_ELITE_BOUNTY,
    )
    .await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].1, CommandStatus::Accepted);
    wire::full::decode_reply(&results[0].2).map_err(debug)
}

async fn save(harness: &Harness, data: &rules::TaskBoardData) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_character_task_boards SET body=$2 WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(serde_json::to_value(data)?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn staging_board_overwrite(harness: &Harness) -> TestResult {
    let character = id(41);
    let cause = death_occurrence(63999);
    let mut tx = harness.pool.begin().await?;
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    let next = (revision.parse::<u64>()? + 1).to_string();
    use crate::durability::task_board::TaskBoardView;
    use oteryn_gameplay_quests::quest::task_board::QUEST;
    use sha2::{Digest, Sha256};

    let (body, previous_reply): (serde_json::Value, serde_json::Value) = sqlx::query_as(
        "SELECT b.body,r.reply FROM game_character_task_boards b
         JOIN game_task_board_receipts r USING (character_id,world_id,cause_id,cause_ordinal)
         WHERE b.character_id=encode($1,'hex')::uuid FOR UPDATE OF b",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    let mut staging: rules::TaskBoardData = serde_json::from_value(body)?;
    assert!(!staging.bounty.offers.is_empty());
    for task in &mut staging.bounty.offers {
        assert!(task.content_generation.take().is_some());
        assert!(task.rarity_bonus_raised_grade.take().is_some());
    }
    if let Some(weekly) = &mut staging.weekly {
        for task in &mut weekly.kills {
            task.content_generation = None;
        }
    }

    let (pin, hash): (String, Vec<u8>) = sqlx::query_as(
        "SELECT pinned_content_revision,definition_hash FROM game_character_quest_states
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 FOR UPDATE",
    )
    .bind(character.as_slice())
    .bind(QUEST)
    .fetch_one(&mut *tx)
    .await?;
    let board_revision: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 FOR UPDATE",
    )
    .bind(character.as_slice())
    .bind(rules::BOARD_REVISION)
    .fetch_one(&mut *tx)
    .await?;
    let mut view: TaskBoardView = serde_json::from_value(previous_reply)?;
    view.data = staging;
    view.tracks.insert(rules::BOARD_REVISION.into(), board_revision + 1);
    let body = serde_json::to_value(&view.data)?;
    let action = TaskBoardAction::CreditKill { race: "oteryn:creature.rat".into() };
    let binding = Sha256::new()
        .chain_update(b"oteryn:task-board-command:v2")
        .chain_update(character)
        .chain_update(0_u64.to_be_bytes())
        .chain_update(serde_json::to_vec(&action)?)
        .finalize()
        .to_vec();

    // Replay the staging writer at 5551f5bc, including its quest revision chain.
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
    for statement in [
        "UPDATE game_character_roots SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid AND character_revision=$3::text::numeric",
        "UPDATE game_character_progression_state SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid AND character_revision=$3::text::numeric",
    ] {
        assert_eq!(sqlx::query(statement).bind(character.as_slice()).bind(&next).bind(&revision)
            .execute(&mut *tx).await?.rows_affected(), 1);
    }
    assert_eq!(sqlx::query("INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) SELECT s.character_id,$2,encode($3,'hex')::uuid,$4::text::numeric,$5,$6,$7,$8,$9,FALSE,$10::text[],$11::bigint[],$12::bigint[],$13::text::numeric,$14::text::numeric,s.level,s.level,s.total_experience,s.total_experience,s.profile_revision,s.ruleset_revision,s.content_revision,s.simulation_revision,s.evidence_revision,s.declaration_revision,s.policy_revision,s.reward_revision,floor(extract(epoch FROM statement_timestamp())*1000)::bigint FROM game_character_progression_state s WHERE s.character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice()).bind("creature_death").bind(cause.as_slice()).bind("0")
        .bind("oteryn:taskboard/weekly/advance").bind(QUEST).bind(&binding).bind(&pin).bind(&hash)
        .bind([rules::BOARD_REVISION].as_slice()).bind([board_revision].as_slice())
        .bind([board_revision + 1].as_slice()).bind(&revision).bind(&next)
        .execute(&mut *tx).await?.rows_affected(), 1);
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,$5::text::numeric) ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision")
        .bind(character.as_slice()).bind(rules::BOARD_REVISION).bind(QUEST)
        .bind(board_revision + 1).bind(&next).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,completed_character_revision,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,$5::text::numeric,NULL,$5::text::numeric) ON CONFLICT(character_id,quest_key) DO UPDATE SET committed_character_revision=EXCLUDED.committed_character_revision")
        .bind(character.as_slice()).bind(QUEST).bind(pin).bind(hash).bind(&next)
        .execute(&mut *tx).await?;
    let written = sqlx::query("INSERT INTO game_character_task_boards(character_id,world_id,body,committed_character_revision,cause_id,cause_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4::text::numeric,encode($5,'hex')::uuid,$6::text::numeric) ON CONFLICT(character_id) DO UPDATE SET body=EXCLUDED.body,committed_character_revision=EXCLUDED.committed_character_revision,cause_id=EXCLUDED.cause_id,cause_ordinal=EXCLUDED.cause_ordinal")
        .bind(character.as_slice()).bind(id(42).as_slice()).bind(&body)
        .bind(&next).bind(cause.as_slice()).bind("0").execute(&mut *tx).await?;
    assert_eq!(written.rows_affected(), 1);
    assert_eq!(sqlx::query("INSERT INTO game_task_board_receipts(character_id,world_id,cause_kind,cause_id,cause_ordinal,request_binding,reply,refusal,committed_character_revision,action,effects) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,$5::text::numeric,$6,$7,$8,$9::text::numeric,$10,$11)")
        .bind(character.as_slice()).bind(id(42).as_slice()).bind("creature_death")
        .bind(cause.as_slice()).bind("0").bind(binding).bind(serde_json::to_value(view)?)
        .bind(serde_json::Value::Null).bind(next).bind(serde_json::to_value(action)?)
        .bind(serde_json::to_value(rules::TaskBoardEffects::default())?)
        .execute(&mut *tx).await?.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

pub(super) async fn run_case(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: &mut AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    rat: crate::foundation::ExactActorRef,
) -> TestResult {
    let session = admitted.game_session_id;
    progression_case::fixture_vocation(owner, admitted, "monk").await?;
    let enabled = elite(owner, admitted, true).await?;
    assert_eq!(enabled.refusal, 0);
    assert!(enabled.bounty.elite);
    full_board(owner, admitted, 7, 0, "").await?;
    // Rerolls now require a token. Seed a completed offer, then grant that token
    // through the real claim owner before testing the Elite reroll.
    token_case::completed_fixture(harness, None).await?;
    let token_claim = full_board(owner, admitted, 9, 0, "").await?;
    assert_eq!((token_claim.refusal, token_claim.bounty.rerolls), (0, 1));
    let initial = full_board(owner, admitted, 4, 0, "").await?;
    let rarity_before = fixture_board_data(harness).await?.bounty.rarity;
    assert_eq!(initial.refusal, 0);
    assert_eq!(initial.bounty.offers.len(), 3);
    assert!(
        initial
            .bounty
            .offers
            .iter()
            .all(|task| task.elite && task.dust > 0)
    );
    staging_board_overwrite(harness).await?;
    // Exercise the marker projection without renegotiating the scenario's
    // already-established wire session. Reserve a receipt occurrence outside
    // the connection's command sequence for this direct dispatch.
    let mut marker_reader = *admitted;
    let mut supported = admitted.continuity.selected_capabilities.as_slice().to_vec();
    supported.push(wire::full::CAPABILITY_TASK_BOARD_MARKERS_V1);
    marker_reader.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
            .ok_or("marker selection")?;
    assert!(
        marker_reader.continuity.selected_capabilities.contains(wire::full::CAPABILITY_TASK_BOARD_MARKERS_V1)
    );
    let occurrence = u64::MAX;
    let result = owner.task_board_wire(
        marker_reader,
        occurrence,
        wire::COMMAND_TYPE_TASK_BOARD,
        &full_request(4, 0, ""),
    ).await;
    let crate::gameplay_transport::task_board::TaskBoardReply::Payload(reply) = result else {
        return Err("expected the marker query to read the staging board".into());
    };
    let (legacy, markers) = wire::full::decode_reply_with_markers(&reply).map_err(debug)?;
    assert_eq!(legacy.refusal, 0);
    assert_eq!(legacy.bounty.offers, initial.bounty.offers);
    assert_eq!(markers, wire::full::Markers::default());
    let projected: serde_json::Value = sqlx::query_scalar(
        "SELECT reply->'data' FROM game_task_board_receipts
         WHERE character_id=encode($1,'hex')::uuid AND cause_id=encode($2,'hex')::uuid
           AND cause_ordinal=$3::text::numeric",
    )
    .bind(id(41).as_slice())
    .bind(session.as_bytes().as_slice())
    .bind(occurrence.to_string())
    .fetch_one(&harness.pool)
    .await?;
    let projected: rules::TaskBoardData = serde_json::from_value(projected)?;
    assert_eq!(projected.bounty.offers.len(), initial.bounty.offers.len());
    assert!(projected.bounty.offers.iter().all(|task|
        task.rarity_bonus_raised_grade.is_none() && task.content_generation.is_none()));
    let rerolled = full_board(owner, admitted, 11, 0, "").await?;
    assert_eq!((rerolled.refusal, rerolled.bounty.rerolls), (0, 0));
    assert_eq!(rerolled.bounty.offers.len(), 3);
    let reloaded = fixture_board_data(harness).await?;
    for task in &initial.bounty.offers {
        assert_eq!(
            reloaded.bounty.rarity.get(&task.race).copied(),
            Some(rarity_before.get(&task.race).copied().unwrap_or(0) + 1)
        );
    }
    println!("<T201> POSTGRES_CASE_COMPLETED: elite_preference_and_per_character_rarity_reload");

    // Stage a legal rare draw from the real content/rules generator, with the held native rat first.
    let mut creatures = owner.task_board_catalogue().ok_or("catalogue")?.creatures;
    creatures.sort_by_key(|creature| creature.race != "oteryn:creature.rat");
    let mut data = reloaded;
    data.bounty.offers.clear();
    data.bounty.active = None;
    data.bounty.state = rules::BountyStatus::None;
    data.bounty.rarity.insert("oteryn:creature.rat".into(), 20);
    rules::apply_action(
        &mut data,
        &mut rules::TaskBoardBalances::default(),
        &TaskBoardAction::OpenBounty,
        &rules::TaskBoardContext {
            level: 8,
            has_vocation: true,
            now_unix_seconds: 1_800_000_000,
            period: 0,
            reset_day: None,
            creatures: &creatures,
            available_gold: 0,
            reroll_tokens: 0,
        },
        &mut |_| 0,
    )
    .map_err(debug)?;
    let platinum = data.bounty.offers.first().ok_or("rat offer")?.clone();
    assert_eq!(
        (
            &*platinum.race,
            platinum.grade,
            platinum.dust,
            platinum.points
        ),
        ("oteryn:creature.rat", 3, 8, 24)
    );
    save(harness, &data).await?;
    let selected = full_board(owner, admitted, 8, 0, "").await?;
    assert!(
        selected
            .bounty
            .active
            .as_ref()
            .is_some_and(|task| task.elite && task.grade == 3)
    );
    assert!(
        !fixture_board_data(harness)
            .await?
            .bounty
            .rarity
            .contains_key(&platinum.race)
    );
    let locked = elite(owner, admitted, false).await?;
    assert_eq!(locked.refusal, 2);
    assert!(locked.bounty.elite);
    assert!(
        full_board(owner, admitted, 4, 0, "")
            .await?
            .bounty
            .active
            .as_ref()
            .is_some_and(|task| task.elite)
    );
    owner.refresh_quest_session(session, false).await;

    // A real incoming creature hit commits seventeen HP for an ordinary ten-HP magnitude.
    {
        use crate::ability::creature_bite::CreatureBiteVitals;
        use crate::gameplay_transport::attack::player_block::{IncomingCharm, PlayerBiteVitals};
        use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
        let mut runtime = owner.runtime.lock().await;
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let mut states = owner.states.spell_states.lock().await;
        assert!(states.elite_bounty(&runtime, actor, session, &platinum.race));
        let mut attacks = owner.states.attack.lock().await;
        let mut trained = Vec::new();
        let mut vitals = PlayerBiteVitals {
            quest_sessions: None,
            conditions: None,
            charm: Some(IncomingCharm {
                source: rat,
                catalogue: owner.imported_charms,
                root,
                occurrence: DecisionOccurrenceId::from_bytes(death_occurrence(64000)),
                sequence: 1,
                race: &platinum.race,
                base_damage: 10,
            }),
            states: &mut states,
            attack: &mut attacks,
            formula: None,
            trained: &mut trained,
        };
        let hit = vitals
            .apply_creature_damage(
                &mut runtime,
                actor,
                session,
                10,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                    owner.owner_now().get(),
                ),
            )
            .ok_or("Elite incoming hit")?;
        assert_eq!(hit.damage.applied, 17);
    }
    println!("<T201> POSTGRES_CASE_COMPLETED: elite_incoming_real_vitals_owner");

    // Premium is an input authenticated by the existing kill owner. Exercise both frozen decisions
    // through that owner's actual transaction and forge ledger, with independent death receipts.
    for (premium, serial, expected_dust) in [(false, 64001_u16, 0_u32), (true, 64002, 8)] {
        let mut current = fixture_board_data(harness).await?;
        current.bounty.selection_serial += 1;
        current.bounty.state = rules::BountyStatus::Active;
        let mut active = platinum.clone();
        active.current = active.required - 1;
        current.bounty.active = Some(active);
        current.bounty.offers.clear();
        save(harness, &current).await?;
        let before_dust = dust(harness).await?;
        // Shared XP is off: a non-damaging Premium party member is not a task recipient.
        settle_kill(owner, harness, admitted, premium, serial + 20, false).await?;
        assert_eq!(dust(harness).await?, before_dust);
        assert_eq!(
            fixture_board_data(harness).await?.bounty.state,
            rules::BountyStatus::Active
        );
        settle_kill(owner, harness, admitted, premium, serial, true).await?;
        assert_eq!(dust(harness).await?, before_dust + expected_dust);
        settle_kill(owner, harness, admitted, premium, serial, true).await?;
        assert_eq!(dust(harness).await?, before_dust + expected_dust);
        // A distinct death before task credit also cannot award completion dust twice.
        settle_kill(owner, harness, admitted, premium, serial + 10, true).await?;
        assert_eq!(dust(harness).await?, before_dust + expected_dust);
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        assert!(
            owner
                .credit_task_board_kill(fence, &platinum.race, death_occurrence(serial))
                .await
        );
        let before_points = elite_balance(harness).await?;
        let before_xp = experience(harness).await?;
        let claim = full_board(owner, admitted, 9, 0, "").await?;
        assert_eq!(claim.refusal, 0);
        assert_eq!(elite_balance(harness).await?, before_points + 8);
        let repeated = full_board(owner, admitted, 9, 0, "").await?;
        assert_eq!(repeated.refusal, 2);
        assert_eq!(elite_balance(harness).await?, before_points + 8);
        assert_eq!(
            experience(harness).await?,
            before_xp + i64::try_from(platinum.experience)?
        );
        assert_eq!(
            claim.bounty_points,
            token_claim.bounty_points + u64::from(platinum.points) * if premium { 2 } else { 1 }
        );
    }
    println!("<T201> POSTGRES_CASE_COMPLETED: platinum_claim_real_xp_and_premium_only_dust_replay");
    Ok(())
}

async fn elite_balance(harness: &Harness) -> TestResult<i64> {
    let value: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(oteryn_gameplay_quests::quest::task_board::ELITE_BOUNTY_POINTS)
    .fetch_optional(&harness.pool)
    .await?;
    Ok(value.unwrap_or_default())
}

async fn dust(harness: &Harness) -> TestResult<u32> {
    let amount: Option<i64> = sqlx::query_scalar(
        "SELECT balance FROM game_character_forge_dust WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_optional(&harness.pool)
    .await?;
    Ok(u32::try_from(amount.unwrap_or(0))?)
}

async fn settle_kill(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: &AdmittedSession,
    premium: bool,
    serial: u16,
    task_board_eligible: bool,
) -> TestResult {
    use crate::durability::{
        character_progression::{ExperienceAwardRequest, ExperienceRewardOccurrence},
        party_kill_xp::{self, PartyKillXpMember, PartyKillXpRequest},
    };
    let mut slot = owner
        .revision_sequencer
        .acquire(crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?)
        .await;
    slot.observe_endgame_progression();
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Err("channel".into());
    };
    let mut death = [0_u8; 52];
    death[..16].copy_from_slice(world_id.as_bytes());
    death[16..32].copy_from_slice(channel_id.as_bytes());
    death[32..40].copy_from_slice(&fence.scope_ownership_generation.get().to_be_bytes());
    death[40..44].copy_from_slice(&7_u32.to_be_bytes());
    death[44..52].copy_from_slice(&u64::from(serial).to_be_bytes());
    let binding = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("progression")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let scope = crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
        &mut tx,
        &permit,
        owner.root,
        owner.character,
        owner.holder,
        fence.runtime_scope,
        fence.scope_ownership_generation.get(),
    )
    .await
    .map_err(debug)?;
    party_kill_xp::commit_in_transaction(
        &mut tx,
        &scope,
        owner.holder,
        PartyKillXpRequest {
            death_key: death.to_vec(),
            principal: fence.character_id,
            creature: "oteryn:creature.rat".into(),
            base_xp: 5,
            death_at_ms: u64::from(serial),
            death_at_us: u64::from(serial) * 1000,
            died_at_unix_ms: 0,
            shared: false,
            party_id: None,
            party_revision: None,
            members: vec![PartyKillXpMember {
                task_board_eligible,
                fence,
                premium,
                forge_dust: None,
                live_stamina: None,
                shared: false,
                party_id: None,
                party_revision: None,
                request: ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(death_occurrence(serial))
                        .map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(if task_board_eligible {
                        5
                    } else {
                        0
                    }),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
            }],
        },
    )
    .await
    .map_err(debug)?;
    tx.commit().await?;
    slot.observe_endgame_progression();
    Ok(())
}
