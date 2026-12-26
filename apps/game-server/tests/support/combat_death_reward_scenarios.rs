use super::*;

#[test]
fn one_creature_death_mints_the_plan_and_awards_xp_once() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "once").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        // The lethal hit is attributed, so the owner's top-damage winner
        // (not the reward principal) is captured on the corpse receipt.
        let mut fixture = death_fixture()?;
        fixture
            .strike_by(
                "fixture:reward.strike.lethal",
                CombatDeathFixture::HEALTH,
                crate::foundation::CharacterId::decode(&id(60)).map_err(debug)?,
            )
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(rat_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;

        // One corpse with the loot inside, and nothing loot on Ground.
        let minted = outcome
            .loot
            .map_err(debug)?
            .ok_or("fixture physical corpse")?;
        assert_eq!(minted.entries.len(), 1);
        let ExperienceCommitOutcome::Committed(award) = outcome.xp.map_err(debug)? else {
            return Err("first XP award must be freshly committed".into());
        };
        assert_eq!(award.experience_before.get(), 0);
        assert_eq!(award.experience_after.get(), RAT_XP);

        assert_eq!(harness.count("game_item_instances").await?, 2);
        assert_eq!(harness.ground_items().await?, 1);
        let ground_item: String =
            sqlx::query_scalar("SELECT item_instance_id::text FROM game_item_ground_locations")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(ground_item, uuid_text(minted.corpse.item_instance_id));
        assert_eq!(harness.corpse_entries().await?, 1);
        assert_eq!(
            harness.entry_rows().await?,
            vec![(
                minted.entries[0].item_instance_id,
                minted.corpse.item_instance_id,
                "1".to_owned()
            )]
        );
        let (winner, materialized) = harness
            .corpse_receipt(minted.corpse.item_instance_id)
            .await?;
        assert_eq!(winner, uuid_text(id(60)));
        assert!(materialized);
        assert_eq!(harness.count("game_character_progression_state").await?, 1);
        assert_eq!(harness.count("game_character_xp_receipts").await?, 1);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn replay_is_idempotent_with_no_duplicate_mint_or_xp() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "replay").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        let actor = fixture.actor();

        // A genuine replay resends the exact same request, including the
        // fence's `expected_character_revision` (1, still current for the
        // first attempt): `commit_character_experience`'s occurrence-keyed
        // replay resolves without re-checking that fence, and
        // `settle_experience` reaches the D88 initializer only on
        // `MissingProgressionState`, so the stale revision on the retry never
        // needs re-validating.
        let mut settled = Vec::new();
        for _ in 0..2 {
            fixture.project_death().map_err(debug)?;
            let mut slot = CharacterRevisionSequencer::new()
                .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
                .await;
            let outcome = settle_on_fresh_lane(
                capture(&mut fixture, actor)?,
                &session,
                &mut slot,
                input(rat_loot_table(), 1, 1)?,
            )
            .await
            .map_err(debug)?;
            settled.push(
                outcome
                    .loot
                    .map_err(debug)?
                    .ok_or("fixture physical corpse")?,
            );
            outcome.xp.map_err(debug)?;
        }

        // The replay resolves to the same corpse and the same entry.
        assert_eq!(settled[0], settled[1]);
        assert_eq!(harness.count("game_item_instances").await?, 2);
        assert_eq!(harness.count("game_item_mint_receipts").await?, 2);
        assert_eq!(harness.ground_items().await?, 1);
        assert_eq!(harness.corpse_entries().await?, 1);
        assert_eq!(harness.count("game_character_xp_receipts").await?, 1);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn generation_change_leaves_a_stale_death_rejected_with_no_write() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "gen_change").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        replace_scope_owner(&harness).await?;

        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(rat_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;

        assert!(matches!(
            outcome.loot,
            Err(CombatDeathRewardLootError::Corpse(
                ItemMintError::AuthorityRejected
            ))
        ));
        assert!(matches!(
            outcome.xp,
            Err(CombatDeathRewardXpError::Progression(
                CharacterProgressionError::AuthorityRejected
            ))
        ));
        assert_eq!(harness.count("game_item_instances").await?, 0);
        assert_eq!(harness.count("game_character_progression_state").await?, 0);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_stale_xp_fence_rejects_xp_without_blocking_loot() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "stale_xp_fence").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        // The reward principal's session is no longer live; the runtime scope
        // assignment loot minting relies on is untouched.
        sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET session_state = 3 \
             WHERE game_session_id = encode($1,'hex')::uuid",
        )
        .bind(id(50).as_slice())
        .execute(&harness.pool)
        .await?;

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(rat_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;

        assert_eq!(
            outcome
                .loot
                .map_err(debug)?
                .ok_or("fixture physical corpse")?
                .entries
                .len(),
            1
        );
        assert!(matches!(
            outcome.xp,
            Err(CombatDeathRewardXpError::Progression(
                CharacterProgressionError::AuthorityRejected
            ))
        ));
        assert_eq!(harness.count("game_item_instances").await?, 2);
        assert_eq!(harness.count("game_character_progression_state").await?, 0);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn an_unsupported_loot_table_rejects_loot_without_blocking_xp() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "loot_fail").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(unsupported_algorithm_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;

        assert!(matches!(
            outcome.loot,
            Err(CombatDeathRewardLootError::Plan(_))
        ));
        let ExperienceCommitOutcome::Committed(award) = outcome.xp.map_err(debug)? else {
            return Err("XP award must commit despite the loot-plan failure".into());
        };
        assert_eq!(award.experience_after.get(), RAT_XP);
        assert_eq!(harness.count("game_item_instances").await?, 0);
        assert_eq!(harness.count("game_character_progression_state").await?, 1);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_damage_free_death_names_the_reward_principal_as_the_window_winner() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "no_winner").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        // An unattributed lethal hit leaves no tracked contributor.
        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(rat_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;
        let minted = outcome
            .loot
            .map_err(debug)?
            .ok_or("fixture physical corpse")?;
        let (winner, materialized) = harness
            .corpse_receipt(minted.corpse.item_instance_id)
            .await?;
        assert_eq!(winner, uuid_text(id(41)));
        assert!(materialized);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_death_with_no_loot_entries_still_materializes_a_corpse() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "empty_plan").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        let empty = LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: vec![],
        };
        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(empty, 1, 1)?,
        )
        .await
        .map_err(debug)?;
        let minted = outcome
            .loot
            .map_err(debug)?
            .ok_or("fixture physical corpse")?;
        assert!(minted.entries.is_empty());
        assert_eq!(harness.count("game_item_instances").await?, 1);
        assert_eq!(harness.ground_items().await?, 1);
        assert_eq!(harness.corpse_entries().await?, 0);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_generation_ending_mid_plan_drops_the_remainder_with_no_duplicate() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "mid_plan").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        // Generation 1 commits the corpse and the first entry only.
        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let first = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(rat_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?
        .loot
        .map_err(debug)?
        .ok_or("fixture physical corpse")?;
        assert_eq!(first.entries.len(), 1);

        // D52: the scope moves to another node, ending generation 1.
        let predecessor = harness
            .root
            .read_runtime_scope_predecessor(scope()?)
            .await
            .map_err(debug)?
            .ok_or("expected a live assignment predecessor")?;
        let node2 = register(&harness.root, 2).await?;
        let moved = harness
            .writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([8_u8; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Replace {
                    scope: scope()?,
                    predecessor,
                    target: node2.fact(),
                },
            })
            .await
            .map_err(debug)?;
        let AssignmentOutcome::Committed(moved) = moved else {
            return Err(format!("unexpected replacement outcome: {moved:?}").into());
        };
        assert_eq!(moved.assignment.ownership_generation, 2);

        // The same death now plans a second entry: the corpse and the first
        // entry replay to their original results; the second entry is
        // refused terminally, never minted by a later generation.
        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(two_entry_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;
        // The refusal carries the replayed corpse, so the Channel still binds it.
        assert!(matches!(
            &outcome.loot,
            Err(CombatDeathRewardLootError::Mint(
                ItemMintError::AuthorityRejected,
                corpse
            )) if *corpse == first.corpse
        ));
        assert_eq!(harness.count("game_item_instances").await?, 2);
        assert_eq!(harness.ground_items().await?, 1);
        assert_eq!(
            harness.entry_rows().await?,
            vec![(
                first.entries[0].item_instance_id,
                first.corpse.item_instance_id,
                "1".to_owned()
            )]
        );
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn at_the_corpse_cap_the_death_settles_but_no_corpse_or_loot_is_created() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "corpse_cap").await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };

        // A permanent body occupies the last live Ground corpse slot. A Channel has thousands of
        // them; the same limit is made small enough to fill.
        let cap = 64_u32;
        crate::durability::item_mint::limit_ground_corpses_for_test(&harness.pool, cap).await?;
        for offset in 0..cap {
            let corpse = if offset == cap - 1 {
                definition("Item", "oteryn:item.tibia.i35136", "definition-r1")
            } else if offset == cap - 2 {
                definition("Item", "oteryn:item.tibia.i52559", "definition-r1")
            } else {
                definition("ItemType", "fixture:seed.corpse", "corpse-r1")
            };
            let request = ItemMintRequest {
                cause: ItemMintCause::for_test(
                    WorldId::decode(&id(WORLD)).map_err(debug)?,
                    ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
                    ScopeOwnershipGeneration::new(1).map_err(debug)?,
                    10_000 + offset,
                    1,
                    corpse.clone(),
                    CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
                    0,
                ),
                item: corpse,
                quantity: 1,
                ground: GroundPlacement {
                    // Canonical 10-byte Ground64 address (x=9, y=9, floor=0).
                    spatial_position: vec![0, 0, 0, 9, 0, 0, 0, 9, 0, 0],
                    corpse_ref: id(3).to_vec(),
                    map_revision: "map-1".into(),
                    content_revision: "content-1".into(),
                    native_room_placement_context: id(6).to_vec(),
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            };
            let mut candidate = harness
                .root
                .freeze_item_mint(&authority, &harness.node, request)
                .await
                .map_err(debug)?;
            harness
                .root
                .commit_corpse_mint(
                    &candidate.fresh_death_lane_permit().await,
                    &authority,
                    &harness.node,
                    &mut candidate,
                    id(61),
                )
                .await
                .map_err(debug)?;
        }
        assert_eq!(harness.ground_items().await?, i64::from(cap));
        let schedule = harness
            .root
            .read_scoped_corpse_decay_schedule(&authority, scope()?)
            .await
            .map_err(debug)?;
        assert_eq!(schedule.corpses.len(), usize::try_from(cap)?);
        let dread = schedule
            .corpses
            .iter()
            .find(|corpse| corpse.definition.production_key == "oteryn:item.tibia.i52559")
            .ok_or("dread corpse in the scoped schedule")?;
        assert_eq!(
            dread.decay_at_unix_ms,
            Some(dread.materialized_at_unix_ms + 300_000)
        );
        let permanent = schedule
            .corpses
            .iter()
            .find(|corpse| corpse.definition.production_key == "oteryn:item.tibia.i35136")
            .ok_or("permanent corpse in the scoped schedule")?;
        assert_eq!(permanent.decay_at_unix_ms, None);

        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:reward.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();

        let mut slot = CharacterRevisionSequencer::new()
            .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor)?,
            &session,
            &mut slot,
            input(rat_loot_table(), 1, 1)?,
        )
        .await
        .map_err(debug)?;

        // The death still settles (XP commits); the 65th corpse is refused
        // and, with it, its whole loot plan.
        assert!(matches!(
            outcome.loot,
            Err(CombatDeathRewardLootError::Corpse(
                ItemMintError::CapacityExceeded
            ))
        ));
        let ExperienceCommitOutcome::Committed(award) = outcome.xp.map_err(debug)? else {
            return Err("XP award must commit despite the corpse cap".into());
        };
        assert_eq!(award.experience_after.get(), RAT_XP);
        assert_eq!(harness.count("game_item_instances").await?, i64::from(cap));
        assert_eq!(harness.ground_items().await?, i64::from(cap));
        assert_eq!(harness.corpse_entries().await?, 0);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

// KILL-REWARD-COMP-1 Part B (CP D929 option b): the real rat reward row,
// settled live. The rat's Creature profile (XP, corpse `i5964`) and the
// admission facts are read from the production pin (`spell-native-profiles`
// and the `loot_tables` section); the settled table is the rat's pinned
// table narrowed to its gold entry (`i3031`). The real table also names
// cheese `i3607`, admitted by OTV2-20261007-d3-8-cheese; the content row for
// the rat settles with it (`content::creature_reward` tests) and this live
// case narrows to the gold entry only.
mod kill_reward_live {
    use super::{
        Harness, TestResult, capture, configured_admin, death_fixture, debug, ground, id,
        progression_binding, reward_principal, runtime, settle_on_fresh_lane, uuid_text,
    };
    use crate::combat::{
        CreatureDeathRewardInput, DurabilitySession, LootDefinitionRef, LootSelectionAlgorithm,
        LootTableDefinition, LootTableEntry,
    };
    use crate::domain::CharacterId;
    use crate::durability::character_progression::ExperienceCommitOutcome;
    use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
    use crate::foundation::CombatDeathFixture;
    use oteryn_simulation_determinism::ExactI64;
    use serde_json::Value;

    const RAT: &str = "oteryn:creature.rat";
    const GOLD: &str = "oteryn:item.tibia.i3031";
    const CHEESE: &str = "oteryn:item.tibia.i3607";

    fn pinned(path: &str) -> TestResult<Value> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path);
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    }

    fn reference(value: &Value) -> TestResult<LootDefinitionRef> {
        let field = |name: &str| {
            value[name]
                .as_str()
                .ok_or_else(|| format!("reference without {name}"))
        };
        Ok(LootDefinitionRef::new(
            field("family")?,
            field("key")?,
            field("revision")?,
        ))
    }

    /// The rat's pinned reward facts, as the content builder reads them.
    struct RatPin {
        xp: i64,
        corpse: LootDefinitionRef,
        table_ref: LootDefinitionRef,
        admitted: LootTableDefinition,
        cheese_admitted: bool,
    }

    fn rat_pin() -> TestResult<RatPin> {
        let profiles = pinned("content/creatures/definitions/spell-native-profiles.json")?;
        let profile = profiles["records"]
            .as_array()
            .ok_or("profile records")?
            .iter()
            .find(|record| record["profile"]["target"]["key"] == RAT)
            .ok_or("rat profile pinned")?;
        let data = &profile["profile"]["data"]["profile"];
        let xp = data["experience"].as_i64().ok_or("rat experience")?;
        let corpse = &data["details"]["corpse_item"];

        let section = pinned("tools/content-schema/native-gameplay/loot-tables.json")?;
        let binding = section["creature_loot"]
            .as_array()
            .ok_or("creature_loot")?
            .iter()
            .find(|row| row["creature"]["key"] == RAT)
            .ok_or("rat binding pinned")?;
        let table = section["tables"]
            .as_array()
            .ok_or("tables")?
            .iter()
            .find(|table| table["identity"] == binding["loot"])
            .ok_or("rat table pinned")?;
        let facts = |item: &Value| {
            section["items"]
                .as_array()
                .and_then(|items| items.iter().find(|facts| &facts["item"] == item))
        };
        let corpse_facts = facts(corpse).ok_or("corpse admission facts")?;
        assert_eq!(corpse_facts["materializable"], true);
        assert_eq!(corpse_facts["container_capacity"], 16);

        let mut entries = Vec::new();
        let mut cheese_admitted = false;
        for entry in table["entries"].as_array().ok_or("entries")? {
            let item_facts = facts(&entry["item"]).ok_or("entry admission facts")?;
            if item_facts["materializable"] != true {
                continue;
            }
            if entry["item"]["key"] == CHEESE {
                cheese_admitted = true;
                continue;
            }
            let count = |name: &str| -> TestResult<u32> {
                Ok(u32::try_from(entry[name].as_u64().ok_or("count")?)?)
            };
            entries.push(LootTableEntry {
                item: reference(&entry["item"])?,
                min_count: count("min_count")?,
                max_count: count("max_count")?,
                // A guaranteed draw keeps the minted plan exact.
                probability_ppm: Some(1_000_000),
                details: Default::default(),
            });
        }
        assert_eq!(table["algorithm"], "IndependentBernoulliPpm");
        Ok(RatPin {
            xp,
            corpse: reference(corpse)?,
            table_ref: reference(&binding["loot"])?,
            admitted: LootTableDefinition {
                algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
                entries,
            },
            cheese_admitted,
        })
    }

    /// The real rat (corpse `i5964`, XP 5) dies once: its corpse holds the
    /// admitted gold stack and its killer gains the rat's XP exactly once.
    #[test]
    fn the_pinned_rat_row_settles_its_corpse_gold_and_xp() -> TestResult {
        let pin = rat_pin()?;
        assert!(
            pin.cheese_admitted,
            "the pinned rat table names admitted cheese"
        );
        assert_eq!(pin.xp, 5);
        assert_eq!(pin.corpse.production_key, "oteryn:item.tibia.i5964");
        assert_eq!(pin.admitted.entries.len(), 1);
        assert_eq!(pin.admitted.entries[0].item.production_key, GOLD);
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        runtime()?.block_on(async move {
            let harness = Harness::create(admin, "liverat").await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let session = DurabilitySession {
                root: &harness.root,
                authority: &authority,
                node: &harness.node,
            };
            let mut fixture = death_fixture()?;
            fixture
                .strike_by(
                    "fixture:reward.strike.lethal",
                    CombatDeathFixture::HEALTH,
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                )
                .map_err(debug)?;
            fixture.project_death().map_err(debug)?;
            let actor = fixture.actor();
            let mut slot = CharacterRevisionSequencer::new()
                .acquire(CharacterId::from_bytes(id(41)).map_err(debug)?)
                .await;
            let input = CreatureDeathRewardInput {
                recorded: None,
                boss_achievement: None,
                tutorial_corruptor: None,
                atomic_source_loot: false,
                corpse_item: Some(pin.corpse),
                loot_table_ref: Some(pin.table_ref),
                loot_table: pin.admitted,
                ground: ground(),
                inflight_loot_mints_before_this_death: 0,
                reward_principals: vec![reward_principal(1, 1)?],
                xp_amount: ExactI64::new(pin.xp),
                progression: Some(progression_binding()),
            };
            let facts = capture(&mut fixture, actor)?;
            let outcome = settle_on_fresh_lane(facts, &session, &mut slot, input.clone())
                .await
                .map_err(debug)?;
            let minted = outcome
                .loot
                .map_err(debug)?
                .ok_or("fixture physical corpse")?;
            assert_eq!(minted.entries.len(), 1);
            let ExperienceCommitOutcome::Committed(award) = outcome.xp.map_err(debug)? else {
                return Err("the rat's XP award must be freshly committed".into());
            };
            assert_eq!(award.experience_before.get(), 0);
            assert_eq!(award.experience_after.get(), pin.xp);
            assert_eq!(harness.ground_items().await?, 1);
            assert_eq!(harness.corpse_entries().await?, 1);
            let item_key: String = sqlx::query_scalar(
                "SELECT definition_production_key FROM game_item_instances \
                  WHERE item_instance_id = encode($1,'hex')::uuid",
            )
            .bind(minted.entries[0].item_instance_id.as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(item_key, GOLD);
            let (winner, materialized) = harness
                .corpse_receipt(minted.corpse.item_instance_id)
                .await?;
            assert_eq!(winner, uuid_text(id(41)));
            assert!(materialized);
            // A retry of another descendant must reuse the completed loot,
            // even after more retries than one mint's work budget permits.
            for _ in 0..crate::durability::item_mint_audit::RL08_RETRY_WORK_UNITS_MAX {
                let replay = settle_on_fresh_lane(facts, &session, &mut slot, input.clone())
                    .await
                    .map_err(debug)?;
                assert_eq!(replay.loot.map_err(debug)?, Some(minted.clone()));
                assert!(matches!(
                    replay.xp.map_err(debug)?,
                    ExperienceCommitOutcome::AlreadyCommitted(_)
                ));
            }
            assert_eq!(harness.ground_items().await?, 1);
            assert_eq!(harness.corpse_entries().await?, 1);
            assert_eq!(harness.count("game_character_xp_receipts").await?, 1);
            drop(authority);
            drop(seal);
            harness.cleanup().await
        })
    }
}
