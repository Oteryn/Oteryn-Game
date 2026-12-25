//! DEATH-DUR-1: real MINT/pickup/equip/death setup, then the two fenced item primitives.
//! Route-less lanes return early; routed runs exercise the complete transaction assertions.
use crate::domain::CharacterRevision;
use crate::domain::progression::{
    FiniteProgressionPolicy, LevelThreshold, ProgressionRevisionContext,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_death::{CharacterDeathRequest, DeathCell, PlayerDeathOccurrence};
use crate::durability::character_equipment::{
    EquipmentMove, EquipmentMoveContent, assert_equipment_authority_in_transaction,
    initialize_equipment_in_transaction,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::equipment_policy_abi::{
    EquipmentClaims, EquipmentPolicyLookup, QualifiedEquipmentPolicy, policy_registration,
};
use crate::durability::item_transfer::{ItemDefinitionFacts, ItemStackClass};
use crate::durability::player_death_items::{
    PlayerDeathAmuletCause, PlayerDeathDropCause, PlayerDeathItemError, PlayerDeathItemOutcome,
    PlayerDeathItemRequest, audit,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelId, ConnectionGeneration, WorldId};
use crate::item_transfer_postgres_cases::{
    BACKPACK, CHANNEL, Harness, TestResult, WORLD, backpack_facts, command, configured_admin,
    debug, facts, fence, id, runtime, to_backpack, to_slot,
};
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use sqlx::Row;

const DIGEST: [u8; 32] = [1; 32];
async fn initialize(h: &Harness, authority: &ReconciledCharacterAuthority<'_, '_>) -> TestResult {
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).bind(DIGEST.as_slice()).bind([2_u8;32].as_slice()).bind([3_u8;32].as_slice()).execute(&h.pool).await?;
    initialize_for(h, authority, &fence()?, command(90)?).await
}

async fn initialize_for(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    current_fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
    current_command: crate::foundation::CommandRef,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let current = assert_equipment_authority_in_transaction(
        &mut tx,
        &h.root,
        authority,
        &h.node,
        current_fence,
        current_command,
        DIGEST,
    )
    .await
    .map_err(debug)?;
    initialize_equipment_in_transaction(&mut tx, &current)
        .await
        .map_err(debug)?;
    tx.commit().await?;
    Ok(())
}
pub(crate) fn request(seed: u8) -> PlayerDeathItemRequest {
    PlayerDeathItemRequest {
        transaction_id: id(seed),
        event_id: id(seed + 1),
        occurred_at_unix_ms: 1_790_000_000_000,
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "simulation-1".into(),
        server_build_id: "death-test".into(),
    }
}
async fn give(
    h: &Harness,
    a: &ReconciledCharacterAuthority<'_, '_>,
    key: &str,
    cmd: u64,
) -> TestResult<[u8; 16]> {
    let item = h.mint(a, key, 1).await?;
    let mut definition: ItemDefinitionFacts = facts(key, ItemStackClass::NonStackable);
    // The shared qualified fixture weight catalogue includes this existing stone key.
    definition.weight = Some(1);
    h.committed(a, to_backpack(command(cmd)?, item, definition))
        .await?;
    Ok(item)
}
pub(crate) fn death() -> TestResult<CharacterDeathRequest<50>> {
    let context = ProgressionRevisionContext {
        profile: "profile-1".into(),
        ruleset: "ruleset-1".into(),
        content: "content-1".into(),
        simulation: "simulation-1".into(),
        evidence: "evidence-1".into(),
        declaration: "declaration-1".into(),
    };
    let mut thresholds = [LevelThreshold {
        level: 1,
        minimum_experience: ExactI64::new(0),
    }; 50];
    for (index, threshold) in thresholds.iter_mut().enumerate() {
        *threshold = LevelThreshold {
            level: u32::try_from(index + 1)?,
            minimum_experience: ExactI64::new(i64::try_from(index)? * 20),
        };
    }
    Ok(CharacterDeathRequest {
        public_cause: None,
        occurrence: PlayerDeathOccurrence::from_bytes(id(170)).map_err(debug)?,
        context: context.clone(),
        policy_revision: "policy-1".into(),
        reward_revision: "reward-1".into(),
        held_blessings: Vec::new(),
        pvp_contributors: Vec::new(),
        death_cell: DeathCell {
            // W02 typed-scope extension preserves this pinned Channel fixture.
            runtime_scope: crate::foundation::RuntimeScopeRefV1::Channel {
                world_id: WorldId::decode(&id(WORLD)).map_err(debug)?,
                channel_id: ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
            },
            spatial_position: vec![12, 13, 14, 7],
            map_revision: "death-map-1".into(),
        },
        respawn_position: b"temple:thais".to_vec(),
        policy: FiniteProgressionPolicy {
            context,
            policy_revision: "policy-1".into(),
            reward_revision: "reward-1".into(),
            death_policy_revision: "death-1".into(),
            declared_difference_revision: "declaration-1".into(),
            thresholds,
            terminal_exclusive_experience: ExactI64::new(1020),
            death_loss_numerator: 1,
            death_loss_denominator: 1,
            death_loss_rounding: RoundingMode::Floor,
        },
    })
}
async fn run(admin: String) -> TestResult {
    let h = Harness::create(admin, "death_primitives").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let a = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let backpack = h.mint(&a, BACKPACK, 1).await?;
    h.committed(&a, to_slot(command(1)?, backpack, backpack_facts()))
        .await?;
    // Existing fixture keys have a proven weight in the shared pickup catalogue.
    let armor = give(&h, &a, crate::item_transfer_postgres_cases::STONE, 2).await?;
    let necklace = give(&h, &a, crate::item_transfer_postgres_cases::STONE, 3).await?;
    let child = give(&h, &a, crate::item_transfer_postgres_cases::STONE, 4).await?;
    let entry_drop = give(&h, &a, crate::item_transfer_postgres_cases::STONE, 5).await?;
    // Only Content policy is synthetic: the actual pickup facts and every move remain real.
    initialize(&h, &a).await?;
    // Use a profile for the shared stone definition as a necklace, then armor; the primitive
    // consumes custody, while DEATH-3 will qualify the Amulet of Loss definition at selection.
    let equipped = EquipmentFixture;
    for (item, slot, cmd) in [(armor, 2, 91), (necklace, 7, 92)] {
        h.root
            .commit_equipment_move(
                &a,
                &h.node,
                &fence()?,
                command(cmd)?,
                &equipped,
                EquipmentMove {
                    item,
                    from_slot: None,
                    to_slot: Some(slot),
                },
            )
            .await?
            .map_err(debug)?;
    }
    let f = fence()?;
    let gameplay = CurrentCharacterGameplayFence {
        character_id: f.character_id,
        game_session_id: f.game_session_id,
        connection_generation: f.connection_generation,
        character_lease_generation: f.character_lease_generation,
        runtime_scope: f.runtime_scope,
        scope_ownership_generation: f.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(1).map_err(debug)?,
    };
    h.root
        .commit_character_death(&a, &h.node, gameplay, death()?)
        .await
        .map_err(|error| format!("death fixture: {error:?}"))?;
    let revision = h.character_revision().await?;
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let mut stale = f;
    stale.connection_generation = ConnectionGeneration::new(2).map_err(debug)?;
    let cause = PlayerDeathDropCause {
        death_occurrence: id(170),
        item_instance: armor,
    };
    let wrong_slot = PlayerDeathAmuletCause {
        death_occurrence: id(170),
        item_instance: armor,
    };
    assert!(matches!(
        h.root
            .commit_player_death_amulet(&permit, &a, &h.node, f, wrong_slot, request(178))
            .await,
        Err(PlayerDeathItemError::InvalidInput)
    ));
    assert_eq!(h.item_state(armor).await?, (1, 1));
    let before = h.footprint().await?;
    assert!(matches!(
        h.root
            .commit_player_death_drop(&permit, &a, &h.node, stale, cause, request(180))
            .await,
        Err(PlayerDeathItemError::AuthorityRejected)
    ));
    assert_eq!(h.footprint().await?, before);
    assert_eq!(h.count("game_player_death_item_records").await?, 0);
    assert_eq!(
        h.root
            .commit_player_death_drop(&permit, &a, &h.node, f, cause, request(180))
            .await?,
        PlayerDeathItemOutcome::Written
    );
    assert_eq!(
        h.root
            .commit_player_death_drop(&permit, &a, &h.node, f, cause, request(180))
            .await?,
        PlayerDeathItemOutcome::Replay
    );
    assert_eq!(
        h.root
            .commit_player_death_drop(&permit, &a, &h.node, stale, cause, request(180))
            .await?,
        PlayerDeathItemOutcome::Replay
    );
    let mut changed = request(180);
    changed.sim_revision.push('x');
    assert!(matches!(
        h.root
            .commit_player_death_drop(&permit, &a, &h.node, f, cause, changed)
            .await,
        Err(PlayerDeathItemError::ConflictingCause)
    ));
    let burn = PlayerDeathAmuletCause {
        death_occurrence: id(170),
        item_instance: necklace,
    };
    assert_eq!(
        h.root
            .commit_player_death_amulet(&permit, &a, &h.node, f, burn, request(182))
            .await?,
        PlayerDeathItemOutcome::Written
    );
    assert_eq!(
        h.root
            .commit_player_death_amulet(&permit, &a, &h.node, f, burn, request(182))
            .await?,
        PlayerDeathItemOutcome::Replay
    );
    assert!(matches!(
        h.root
            .commit_player_death_amulet(&permit, &a, &h.node, f, burn, request(184))
            .await,
        Err(PlayerDeathItemError::ConflictingCause)
    ));
    assert_eq!(h.item_state(necklace).await?, (0, 2));
    let entry = PlayerDeathDropCause {
        death_occurrence: id(170),
        item_instance: entry_drop,
    };
    h.root
        .commit_player_death_drop(&permit, &a, &h.node, f, entry, request(186))
        .await?;
    let children:Vec<(String,String)>=sqlx::query_as("SELECT item_instance_id::text,placement_ordinal::text FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid ORDER BY placement_ordinal").bind(backpack.as_slice()).fetch_all(&h.pool).await?;
    let container = PlayerDeathDropCause {
        death_occurrence: id(170),
        item_instance: backpack,
    };
    h.root
        .commit_player_death_drop(&permit, &a, &h.node, f, container, request(188))
        .await?;
    assert_eq!(
        h.root
            .commit_player_death_drop(&permit, &a, &h.node, f, container, request(188))
            .await?,
        PlayerDeathItemOutcome::Replay
    );
    let after:Vec<(String,String)>=sqlx::query_as("SELECT item_instance_id::text,placement_ordinal::text FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid ORDER BY placement_ordinal").bind(backpack.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(h.count("game_item_container_entries").await?, 0);
    assert_eq!(children, after);
    let owner: Option<String> = sqlx::query_scalar(
        "SELECT owner_character::text FROM game_item_loop_owner(encode($1,'hex')::uuid)",
    )
    .bind(child.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(owner, None);
    let carried: i64 =
        sqlx::query_scalar("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
            .bind(id(crate::item_transfer_postgres_cases::CHARACTER).as_slice())
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(carried, 0);
    assert_eq!(after.len(), 1);
    assert_eq!(
        after[0].0,
        crate::item_transfer_postgres_cases::uuid_text(child)
    );
    assert_eq!(h.character_revision().await?, revision);
    for item in [armor, entry_drop, backpack] {
        let ground=sqlx::query("SELECT spatial_position,map_revision FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(
            ground.try_get::<Vec<u8>, _>("spatial_position")?,
            vec![12, 13, 14, 7]
        );
        assert_eq!(ground.try_get::<String, _>("map_revision")?, "death-map-1");
    }
    let rows=sqlx::query("SELECT envelope FROM game_item_audit_outbox WHERE transaction_id IN(SELECT transaction_id FROM game_player_death_item_records) ORDER BY event_id").fetch_all(&h.pool).await?;
    assert_eq!(rows.len(), 4);
    for row in rows {
        let wire: Vec<u8> = row.try_get("envelope")?;
        let (_, is_burn, event) = audit::decode(&wire).map_err(debug)?;
        if is_burn {
            assert_eq!(event.typed_sink, audit::AMULET_SINK);
            assert_eq!(event.before.ok_or("before")?.quantity, 1);
            assert_eq!(event.after.ok_or("after")?.quantity, 0);
        }
    }
    let before = h.footprint().await?;
    let mut raw = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *raw)
        .await?;
    let update=sqlx::query("UPDATE game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid").bind(id(199).as_slice()).bind(child.as_slice()).execute(&mut *raw).await;
    let rejected = match update {
        Ok(_) => raw.commit().await,
        Err(error) => {
            raw.rollback().await?;
            Err(error)
        }
    };
    let error = rejected.err().ok_or("unproven raw UPDATE committed")?;
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514")
    );
    assert_eq!(h.footprint().await?, before);
    assert_eq!(h.item_state(child).await?, (1, 1));
    for burn in [false, true] {
        let max = if burn {
            audit::AMULET_LIMITS
        } else {
            audit::DROP_LIMITS
        };
        assert!(audit::check_usage(burn, max).is_ok());
        for index in 0..max.len() {
            let mut over = max;
            over[index] += 1;
            assert!(audit::check_usage(burn, over).is_err());
        }
    }
    drop(a);
    drop(seal);
    h.cleanup().await?;
    eprintln!(
        "player_death_item_primitives: routed PostgreSQL assertions completed (drop, container, burn, replay, conflict, fence, raw guard, resource boundaries)"
    );
    Ok(())
}
// Qualified synthetic equipment policy admits only the shared nonstackable fixture stone;
// this keeps the real pickup's existing content weight proof intact.
struct EquipmentFixture;
impl policy_registration::Registered for EquipmentFixture {}
impl EquipmentPolicyLookup for EquipmentFixture {
    fn source_digest(&self) -> [u8; 32] {
        DIGEST
    }
    fn equipment_policy(&self, key: &str, revision: &str) -> Option<QualifiedEquipmentPolicy> {
        if ![BACKPACK, crate::item_transfer_postgres_cases::STONE].contains(&key)
            || revision != "definition-r1"
        {
            return None;
        }
        QualifiedEquipmentPolicy::from_qualified_content(
            DIGEST,
            [1, 2, 3, 4, 5, 6, 7, 8, 10]
                .into_iter()
                .map(|slot| {
                    (
                        slot,
                        if key == BACKPACK {
                            Err("backpack is not a non-container slot item")
                        } else {
                            Ok(EquipmentClaims {
                                slots: vec![slot],
                                groups: Vec::new(),
                                level: 0,
                                vocations: Vec::new(),
                            })
                        },
                    )
                })
                .collect(),
            (key == BACKPACK).then_some(20),
        )
    }
}
impl EquipmentMoveContent for EquipmentFixture {
    fn is_plain_item(&self, key: &str, _: &str) -> bool {
        key != BACKPACK
    }
    fn is_timed_item(&self, _: &str, _: &str) -> bool {
        false
    }
    fn equipment_stack_class(&self, _: &str, _: &str) -> ItemStackClass {
        ItemStackClass::NonStackable
    }
}
#[test]
fn player_death_item_primitives() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "death primitive test thread panicked")?
        .map_err(Into::into)
}

struct PickupContent;
impl crate::durability::item_transfer::ItemWeightLookup for PickupContent {
    fn generation_digest(&self) -> [u8; 32] {
        [0xd1; 32]
    }
    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        crate::durability::item_transfer::ItemWeightLookup::weight_of(
            &crate::durability::item_weight_lookup::TEST_WEIGHTS,
            definition,
        )
    }
}
impl crate::durability::item_loop_move::ItemLoopContent for PickupContent {
    fn loop_content_digest(&self) -> [u8; 32] {
        DIGEST
    }
    fn loop_facts(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        let value = match definition.production_key.as_str() {
            BACKPACK => backpack_facts(),
            crate::item_transfer_postgres_cases::STONE => {
                let mut value = facts(
                    crate::item_transfer_postgres_cases::STONE,
                    ItemStackClass::NonStackable,
                );
                value.weight = Some(1);
                value
            }
            _ => return None,
        };
        (value.definition == *definition).then_some(value)
    }
}

const DEATH_QUIVER: &str = "oteryn:item.tibia.i35562";
const DEATH_ARROW: &str = "oteryn:item.tibia.i3447";

/// Test-only qualified Content: the ordinary quiver has six entries, accepts
/// ammunition and can occupy left-hand/extra-ammunition slots. All persistence
/// below still uses the real mint, transfer, loop and equipment owners.
struct QuiverDeathContent;
impl policy_registration::Registered for QuiverDeathContent {}

impl crate::durability::item_transfer::ItemWeightLookup for QuiverDeathContent {
    fn generation_digest(&self) -> [u8; 32] {
        [0xd1; 32]
    }
    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        if definition.family == "Item"
            && definition.revision_ref == "definition-r1"
            && [DEATH_QUIVER, DEATH_ARROW].contains(&definition.production_key.as_str())
        {
            Ok(1)
        } else {
            crate::durability::item_transfer::ItemWeightLookup::weight_of(
                &PickupContent,
                definition,
            )
        }
    }
}

impl crate::durability::item_loop_move::ItemLoopContent for QuiverDeathContent {
    fn loop_content_digest(&self) -> [u8; 32] {
        DIGEST
    }
    fn loop_facts(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        let mut value = match definition.production_key.as_str() {
            DEATH_QUIVER => {
                let mut value = facts(DEATH_QUIVER, ItemStackClass::NonStackable);
                value.container_capacity = Some(6);
                value
            }
            DEATH_ARROW => facts(
                DEATH_ARROW,
                ItemStackClass::Stackable {
                    proven_maximum: Some(100),
                },
            ),
            _ => {
                return crate::durability::item_loop_move::ItemLoopContent::loop_facts(
                    &PickupContent,
                    definition,
                );
            }
        };
        value.weight = Some(1);
        (value.definition == *definition).then_some(value)
    }
    fn is_quiver(&self, definition: &crate::durability::item_mint::TypedDefinitionRef) -> bool {
        definition.family == "Item"
            && self.is_quiver_item(&definition.production_key, &definition.revision_ref)
    }
    fn is_ammunition(&self, definition: &crate::durability::item_mint::TypedDefinitionRef) -> bool {
        definition.family == "Item"
            && self.is_ammunition_item(&definition.production_key, &definition.revision_ref)
    }
}

impl EquipmentPolicyLookup for QuiverDeathContent {
    fn source_digest(&self) -> [u8; 32] {
        DIGEST
    }
    fn equipment_policy(&self, key: &str, revision: &str) -> Option<QualifiedEquipmentPolicy> {
        if !self.is_quiver_item(key, revision) {
            return EquipmentPolicyLookup::equipment_policy(&EquipmentFixture, key, revision);
        }
        QualifiedEquipmentPolicy::from_qualified_content(
            DIGEST,
            [1, 2, 3, 4, 5, 6, 7, 8, 10]
                .into_iter()
                .map(|slot| {
                    (
                        slot,
                        if matches!(slot, 6 | 10) {
                            Ok(EquipmentClaims {
                                slots: vec![slot],
                                groups: Vec::new(),
                                level: 0,
                                vocations: Vec::new(),
                            })
                        } else {
                            Err("quiver requires a supported equipment slot")
                        },
                    )
                })
                .collect(),
            Some(6),
        )
    }
}

impl EquipmentMoveContent for QuiverDeathContent {
    fn is_plain_item(&self, key: &str, _: &str) -> bool {
        key != DEATH_QUIVER && key != BACKPACK
    }
    fn is_quiver_item(&self, key: &str, revision: &str) -> bool {
        key == DEATH_QUIVER && revision == "definition-r1"
    }
    fn is_ammunition_item(&self, key: &str, revision: &str) -> bool {
        key == DEATH_ARROW && revision == "definition-r1"
    }
    fn is_timed_item(&self, _: &str, _: &str) -> bool {
        false
    }
    fn equipment_stack_class(&self, key: &str, _: &str) -> ItemStackClass {
        if key == DEATH_ARROW {
            ItemStackClass::Stackable {
                proven_maximum: Some(100),
            }
        } else {
            ItemStackClass::NonStackable
        }
    }
}

async fn pickup_quiver_fixture_item(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    key: &str,
    command_id: u64,
) -> TestResult<[u8; 16]> {
    use crate::durability::item_loop_move::ItemLoopContent;
    use crate::durability::item_transfer::ItemTransferOutcome;
    let content = QuiverDeathContent;
    let item = h.mint(authority, key, 1).await?;
    let definition = facts(key, ItemStackClass::NonStackable).definition;
    let facts = content
        .loop_facts(&definition)
        .ok_or("qualified quiver fixture facts")?;
    let f = fence()?;
    let mut candidate = h
        .root
        .freeze_item_transfer(
            authority,
            &h.node,
            f,
            to_backpack(command(command_id)?, item, facts),
            &content,
        )
        .await
        .map_err(debug)?;
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    assert!(matches!(
        h.root
            .commit_item_transfer(&permit, authority, &h.node, f, &mut candidate, &content)
            .await
            .map_err(debug)?,
        ItemTransferOutcome::Committed(_)
    ));
    Ok(item)
}

fn quiver_loss_occurrence(
    main: [u8; 16],
    quiver: [u8; 16],
    slot: u8,
) -> TestResult<PlayerDeathOccurrence> {
    use crate::domain::death::{EquipmentSlot, EquippedItem, PveDeathInput, calculate_pve_death};
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    let equipment = [
        EquippedItem {
            slot: EquipmentSlot::Container,
            item: main,
        },
        EquippedItem {
            slot: if slot == 6 {
                EquipmentSlot::LeftHand
            } else {
                EquipmentSlot::Ammo
            },
            item: quiver,
        },
    ];
    // Choose a bounded deterministic occurrence with the actual native sampler.
    // The real death transaction independently reloads and selects its equipment.
    for nonce in 0_u16..1024 {
        let mut occurrence = id(170);
        occurrence[14..].copy_from_slice(&nonce.to_be_bytes());
        let selected = calculate_pve_death(
            &PveDeathInput {
                level: 50,
                total_experience: ExactI64::new(0),
                regular_blessings: 0,
                promotion_benefit_current: false,
                has_vocation: true,
                equipment: &equipment,
                necklace_is_amulet_of_loss: false,
            },
            &GameplayDecisionRoot::from_bytes(DIGEST),
            DecisionOccurrenceId::from_bytes(occurrence),
        )
        .map_err(debug)?;
        if selected.lost_items.iter().any(|item| item.item == quiver) {
            assert!(selected.lost_items.iter().any(|item| item.item == main));
            return PlayerDeathOccurrence::from_bytes(occurrence)
                .map_err(|error| debug(error).into());
        }
    }
    Err("no quiver-loss occurrence in the bounded native sampler fixture".into())
}

async fn nested_carried_tree(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult<Vec<[u8; 16]>> {
    let depth = crate::durability::item_loop_move::ITEM_LOOP_DEPTH_MAX;
    assert_eq!(depth, 8);
    carried_chain(h, authority, depth).await
}

async fn carried_chain(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    depth_limit: i32,
) -> TestResult<Vec<[u8; 16]>> {
    use crate::durability::item_loop_move::{
        ITEM_LOOP_DEPTH_MAX, LoopDestination, LoopMoveRequest,
    };

    assert!((2..=ITEM_LOOP_DEPTH_MAX).contains(&depth_limit));
    let backpack = h.mint(authority, BACKPACK, 1).await?;
    h.committed(authority, to_slot(command(1)?, backpack, backpack_facts()))
        .await?;
    initialize(h, authority).await?;
    let mut items = vec![backpack];
    // Every edge is admitted by its normal pickup or loop-move owner.
    for depth in 1..=depth_limit {
        let leaf = depth == depth_limit;
        let item = h
            .mint(
                authority,
                if leaf {
                    crate::item_transfer_postgres_cases::STONE
                } else {
                    BACKPACK
                },
                1,
            )
            .await?;
        let definition = if leaf {
            facts(
                crate::item_transfer_postgres_cases::STONE,
                ItemStackClass::NonStackable,
            )
        } else {
            backpack_facts()
        };
        h.committed(
            authority,
            to_backpack(command(10 + depth as u64)?, item, definition),
        )
        .await?;
        if depth > 1 {
            let f = fence()?;
            let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
            let moved = h
                .root
                .commit_item_loop_move(
                    &permit,
                    authority,
                    &h.node,
                    &f,
                    command(30 + depth as u64)?,
                    &PickupContent,
                    LoopMoveRequest {
                        item,
                        count: None,
                        pickup_cell: None,
                        destination: LoopDestination::Container(*items.last().ok_or("parent bag")?),
                    },
                )
                .await?
                .map_err(debug)?;
            assert!(!moved.replayed);
            assert_eq!(moved.operation, 1);
        }
        let owner: (Option<String>, Option<i32>) = sqlx::query_as(
            "SELECT owner_character::text,depth FROM game_item_loop_owner(encode($1,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            owner,
            (
                Some(crate::item_transfer_postgres_cases::uuid_text(id(
                    crate::item_transfer_postgres_cases::CHARACTER
                ))),
                Some(depth)
            )
        );
        items.push(item);
    }
    assert_eq!(items.len(), usize::try_from(depth_limit)? + 1);
    Ok(items)
}

#[derive(Debug, PartialEq, Eq)]
struct NestedDeathSnapshot {
    items: Vec<String>,
    placements: Vec<(String, String)>,
}

/// ItemInstance rows stay byte-identical. Custody compares the complete logical
/// edge: child, world, parent, ordinal and placement transaction. Death may move
/// a main backpack's direct entries into the owner-independent nested table;
/// the former Character projection is not part of that logical edge.
///
/// A selected drop also mints its corpse and, for the main backpack, the
/// replacement bag. With a `selected` item both are left out, because they are
/// new rows and not a change to a carried one; `[0; 16]` compares every row.
async fn nested_death_snapshot(h: &Harness, selected: [u8; 16]) -> TestResult<NestedDeathSnapshot> {
    let untouched = |alias: &str| {
        format!(
            "{alias}.item_instance_id<>encode($1,'hex')::uuid
             AND (encode($1,'hex')::uuid='00000000-0000-0000-0000-000000000000'::uuid OR NOT EXISTS(
                 SELECT FROM game_player_death_item_records r
                 WHERE {alias}.item_instance_id IN (r.destination_corpse_id,r.replacement_bag_id)))"
        )
    };
    let (item, slot, entry, nested) = (untouched("i"), untouched("s"), untouched("e"), untouched("n"));
    let items = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_jsonb(i)::text FROM game_item_instances i WHERE {item} ORDER BY i.item_instance_id LIMIT 502"
    )))
    .bind(selected.as_slice())
    .fetch_all(&h.pool)
    .await?;
    let placements = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT 'slot'::text AS kind,to_jsonb(s)::text AS data FROM game_item_container_slots s WHERE {slot}
         UNION ALL SELECT 'entry',(to_jsonb(e)-'character_id')::text FROM game_item_container_entries e WHERE {entry}
         UNION ALL SELECT 'entry',to_jsonb(n)::text FROM game_item_nested_entries n WHERE {nested}
         ORDER BY 1,2 LIMIT 502"
    )))
    .bind(selected.as_slice())
    .fetch_all(&h.pool)
    .await?;
    Ok(NestedDeathSnapshot { items, placements })
}

async fn reject_unrecorded_slot_removal(h: &Harness, backpack: [u8; 16]) -> TestResult {
    for (statement, bound, code) in [
        (
            "DELETE FROM game_item_container_slots WHERE item_instance_id=encode($1,'hex')::uuid",
            backpack,
            "42501",
        ),
        (
            "SELECT game_player_death_container_slot_remove(encode($1,'hex')::uuid)",
            id(199),
            "23514",
        ),
    ] {
        let mut raw = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *raw)
            .await?;
        let error = sqlx::query(statement)
            .bind(bound.as_slice())
            .execute(&mut *raw)
            .await
            .err()
            .ok_or("unrecorded slot removal was admitted")?;
        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some(code)
        );
        raw.rollback().await?;
    }
    Ok(())
}

async fn run_nested_death_regression(admin: String, direct_bag: bool, reset: bool) -> TestResult {
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::durability::character_progression::CharacterProgressionError;
    use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
    use crate::durability::{DurabilityError, DurabilityRoot, SqlxFailureClass};
    use oteryn_gameplay_spell::spell::mana_training::CompiledTrainingFormula;

    let h = Harness::create(
        admin,
        if reset && direct_bag {
            "death_nested_bag_reset"
        } else if reset {
            "death_nested_selected_reset"
        } else if direct_bag {
            "death_nested_bag"
        } else {
            "death_nested_selected"
        },
    )
    .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = nested_carried_tree(&h, &authority).await?;
    let selected = items[usize::from(direct_bag)];
    let before = nested_death_snapshot(&h, selected).await?;
    assert_eq!(before.items.len(), 8);
    assert_eq!(before.placements.len(), 8);
    let f = fence()?;
    let mut gameplay = CurrentCharacterGameplayFence {
        character_id: f.character_id,
        game_session_id: f.game_session_id,
        connection_generation: f.connection_generation,
        character_lease_generation: f.character_lease_generation,
        runtime_scope: f.runtime_scope,
        scope_ownership_generation: f.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(1).map_err(debug)?,
    };
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!("../../../../../tools/content-schema/native-gameplay/build-training.json"),
        "content-1",
    )
    .map_err(debug)?;
    let build = DurableBuildState::default();
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            gameplay,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(160)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                after: convert_vocation(&formula, &build, "druid").map_err(debug)?,
                before: build,
                pruned_stance: None,
            },
            &formula,
        )
        .await
        .map_err(debug)?;
    gameplay.expected_character_revision =
        CharacterRevision::new(h.character_revision().await?.parse()?).map_err(debug)?;
    let sequencer = CharacterRevisionSequencer::new();
    let mut intent = death()?;
    intent.death_cell.spatial_position = vec![0, 0, 0, 12, 0, 0, 0, 13, 0, 7];
    // The normal death selects the equipped backpack. The sibling direct-entry
    // primitive also remains valid for historical receipts without a selection.
    let committed = h
        .root
        .settle_runtime_player_death_with_items(
            &sequencer,
            &authority,
            &h.node,
            gameplay,
            intent,
            Some(&formula),
            None,
            (!direct_bag).then_some(DIGEST),
        )
        .await
        .map_err(debug)?;
    let pending_fence = CurrentCharacterGameplayFence {
        expected_character_revision: committed.committed_character_revision,
        ..gameplay
    };
    let planned = if direct_bag {
        assert!(committed.items.is_none());
        request(180)
    } else {
        let selection = committed
            .items
            .as_ref()
            .ok_or("persisted death selection")?;
        assert_eq!(selection.root, DIGEST);
        assert_eq!(selection.amulet, None);
        assert_eq!(selection.lost, vec![items[0]]);
        assert!(
            h.root
                .pending_respawn(&authority, &h.node, pending_fence)
                .await
                .map_err(debug)?
                .is_some()
        );
        assert!(matches!(
            h.root
                .consume_pending_respawn(
                    &authority,
                    &h.node,
                    pending_fence,
                    Some(committed.occurrence)
                )
                .await,
            Err(CharacterProgressionError::Unavailable(
                DurabilityError::Database(SqlxFailureClass::Database(_))
            ))
        ));
        assert_eq!(h.count("game_character_pending_respawns").await?, 1);
        PlayerDeathItemRequest::selected(&committed, selected, false)?
    };
    assert_eq!(h.count("game_player_death_item_records").await?, 0);
    drop(authority);
    drop(seal);

    // Reopen the real durable root and reconcile independently before resuming
    // the saved selection; no actor or in-memory request supplies new authority.
    // The production role proves its own grants: it removes the main-backpack slot
    // without table DELETE, and only through its same-transaction death record.
    // The reset variants also retire the World, which keeps the harness role.
    let reopened = if reset {
        DurabilityRoot::connect_test_runtime(&h.database.url)?
    } else {
        DurabilityRoot::connect_test_runtime(&format!(
            "{}?options=-c%20role%3Doteryn_game_runtime",
            h.database.url
        ))?
    };
    assert!(reopened.maintain_ready_once().await?);
    reject_unrecorded_slot_removal(&h, items[0]).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = reopened
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let retained = reopened
        .reconcile_character_death(&authority, committed.occurrence)
        .await
        .map_err(debug)?
        .ok_or("retained death")?;
    assert_eq!(retained, committed);
    if !direct_bag {
        assert_eq!(
            PlayerDeathItemRequest::selected(&retained, selected, false)?,
            planned
        );
    }
    let cause = PlayerDeathDropCause {
        death_occurrence: *retained.occurrence.as_bytes(),
        item_instance: selected,
    };
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert_eq!(
        reopened
            .commit_player_death_drop(&permit, &authority, &h.node, f, cause, planned.clone())
            .await?,
        PlayerDeathItemOutcome::Written
    );
    assert_eq!(nested_death_snapshot(&h, selected).await?, before);
    assert_eq!(h.count("game_item_container_entries").await?, 0);
    assert_eq!(
        h.count("game_item_nested_entries").await?,
        if direct_bag { 7 } else { 8 }
    );
    let corpse = if direct_bag {
        assert!(h.on_ground(selected).await?);
        None
    } else {
        assert!(!h.on_ground(selected).await?);
        Some(player_corpse_of(&h, selected).await?)
    };
    let written: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        reopened
            .commit_player_death_drop(&permit, &authority, &h.node, f, cause, planned)
            .await?,
        PlayerDeathItemOutcome::Replay
    );
    let replayed: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(written, replayed);
    assert_eq!(nested_death_snapshot(&h, selected).await?, before);
    assert_eq!(h.count("game_player_death_item_records").await?, 1);
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before + 1 + i64::from(corpse.is_some()));
    for item in &items[usize::from(direct_bag)..] {
        let owner: Option<String> = sqlx::query_scalar(
            "SELECT owner_character::text FROM game_item_loop_owner(encode($1,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(owner, None);
        assert_eq!(h.item_state(*item).await?, (1, 1));
    }
    let consumed = reopened
        .consume_pending_respawn(
            &authority,
            &h.node,
            pending_fence,
            Some(retained.occurrence),
        )
        .await
        .map_err(debug)?
        .ok_or("terminal respawn")?;
    assert_eq!(consumed.occurrence, retained.occurrence);
    assert_eq!(consumed.respawn_position, retained.respawn_position);
    assert!(
        reopened
            .consume_pending_respawn(
                &authority,
                &h.node,
                pending_fence,
                Some(retained.occurrence)
            )
            .await
            .map_err(debug)?
            .is_none()
    );
    drop(permit);
    if reset {
        if let Some(corpse) = corpse {
            let order: Vec<_> = items.iter().rev().copied().chain([corpse]).collect();
            retire_player_corpse_for_reset(&h, &reopened, &authority, &order).await?;
        } else {
            retire_nested_death_ground(&h, &reopened, &authority, &items, direct_bag).await?;
        }
    }
    assert_eq!(
        h.character_revision().await?,
        retained.committed_character_revision.get().to_string()
    );
    drop(authority);
    drop(seal);
    drop(reopened);
    h.cleanup().await
}

fn nested_death_case(direct_bag: bool, reset: bool) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_nested_death_regression(admin, direct_bag, reset))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "nested death test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn player_death_nested_selected_backpack_depth_eight_survives_restart() -> TestResult {
    nested_death_case(false, false)
}

#[test]
fn player_death_nested_direct_bag_preserves_descendants() -> TestResult {
    nested_death_case(true, false)
}

#[test]
fn player_death_nested_selected_backpack_reset_drains_corpse_postorder() -> TestResult {
    nested_death_case(false, true)
}

#[test]
fn player_death_nested_direct_bag_reset_preserves_main_backpack() -> TestResult {
    nested_death_case(true, true)
}

async fn prepare_nested_reset(
    h: &Harness,
    root: &crate::durability::DurabilityRoot,
) -> TestResult<crate::durability::world_reset::RetiringWorldReset> {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    use crate::item_transfer_postgres_cases::scope;
    use oteryn_gameplay_durability::durability::world_reset::test_support as retiring_fixture;

    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    retiring_fixture::seed_retiring(&h.pool, world).await?;
    let reset = root
        .retiring_world_reset(world)
        .await?
        .ok_or("nested reset")?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3")
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    let writer = RuntimeScopeAssignmentWriter::open(root.clone(), "item-transfer-writer")
        .await
        .map_err(debug)?;
    let predecessor = root
        .read_runtime_scope_predecessor(scope()?)
        .await
        .map_err(debug)?
        .ok_or("reset predecessor")?;
    assert!(matches!(
        writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([9; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Replace {
                    scope: scope()?,
                    predecessor,
                    target: h.node.fact()
                },
            })
            .await
            .map_err(debug)?,
        AssignmentOutcome::Committed(_)
    ));
    Ok(reset)
}

async fn observe_nested_retirement_order(h: &Harness) -> TestResult {
    sqlx::raw_sql("CREATE TABLE test_nested_retire_order(position BIGSERIAL PRIMARY KEY,item UUID NOT NULL);
        GRANT INSERT ON test_nested_retire_order TO oteryn_game_runtime;
        GRANT USAGE ON SEQUENCE test_nested_retire_order_position_seq TO oteryn_game_runtime;
        CREATE FUNCTION test_log_nested_retire() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
          INSERT INTO test_nested_retire_order(item) VALUES(NEW.item_instance_id); RETURN NEW; END $$;
        CREATE TRIGGER a_test_nested_retire_order AFTER INSERT ON game_item_decay_retire_receipts
          FOR EACH ROW WHEN(NEW.cause_kind='WORLD_RESET') EXECUTE FUNCTION test_log_nested_retire();")
        .execute(&h.pool).await?;
    Ok(())
}

async fn player_corpse_of(h: &Harness, child: [u8; 16]) -> TestResult<[u8; 16]> {
    let corpse: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT e.parent_item_instance_id FROM game_item_corpse_container_entries e
         JOIN game_item_mint_receipts m ON m.item_instance_id=e.parent_item_instance_id
         WHERE e.item_instance_id=encode($1,'hex')::uuid AND m.loot_table_family='PlayerDeath'",
    ).bind(child.as_slice()).fetch_one(&h.pool).await?;
    Ok(*corpse.as_bytes())
}

async fn retire_player_corpse_for_reset(
    h: &Harness,
    root: &crate::durability::DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    expected_order: &[[u8; 16]],
) -> TestResult {
    let expected_corpse = *expected_order.last().ok_or("missing corpse root")?;
    let reset = prepare_nested_reset(h, root).await?;
    observe_nested_retirement_order(h).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert!(root.retire_world_reset_ground(authority, &h.node, &reset).await.map_err(debug)?);
    let ordered: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT item FROM test_nested_retire_order ORDER BY position LIMIT $1",
    ).bind(i64::try_from(expected_order.len() + 1)?).fetch_all(&h.pool).await?;
    assert_eq!(ordered.iter().map(|uuid| *uuid.as_bytes()).collect::<Vec<_>>().as_slice(), expected_order);
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a
             ON (a.item_instance_id,a.transaction_id,a.event_id,a.envelope_sha256,a.created_xact_id)
                =(r.item_instance_id,r.transaction_id,r.event_id,r.envelope_sha256,r.created_xact_id)
         WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid",
    ).bind(expected_corpse.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(audited, i64::try_from(expected_order.len())?);
    for item in expected_order {
        assert_eq!(h.item_state(*item).await?, (0, 2));
    }
    for relation in ["game_item_ground_locations", "game_item_corpse_container_entries", "game_item_nested_entries"] {
        assert_eq!(h.count(relation).await?, 0);
    }
    assert_eq!(h.count("game_item_container_slots").await?, 1);
    assert!(root.retire_world_reset_ground(authority, &h.node, &reset).await.map_err(debug)?);
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before + audited);
    assert_eq!(h.count("test_nested_retire_order").await?, audited);
    Ok(())
}

async fn retire_nested_death_ground(
    h: &Harness,
    root: &crate::durability::DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    items: &[[u8; 16]],
    direct_bag: bool,
) -> TestResult {
    use crate::durability::item_decay_retire::DecayRetireError;
    use crate::durability::{DurabilityError, SqlxFailureClass};
    use crate::item_transfer_postgres_cases::uuid_text;

    let selected = items[usize::from(direct_bag)];
    let reset = prepare_nested_reset(h, root).await?;
    let before = nested_death_snapshot(h, selected).await?;
    let root_before: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    let ground_before: String = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    // Observe the actual receipt insertion order. Reject the final root receipt
    // once, after all descendants were processed, without corrupting the graph.
    observe_nested_retirement_order(h).await?;
    sqlx::raw_sql("CREATE SEQUENCE test_nested_retire_root_reached_seq;
        GRANT USAGE ON SEQUENCE test_nested_retire_root_reached_seq TO oteryn_game_runtime;
        CREATE FUNCTION test_fail_nested_retire_root() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
          PERFORM nextval('test_nested_retire_root_reached_seq');
          RAISE EXCEPTION 'injected failure after nested descendants' USING ERRCODE='23514'; END $$;
        CREATE TRIGGER z_test_nested_retire_root AFTER INSERT ON game_item_decay_retire_receipts
          FOR EACH ROW WHEN(NEW.cause_kind='WORLD_RESET' AND NEW.item_instance_id=NEW.ground_root_item_instance_id)
          EXECUTE FUNCTION test_fail_nested_retire_root();")
        .execute(&h.pool).await?;
    assert!(matches!(
        root.retire_world_reset_ground(authority, &h.node, &reset)
            .await,
        Err(DecayRetireError::Unavailable(DurabilityError::Database(
            SqlxFailureClass::Database(None)
        )))
    ));
    // The owner keeps only registered OT* SQLSTATEs; 23514 maps to None.
    // Sequence increments survive rollback and prove this exact failure
    // trigger ran once, after every descendant and the root receipt insert.
    let reached: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_retire_root_reached_seq")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(reached, (1, true));
    let inserted: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_retire_order_position_seq")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        inserted,
        (i64::try_from(items.len() - usize::from(direct_bag))?, true)
    );
    assert_eq!(nested_death_snapshot(h, selected).await?, before);
    let root_after: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    let ground_after: String = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(root_after, root_before);
    assert_eq!(ground_after, ground_before);
    assert_eq!(h.count("game_item_decay_retire_receipts").await?, 0);
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before);
    assert_eq!(h.count("test_nested_retire_order").await?, 0);
    // Rolled-back retirement proofs cannot authorize a separate raw mutation
    // of the still-live tree before the genuine owner retries the reset.
    reject_unproven_custody_change(h, *items.last().ok_or("deepest child")?, false).await?;
    sqlx::raw_sql(
        "DROP TRIGGER z_test_nested_retire_root ON game_item_decay_retire_receipts;
        DROP FUNCTION test_fail_nested_retire_root();",
    )
    .execute(&h.pool)
    .await?;
    assert!(
        root.retire_world_reset_ground(authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    let retired = &items[usize::from(direct_bag)..];
    let expected_order: Vec<_> = retired.iter().rev().map(|item| uuid_text(*item)).collect();
    let order: Vec<String> = sqlx::query_scalar(
        "SELECT item::text FROM test_nested_retire_order ORDER BY position LIMIT 10",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        order, expected_order,
        "deepest descendants precede their parent root"
    );
    let expected_count = i64::try_from(retired.len())?;
    let (transactions, audited): (i64, i64) = sqlx::query_as("SELECT count(DISTINCT r.created_xact_id),count(a.event_id) FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((transactions, audited), (1, expected_count));
    let edges: Vec<_> = retired.windows(2).map(|pair| (pair[1], pair[0])).collect();
    assert_nested_retirement_audits(h, selected, &edges).await?;
    assert_eq!(
        h.count("game_item_decay_retire_receipts").await?,
        expected_count
    );
    assert_eq!(
        h.count("game_item_audit_outbox").await?,
        audits_before + expected_count
    );
    assert_eq!(h.count("game_item_ground_locations").await?, 0);
    assert_eq!(h.count("game_item_nested_entries").await?, 0);
    assert_eq!(h.count("game_item_container_entries").await?, 0);
    assert_eq!(
        h.count("game_item_container_slots").await?,
        i64::from(direct_bag)
    );
    for item in retired {
        assert_eq!(h.item_state(*item).await?, (0, 2));
    }
    if direct_bag {
        assert_eq!(h.item_state(items[0]).await?, (1, 1));
        let main: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(items[0].as_slice()).fetch_one(&h.pool).await?;
        assert!(
            before.items.contains(&main),
            "carried main backpack remains byte-identical"
        );
        let slot: String = sqlx::query_scalar("SELECT to_jsonb(s)::text FROM game_item_container_slots s WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(items[0].as_slice()).fetch_one(&h.pool).await?;
        assert!(before.placements.contains(&("slot".into(), slot)));
    }
    assert!(
        root.retire_world_reset_ground(authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    assert_eq!(
        h.count("game_item_decay_retire_receipts").await?,
        expected_count
    );
    assert_eq!(
        h.count("game_item_audit_outbox").await?,
        audits_before + expected_count
    );
    let replay_order: Vec<String> = sqlx::query_scalar(
        "SELECT item::text FROM test_nested_retire_order ORDER BY position LIMIT 10",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(replay_order, order);
    Ok(())
}

async fn assert_nested_retirement_audits(
    h: &Harness,
    root: [u8; 16],
    edges: &[([u8; 16], [u8; 16])],
) -> TestResult {
    let parents: std::collections::BTreeMap<_, _> = edges.iter().copied().collect();
    assert_eq!(parents.len(), edges.len());
    let rows = sqlx::query("SELECT uuid_send(r.item_instance_id) AS item,a.envelope,e.placement_ordinal::text AS edge_ordinal FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id LEFT JOIN game_player_death_retirement_edges e ON e.item_instance_id=r.item_instance_id WHERE r.ground_root_item_instance_id=encode($1,'hex')::uuid AND r.cause_kind='WORLD_RESET' ORDER BY r.item_instance_id LIMIT 502")
        .bind(root.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(rows.len(), edges.len() + 1);
    for row in rows {
        let item: [u8; 16] = row
            .try_get::<Vec<u8>, _>("item")?
            .try_into()
            .map_err(|_| "audit item UUID")?;
        let wire: Vec<u8> = row.try_get("envelope")?;
        let (_, event) =
            crate::durability::item_decay_retire_audit::decode_decay_retire_envelope(&wire)
                .map_err(debug)?;
        assert_eq!(
            event
                .before
                .as_ref()
                .ok_or("retirement before")?
                .item_instance_id,
            item
        );
        assert_eq!(
            event
                .after
                .as_ref()
                .ok_or("retirement after")?
                .item_instance_id,
            item
        );
        assert_eq!(
            event
                .world_reset
                .as_ref()
                .ok_or("reset cause")?
                .item_instance_id,
            item
        );
        assert!(event.activity_retirement.is_none());
        let ground = if item == root {
            assert!(event.ground_container_entry.is_none());
            assert_eq!(row.try_get::<Option<String>, _>("edge_ordinal")?, None);
            event.ground.as_ref().ok_or("retirement root Ground")?
        } else {
            assert!(event.ground.is_none());
            let entry = event
                .ground_container_entry
                .as_ref()
                .ok_or("retired edge")?;
            assert_eq!(
                entry.parent_item_instance_id,
                *parents.get(&item).ok_or("audit parent")?
            );
            assert_eq!(entry.tree_root_item_instance_id, Some(root.to_vec()));
            let ordinal: String = row.try_get("edge_ordinal")?;
            assert_eq!(entry.placement_ordinal, ordinal.parse::<u64>()?);
            entry
                .parent_ground
                .as_ref()
                .ok_or("retired edge root Ground")?
        };
        assert_eq!(ground.world_id, id(WORLD));
        assert_eq!(ground.channel_id, id(CHANNEL));
        assert_eq!(ground.instance_id, None);
    }
    Ok(())
}

async fn nested_reset_terminal_snapshot(h: &Harness) -> TestResult<Vec<(String, String)>> {
    let rows = sqlx::query_as(
        "SELECT 'item'::text AS kind,to_jsonb(i)::text AS data FROM game_item_instances i \
         UNION ALL SELECT 'ground',to_jsonb(g)::text FROM game_item_ground_locations g \
         UNION ALL SELECT 'slot',to_jsonb(s)::text FROM game_item_container_slots s \
         UNION ALL SELECT 'direct',to_jsonb(e)::text FROM game_item_container_entries e \
         UNION ALL SELECT 'nested',to_jsonb(e)::text FROM game_item_nested_entries e \
         UNION ALL SELECT 'retirement_edge',to_jsonb(e)::text FROM game_player_death_retirement_edges e \
         UNION ALL SELECT 'receipt',to_jsonb(r)::text FROM game_item_decay_retire_receipts r \
         UNION ALL SELECT 'audit',to_jsonb(a)::text FROM game_item_audit_outbox a \
         UNION ALL SELECT 'ground_removal',to_jsonb(e)::text FROM game_item_ground_removal_evidence e \
         UNION ALL SELECT 'corpse_removal',to_jsonb(e)::text FROM game_item_corpse_entry_removal_evidence e \
         UNION ALL SELECT 'quantity',to_jsonb(e)::text FROM game_item_transfer_quantity_evidence e \
         UNION ALL SELECT 'reset',to_jsonb(j)::text FROM game_world_reset_jobs j \
         ORDER BY 1,2 LIMIT 128",
    )
    .fetch_all(&h.pool)
    .await?;
    assert!(
        rows.len() < 128,
        "capture the complete small-tree footprint"
    );
    Ok(rows)
}

async fn run_nested_reset_root_bounds_refusal(admin: String) -> TestResult {
    use crate::durability::DurabilityError;
    use crate::durability::item_decay_retire::DecayRetireError;
    use crate::item_transfer_postgres_cases::uuid_text;

    let h = Harness::create(admin, "death_nested_root_bounds").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 2).await?;
    let selected = items[0];
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    let reset = prepare_nested_reset(&h, &h.root).await?;
    let before = nested_reset_terminal_snapshot(&h).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 0);

    // Inject one false result into this disposable schema's real bounds helper,
    // retaining its OID, security attributes and original body for other roots.
    // This proves the terminal gate is mandatory, not its numerical bounds or
    // maximum-tree performance. Every existing custody/fence guard stays active.
    let (definition, body): (String, String) = sqlx::query_as(
        "SELECT pg_get_functiondef(p.oid),p.prosrc FROM pg_proc p \
         WHERE p.oid='game_player_death_retirement_root_bounds_proven(uuid)'::regprocedure",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(definition.matches(body.as_str()).count(), 1);
    sqlx::raw_sql(
        "CREATE SEQUENCE test_nested_root_bounds_reached_seq; \
         GRANT USAGE ON SEQUENCE test_nested_root_bounds_reached_seq TO oteryn_game_runtime;",
    )
    .execute(&h.pool)
    .await?;
    let injected_body = format!(
        "SELECT CASE WHEN p_root='{}'::uuid THEN CASE WHEN ( \
           SELECT count(*)={} FROM game_item_decay_retire_receipts r \
           JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id \
            AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id \
            AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id \
           JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id \
            AND i.quantity=0 AND i.lifecycle=2 AND i.last_transaction_id=r.transaction_id \
           WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=p_root \
            AND r.created_xact_id=pg_current_xact_id() \
         ) THEN (nextval('test_nested_root_bounds_reached_seq'::regclass) IS NULL) \
           ELSE FALSE END ELSE ({}) END",
        uuid_text(selected),
        items.len(),
        body.trim().trim_end_matches(';'),
    );
    let injected_definition = definition.replacen(body.as_str(), &injected_body, 1);
    // The captured server definition and canonical fixture UUID/count contain
    // no external input; SQLx's dynamic-script boundary is explicit here.
    sqlx::raw_sql(sqlx::AssertSqlSafe(injected_definition))
        .execute(&h.pool)
        .await?;
    let rejected = h
        .root
        .retire_world_reset_ground(&authority, &h.node, &reset)
        .await;
    // Restore before checking the refusal, including when an earlier owner
    // unexpectedly rejects; assertion failures must not leave the stub installed.
    sqlx::raw_sql(sqlx::AssertSqlSafe(definition))
        .execute(&h.pool)
        .await?;
    assert!(matches!(
        rejected,
        Err(DecayRetireError::Unavailable(
            DurabilityError::CommitRejected
        ))
    ));
    let reached: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_root_bounds_reached_seq")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        reached,
        (1, true),
        "the root gate must see every retired item, receipt and audit before refusing COMMIT"
    );
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, before);
    // The independently committed frozen root reservation survives for retry;
    // descendant reservations belong to the rejected physical transaction.
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 1);
    let frozen: (String, String, String) = sqlx::query_as(
        "SELECT item_instance_id::text,transaction_id::text,event_id::text \
         FROM game_item_decay_retire_reservations",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(frozen.0, uuid_text(selected));
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    let committed: (String, String, String) = sqlx::query_as(
        "SELECT item_instance_id::text,transaction_id::text,event_id::text \
         FROM game_item_decay_retire_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(committed, frozen, "retry retains the frozen root identity");
    let expected = i64::try_from(items.len())?;
    let (transactions, audited): (i64, i64) = sqlx::query_as("SELECT count(DISTINCT r.created_xact_id),count(a.event_id) FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((transactions, audited), (1, expected));
    assert_eq!(h.count("game_item_decay_retire_receipts").await?, expected);
    assert_eq!(
        h.count("game_player_death_retirement_edges").await?,
        expected - 1
    );
    assert_eq!(
        h.count("game_item_audit_outbox").await?,
        audits_before + expected
    );
    let edges: Vec<_> = items.windows(2).map(|pair| (pair[1], pair[0])).collect();
    assert_nested_retirement_audits(&h, selected, &edges).await?;
    for item in &items {
        assert_eq!(h.item_state(*item).await?, (0, 2));
    }
    for relation in [
        "game_item_ground_locations",
        "game_item_container_slots",
        "game_item_container_entries",
        "game_item_nested_entries",
    ] {
        assert_eq!(h.count(relation).await?, 0);
    }
    let retired = nested_reset_terminal_snapshot(&h).await?;
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, retired);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_nested_reset_requires_terminal_root_bounds() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_nested_reset_root_bounds_refusal(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "nested root bounds test thread panicked")?
        .map_err(Into::into)
}

async fn run_nested_reset_late_drain_refusal(admin: String) -> TestResult {
    use crate::durability::DurabilityError;
    use crate::durability::item_decay_retire::DecayRetireError;
    use crate::item_transfer_postgres_cases::uuid_text;

    let h = Harness::create(admin, "death_nested_late_drain").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 2).await?;
    let selected = items[0];
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    let reset = prepare_nested_reset(&h, &h.root).await?;
    let before = nested_reset_terminal_snapshot(&h).await?;
    let guards_before: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(g)::text FROM game_durability_admission_runtime_guards g \
         ORDER BY scope_key LIMIT 16",
    )
    .fetch_all(&h.pool)
    .await?;
    assert!(!guards_before.is_empty() && guards_before.len() < 16);
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 0);

    // Fire every receipt and custody proof while the whole tree and live drain
    // are valid, then remove that drain before the remaining Item callbacks run.
    // No receipt, edge or authority guard is disabled. Nontransactional markers
    // prove both the early validation and a later real SQLSTATE 23514 refusal.
    let (definition, body): (String, String) = sqlx::query_as(
        "SELECT pg_get_functiondef(p.oid),p.prosrc FROM pg_proc p \
         WHERE p.oid='game_world_reset_item_proven(uuid)'::regprocedure",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(definition.matches(body.as_str()).count(), 1);
    let injected_body = format!(
        "DECLARE failure_context TEXT; BEGIN {};\
         EXCEPTION WHEN SQLSTATE '23514' THEN \
          GET STACKED DIAGNOSTICS failure_context=PG_EXCEPTION_CONTEXT; \
          IF EXISTS(SELECT 1 FROM game_item_decay_retire_receipts r \
            WHERE r.item_instance_id=p_item AND r.ground_root_item_instance_id='{}'::uuid \
             AND r.cause_kind='WORLD_RESET' AND r.created_xact_id=pg_current_xact_id()) \
           AND (SELECT is_called FROM test_nested_drain_removed_seq) \
           AND position('game_item_instance_change_proven()' IN failure_context)>0 THEN \
           PERFORM nextval('test_nested_drain_rejected_seq'::regclass); \
          END IF; \
          RAISE; \
         END",
        body.trim().trim_end_matches(';'),
        uuid_text(selected),
    );
    let injected_definition = definition.replacen(body.as_str(), &injected_body, 1);
    let injection = format!(
        "CREATE SEQUENCE test_nested_drain_removed_seq; \
         CREATE SEQUENCE test_nested_drain_rejected_seq; \
         GRANT USAGE,SELECT ON SEQUENCE test_nested_drain_removed_seq,test_nested_drain_rejected_seq \
          TO oteryn_game_runtime; \
         CREATE FUNCTION test_nested_remove_drain_after_receipts() RETURNS trigger LANGUAGE plpgsql AS $$ \
         DECLARE removed BIGINT; \
         BEGIN \
          IF NEW.item_instance_id<>TG_ARGV[0]::uuid THEN RETURN NEW; END IF; \
          IF (SELECT count(*) FROM game_item_decay_retire_receipts r \
              JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id \
               AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id \
               AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id \
              JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id \
               AND i.quantity=0 AND i.lifecycle=2 AND i.last_transaction_id=r.transaction_id \
              WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=NEW.item_instance_id \
               AND r.created_xact_id=pg_current_xact_id()) <> TG_ARGV[1]::bigint THEN \
           RAISE EXCEPTION 'late drain fixture requires the whole retired tree' USING ERRCODE='23514'; \
          END IF; \
          SET CONSTRAINTS game_item_decay_retire_consistent,game_item_nested_entry_proven, \
           game_item_container_entry_removal_proven,game_item_ground_removal_proven IMMEDIATE; \
          DELETE FROM game_durability_admission_runtime_guards g \
           USING game_runtime_scope_assignments a,game_item_decay_retire_receipts r \
           WHERE g.scope_key=a.scope_key AND a.world_id=r.world_id AND a.channel_id=r.channel_id \
            AND a.scope_kind=1 AND r.item_instance_id=NEW.item_instance_id \
            AND r.created_xact_id=pg_current_xact_id(); \
          GET DIAGNOSTICS removed=ROW_COUNT; \
          IF removed<>1 THEN \
           RAISE EXCEPTION 'late drain fixture requires one current guard' USING ERRCODE='23514'; \
          END IF; \
          PERFORM nextval('test_nested_drain_removed_seq'::regclass); \
          RETURN NEW; \
         END $$; \
         CREATE TRIGGER test_nested_remove_drain_after_receipts AFTER INSERT ON game_item_audit_outbox \
          FOR EACH ROW EXECUTE FUNCTION test_nested_remove_drain_after_receipts('{}','{}');",
        uuid_text(selected),
        items.len(),
    );
    // Only captured server code and canonical fixture UUID/count enter these
    // disposable-schema scripts; the SQLx dynamic-script boundary is explicit.
    sqlx::raw_sql(sqlx::AssertSqlSafe(injection))
        .execute(&h.pool)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(injected_definition))
        .execute(&h.pool)
        .await?;
    let rejected = h
        .root
        .retire_world_reset_ground(&authority, &h.node, &reset)
        .await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(definition))
        .execute(&h.pool)
        .await?;
    sqlx::raw_sql(
        "DROP TRIGGER test_nested_remove_drain_after_receipts ON game_item_audit_outbox; \
         DROP FUNCTION test_nested_remove_drain_after_receipts();",
    )
    .execute(&h.pool)
    .await?;
    assert!(matches!(
        rejected,
        Err(DecayRetireError::Unavailable(
            DurabilityError::CommitRejected
        ))
    ));
    let removed: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_drain_removed_seq")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        removed,
        (1, true),
        "all receipt and custody proofs passed before drain removal"
    );
    let rejected: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_drain_rejected_seq")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        rejected,
        (1, true),
        "the remaining Item proof must reject the lost drain with SQLSTATE 23514"
    );
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, before);
    let guards_after: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(g)::text FROM game_durability_admission_runtime_guards g \
         ORDER BY scope_key LIMIT 16",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(guards_after, guards_before);
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 1);
    let frozen: (String, String, String) = sqlx::query_as(
        "SELECT item_instance_id::text,transaction_id::text,event_id::text \
         FROM game_item_decay_retire_reservations",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(frozen.0, uuid_text(selected));
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    let committed: (String, String, String) = sqlx::query_as(
        "SELECT item_instance_id::text,transaction_id::text,event_id::text \
         FROM game_item_decay_retire_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(committed, frozen, "retry retains the frozen root identity");
    let expected = i64::try_from(items.len())?;
    assert_eq!(h.count("game_item_decay_retire_receipts").await?, expected);
    assert_eq!(
        h.count("game_player_death_retirement_edges").await?,
        expected - 1
    );
    assert_eq!(
        h.count("game_item_audit_outbox").await?,
        audits_before + expected
    );
    let edges: Vec<_> = items.windows(2).map(|pair| (pair[1], pair[0])).collect();
    assert_nested_retirement_audits(&h, selected, &edges).await?;
    for item in &items {
        assert_eq!(h.item_state(*item).await?, (0, 2));
    }
    let retired = nested_reset_terminal_snapshot(&h).await?;
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, retired);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_nested_reset_rechecks_drain_after_early_receipt_proofs() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_nested_reset_late_drain_refusal(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "nested late drain test thread panicked")?
        .map_err(Into::into)
}

async fn run_nested_reset_mid_batch_refusal(admin: String) -> TestResult {
    use crate::durability::item_decay_retire::DecayRetireError;
    use crate::durability::{DurabilityError, SqlxFailureClass};
    use crate::item_transfer_postgres_cases::uuid_text;

    let h = Harness::create(admin, "death_nested_mid_batch").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 3).await?;
    assert_eq!(items.len(), 4);
    let selected = items[0];
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    let reset = prepare_nested_reset(&h, &h.root).await?;
    let before = nested_reset_terminal_snapshot(&h).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 0);

    // Refuse the second descendant only after the first has its real terminal
    // writes. The nontransactional counters prove that a false helper result
    // stops the batch before its third child; every original guard stays active.
    let (definition, body): (String, String) = sqlx::query_as(
        "SELECT pg_get_functiondef(p.oid),p.prosrc FROM pg_proc p \
         WHERE p.oid='game_player_death_retire_entry(uuid,numeric,uuid,uuid,smallint,bigint,bigint,text,bigint)'::regprocedure",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(definition.matches(body.as_str()).count(), 1);
    assert_eq!(body.matches("\nBEGIN\n").count(), 1);
    sqlx::raw_sql(
        "CREATE SEQUENCE test_nested_batch_attempts_seq; \
         CREATE SEQUENCE test_nested_batch_refused_seq; \
         GRANT USAGE,SELECT ON SEQUENCE test_nested_batch_attempts_seq,test_nested_batch_refused_seq \
          TO oteryn_game_runtime;",
    )
    .execute(&h.pool)
    .await?;
    let injection = format!(
        "\nBEGIN\n \
         PERFORM nextval('test_nested_batch_attempts_seq'::regclass); \
         IF p_item='{}'::uuid THEN \
          IF NOT EXISTS(SELECT 1 FROM game_item_decay_retire_receipts r \
            JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id \
             AND i.quantity=0 AND i.lifecycle=2 AND i.last_transaction_id=r.transaction_id \
            JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id \
             AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id \
             AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id \
            WHERE r.item_instance_id='{}'::uuid AND r.ground_root_item_instance_id='{}'::uuid \
             AND r.cause_kind='WORLD_RESET' AND r.created_xact_id=pg_current_xact_id()) THEN \
           RAISE EXCEPTION 'mid-batch fixture requires a completed first descendant'; \
          END IF; \
          PERFORM nextval('test_nested_batch_refused_seq'::regclass); \
          RETURN FALSE; \
         END IF;\n",
        uuid_text(items[2]),
        uuid_text(items[3]),
        uuid_text(selected),
    );
    let injected_body = body.replacen("\nBEGIN\n", &injection, 1);
    // Only the captured function and canonical fixture UUIDs enter this
    // disposable-schema script; preserve the original OID and security mode.
    sqlx::raw_sql(sqlx::AssertSqlSafe(definition.replacen(
        body.as_str(),
        &injected_body,
        1,
    )))
    .execute(&h.pool)
    .await?;
    let rejected = h
        .root
        .retire_world_reset_ground(&authority, &h.node, &reset)
        .await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(definition))
        .execute(&h.pool)
        .await?;
    assert!(matches!(
        rejected,
        Err(DecayRetireError::Unavailable(DurabilityError::Database(
            SqlxFailureClass::Database(_)
        )))
    ));
    let attempts: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_batch_attempts_seq")
            .fetch_one(&h.pool)
            .await?;
    let refused: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM test_nested_batch_refused_seq")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        attempts,
        (2, true),
        "no child after the refusal may execute"
    );
    assert_eq!(
        refused,
        (1, true),
        "the first descendant finished before refusal"
    );
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, before);
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 1);
    let frozen: (String, String, String) = sqlx::query_as(
        "SELECT item_instance_id::text,transaction_id::text,event_id::text \
         FROM game_item_decay_retire_reservations",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(frozen.0, uuid_text(selected));

    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    let committed: (String, String, String) = sqlx::query_as(
        "SELECT item_instance_id::text,transaction_id::text,event_id::text \
         FROM game_item_decay_retire_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(committed, frozen, "retry retains the frozen root identity");
    let order: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT item_instance_id::text,cmin::text::bigint,created_xact_id::text \
         FROM game_item_decay_retire_receipts ORDER BY cmin::text::bigint LIMIT 5",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(order.len(), items.len());
    for ((item, _, transaction), expected) in order.iter().zip(items.iter().rev()) {
        assert_eq!(item, &uuid_text(*expected));
        assert_eq!(transaction, &order[0].2);
    }
    assert!(order.windows(2).all(|pair| pair[0].1 < pair[1].1));
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before + 4);
    let edges: Vec<_> = items.windows(2).map(|pair| (pair[1], pair[0])).collect();
    assert_nested_retirement_audits(&h, selected, &edges).await?;
    for item in &items {
        assert_eq!(h.item_state(*item).await?, (0, 2));
    }
    let retired = nested_reset_terminal_snapshot(&h).await?;
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, retired);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_nested_reset_refusal_rolls_back_completed_batch_children() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_nested_reset_mid_batch_refusal(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "nested mid-batch test thread panicked")?
        .map_err(Into::into)
}

struct MaximumDeathTree {
    items: Vec<[u8; 16]>,
    edges: Vec<([u8; 16], [u8; 16])>,
}

async fn append_maximum_tree_item(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    tree: &mut MaximumDeathTree,
    parent: Option<[u8; 16]>,
    key: &str,
) -> TestResult<[u8; 16]> {
    use crate::durability::item_loop_move::{LoopDestination, LoopMoveRequest};

    let item = h.mint(authority, key, 1).await?;
    let ordinal = u64::try_from(tree.items.len())?;
    let definition = if key == BACKPACK {
        backpack_facts()
    } else {
        facts(key, ItemStackClass::NonStackable)
    };
    h.committed(
        authority,
        to_backpack(command(1_000 + ordinal * 2)?, item, definition),
    )
    .await?;
    if let Some(parent) = parent {
        let f = fence()?;
        let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
        let moved = h
            .root
            .commit_item_loop_move(
                &permit,
                authority,
                &h.node,
                &f,
                command(1_001 + ordinal * 2)?,
                &PickupContent,
                LoopMoveRequest {
                    item,
                    count: None,
                    pickup_cell: None,
                    destination: LoopDestination::Container(parent),
                },
            )
            .await?
            .map_err(debug)?;
        assert_eq!(moved.operation, 1);
        assert!(!moved.replayed);
    }
    tree.edges.push((item, parent.unwrap_or(tree.items[0])));
    tree.items.push(item);
    Ok(item)
}

async fn maximum_carried_death_tree(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult<MaximumDeathTree> {
    carried_death_tree_at_item_count(h, authority, 501).await
}

async fn carried_death_tree_at_item_count(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    total: usize,
) -> TestResult<MaximumDeathTree> {
    assert!((500..=501).contains(&total));
    use crate::durability::item_loop_move::ITEM_LOOP_TREE_ITEMS_MAX;
    use crate::item_transfer_postgres_cases::{CHARACTER, STONE};

    assert_eq!(ITEM_LOOP_TREE_ITEMS_MAX, 500);
    let main = h.mint(authority, BACKPACK, 1).await?;
    h.committed(authority, to_slot(command(1)?, main, backpack_facts()))
        .await?;
    initialize(h, authority).await?;
    let mut tree = MaximumDeathTree {
        items: vec![main],
        edges: Vec::new(),
    };
    let mut parents = Vec::new();
    for _ in 0..2 {
        parents.push(append_maximum_tree_item(h, authority, &mut tree, None, BACKPACK).await?);
    }
    let mut leaf_bags = Vec::new();
    for index in 0..24 {
        leaf_bags.push(
            append_maximum_tree_item(h, authority, &mut tree, Some(parents[index / 20]), BACKPACK)
                .await?,
        );
    }
    // MAIN + two direct bags + twenty-four inner bags + the remaining stones.
    // Each parent has at most twenty entries; the main keeps a free staging
    // slot for every normal MINT -> pickup -> loop-move sequence.
    for index in 0..(total - 27) {
        append_maximum_tree_item(h, authority, &mut tree, Some(leaf_bags[index / 20]), STONE)
            .await?;
    }
    assert_eq!((tree.items.len(), tree.edges.len()), (total, total - 1));
    let size: i64 = sqlx::query_scalar("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
        .bind(id(CHARACTER).as_slice())
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(size, i64::try_from(total - 1)?);
    let (owned, deepest): (i64, Option<i32>) = sqlx::query_as("SELECT count(*),max(o.depth) FROM game_item_instances i CROSS JOIN LATERAL game_item_loop_owner(i.item_instance_id) o WHERE o.owner_character=encode($1,'hex')::uuid")
        .bind(id(CHARACTER).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((owned, deepest), (i64::try_from(total)?, Some(3)));
    assert_eq!(h.count("game_item_container_entries").await?, 2);
    assert_eq!(
        h.count("game_item_nested_entries").await?,
        i64::try_from(total - 3)?
    );
    Ok(tree)
}

type MaximumRetirementFunctionCosts = Vec<(i64, String, i64, i64, i64)>;

async fn maximum_retirement_function_checkpoint(h: &Harness, enable: bool) -> TestResult<i32> {
    (match h.root.checkout_semantic_pass().checkout_outcome() { oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(value) => Ok(value), oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => Err(oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(busy)), oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => Err(error), })
        .map_err(debug)?
        .run(move |holder, _deadline| {
            Box::pin(async move {
                if enable {
                    sqlx::query("SET track_functions = 'all'")
                        .execute(&mut **holder)
                        .await?;
                }
                let row = sqlx::query("SELECT pg_backend_pid() AS pid, pg_stat_force_next_flush()")
                    .fetch_one(&mut **holder)
                    .await?;
                Ok(row.try_get::<i32, _>("pid")?)
            })
        })
        .await
        .map_err(|error| debug(error).into())
}

async fn maximum_retirement_function_costs(
    h: &Harness,
) -> TestResult<MaximumRetirementFunctionCosts> {
    let costs: MaximumRetirementFunctionCosts = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        sqlx::query_as(
            "SELECT f.funcid::bigint AS function_oid,f.funcid::regprocedure::text AS function_signature,f.calls,ceil(f.total_time*1000)::bigint,ceil(f.self_time*1000)::bigint FROM pg_stat_user_functions f WHERE f.schemaname='public' AND starts_with(f.funcname,'game_') ORDER BY f.funcid LIMIT 4097",
        )
        .fetch_all(&h.pool),
    )
    .await??;
    if costs.len() > 4096 {
        return Err("MAX501 function profile exceeds its bounded result set".into());
    }
    Ok(costs)
}

async fn report_maximum_retirement_function_costs(
    h: &Harness,
    pid: i32,
    before: MaximumRetirementFunctionCosts,
    committed: bool,
) -> TestResult {
    if committed {
        if maximum_retirement_function_checkpoint(h, false).await? != pid {
            return Err("MAX501 function profile backend changed".into());
        }
    } else {
        // PostgreSQL flushes completed function counters before removing a
        // normally exiting backend from pg_stat_activity, including 25P04.
        // Interrupted calls have no final timing and are deliberately absent.
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            loop {
                let alive: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND pid=$1)",
                )
                .bind(pid)
                .fetch_one(&h.pool)
                .await?;
                if !alive {
                    return Ok::<(), sqlx::Error>(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await??;
    }
    let before: std::collections::BTreeMap<_, _> = before
        .into_iter()
        .map(|(id, _, calls, total, own)| (id, (calls, total, own)))
        .collect();
    let mut delta = Vec::new();
    for (id, name, calls, total, own) in maximum_retirement_function_costs(h).await? {
        let previous = before.get(&id).copied().unwrap_or_default();
        if calls < previous.0 || total < previous.1 || own < previous.2 {
            return Err("MAX501 function counters moved backwards".into());
        }
        if calls > previous.0 {
            delta.push((
                name,
                calls - previous.0,
                total - previous.1,
                own - previous.2,
            ));
        }
    }
    delta.sort_unstable_by_key(|(_, _, _, own)| std::cmp::Reverse(*own));
    eprintln!(
        "[DBG-audit-765f34] MAX501 completed function calls; committed={committed}; interrupted calls omitted"
    );
    for (name, calls, total, own) in delta.into_iter().take(20) {
        eprintln!(
            "[DBG-audit-765f34] MAX501 function={name} calls={calls} total_us={total} self_us={own}"
        );
    }
    Ok(())
}

async fn run_maximum_nested_death_reset(admin: String) -> TestResult {
    use crate::item_transfer_postgres_cases::uuid_text;

    let h = Harness::create(admin, "death_nested_maximum_reset").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let tree = maximum_carried_death_tree(&h, &authority).await?;
    let selected = tree.items[0];
    let before_drop = nested_death_snapshot(&h, selected).await?;
    assert_eq!(
        (before_drop.items.len(), before_drop.placements.len()),
        (500, 500)
    );
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    assert_eq!(nested_death_snapshot(&h, selected).await?, before_drop);
    assert_eq!(h.count("game_item_container_entries").await?, 0);
    assert_eq!(h.count("game_item_nested_entries").await?, 500);
    // A legal 501-item death tree exceeds the separate ContainerSlot allowance.
    // Refusal is ordinary, writes nothing, and precedes the retirement profile.
    let refusal_footprint = h.footprint().await?;
    assert!(matches!(
        h.transfer(
            &authority,
            fence()?,
            to_slot(command(230)?, selected, backpack_facts()),
        )
        .await,
        Err(crate::durability::item_transfer::ItemTransferError::CapacityExceeded)
    ));
    assert_eq!(h.footprint().await?, refusal_footprint);
    assert_eq!(nested_death_snapshot(&h, selected).await?, before_drop);
    assert!(h.on_ground(selected).await?);
    assert_eq!(
        h.count("game_item_transfer_container_promotion_receipts")
            .await?,
        0
    );
    assert_eq!(
        h.count("game_item_transfer_container_promotion_edge_receipts")
            .await?,
        0
    );
    let reset = prepare_nested_reset(&h, &h.root).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    // Every attempt uses the production deadline and durable retry ceiling.
    // Match the retryable errors used by recover_retiring at boot.
    use crate::durability::item_decay_retire::DecayRetireError;
    use crate::durability::item_mint_audit::RL08_RETRY_WORK_UNITS_MAX;
    use crate::durability::{DB_PASS_DEADLINE, DurabilityError};
    // Independent fixture processes can hit the same deadline together.
    let retry_jitter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .subsec_millis();
    let mut remaining = RL08_RETRY_WORK_UNITS_MAX;
    let retirement_elapsed = loop {
        // The fixture's hundreds of moves and each rolled-back batch leave
        // dead tuples. Refresh this private database before the timed attempt.
        sqlx::query("VACUUM (ANALYZE)").execute(&h.pool).await?;
        h.root.await_ready().await?;
        // PostgreSQL function tracking adds timing work to every call in the
        // 501-item transaction. Keep that instrumentation opt-in for diagnosis.
        let function_profile = async {
            if std::env::var_os("OTERYN_TEST_MAX501_FUNCTION_PROFILE").is_none() {
                return Ok(None);
            }
            let pid = maximum_retirement_function_checkpoint(&h, true).await?;
            let before = maximum_retirement_function_costs(&h).await?;
            Ok::<_, Box<dyn std::error::Error>>(Some((pid, before)))
        }
        .await;
        let started = std::time::Instant::now();
        let (retired, profile) =
            crate::durability::world_reset::test_support::profile_maximum_retirement(
                selected,
                h.root
                    .retire_world_reset_ground(&authority, &h.node, &reset),
            )
            .await;
        let retirement_elapsed = started.elapsed();
        match profile {
            Some(profile) => eprintln!("[DBG-audit-765f34] MAX501 {profile}"),
            None => eprintln!("[DBG-audit-765f34] MAX501 profile=missing"),
        }
        match function_profile {
            Ok(Some((pid, before))) => {
                if let Err(error) = report_maximum_retirement_function_costs(
                    &h,
                    pid,
                    before,
                    matches!(&retired, Ok(true)),
                )
                .await
                {
                    eprintln!("[DBG-audit-765f34] MAX501 function profile unavailable: {error}");
                }
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("[DBG-audit-765f34] MAX501 function profile unavailable: {error}");
            }
        }
        remaining -= 1;
        let retryable = matches!(
            &retired,
            Err(DecayRetireError::Unavailable(
                DurabilityError::RootNotReady
                    | DurabilityError::RootPassDeadlineExceeded
                    | DurabilityError::CommitTransactionTimeout
                    | DurabilityError::CommitOutcomeUnknown
            ))
        );
        if remaining > 0 && retryable {
            // PostgreSQL can finish a COMMIT whose answer came too late. Wait until that
            // backend has no transaction left, so both outcomes below are final.
            let settled = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND pid<>pg_backend_pid() AND backend_xid IS NOT NULL)")
                .fetch_one(&h.pool)
                .await?
            {
                assert!(
                    std::time::Instant::now() < settled,
                    "the unanswered retirement must end"
                );
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            if matches!(
                &retired,
                Err(DecayRetireError::Unavailable(
                    DurabilityError::CommitOutcomeUnknown
                ))
            ) && h.count("game_item_decay_retire_receipts").await? == 501
            {
                // The whole tree retired in that commit; the next pass confirms it.
                h.root.await_ready().await?;
                assert!(
                    h.root
                        .retire_world_reset_ground(&authority, &h.node, &reset)
                        .await
                        .map_err(debug)?
                );
                break retirement_elapsed;
            }
            // A failed attempt cannot retire any part of this tree or publish an audit.
            assert_eq!(nested_death_snapshot(&h, selected).await?, before_drop);
            assert_eq!(h.count("game_item_decay_retire_receipts").await?, 0);
            assert_eq!(h.count("game_item_audit_outbox").await?, audits_before);
            eprintln!("[DBG-audit-765f34] MAX501 retry after {retired:?}; remaining={remaining}");
            let attempts = u32::from(RL08_RETRY_WORK_UNITS_MAX - remaining);
            tokio::time::sleep(
                DB_PASS_DEADLINE * attempts
                    + std::time::Duration::from_millis(u64::from(retry_jitter)),
            )
            .await;
            continue;
        }
        assert!(retired.map_err(debug)?);
        break retirement_elapsed;
    };
    eprintln!(
        "DUR-003-MAX-RESET: 501 items completed in {:?}",
        retirement_elapsed
    );
    // These immutable receipts are inserted by separate commands after each
    // item's mutation. Within one physical transaction, cmin orders those
    // INSERTs without adding observer writes to the measured production pass.
    let order: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT r.item_instance_id::text,r.cmin::text::bigint,r.created_xact_id::text FROM game_item_decay_retire_receipts r WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid ORDER BY r.cmin::text::bigint,r.item_instance_id LIMIT 502",
    )
    .bind(selected.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(order.len(), 501);
    let physical_transactions: std::collections::BTreeSet<_> = order
        .iter()
        .map(|(_, _, transaction)| transaction)
        .collect();
    assert_eq!(physical_transactions.len(), 1);
    assert_eq!(
        order.last().map(|(item, _, _)| item),
        Some(&uuid_text(selected))
    );
    let commands: std::collections::BTreeMap<_, _> = order
        .iter()
        .map(|(item, command, _)| (item.clone(), *command))
        .collect();
    assert_eq!(commands.len(), 501);
    for (child, parent) in &tree.edges {
        let child_command = commands.get(&uuid_text(*child)).ok_or("retired child")?;
        let parent_command = commands.get(&uuid_text(*parent)).ok_or("retired parent")?;
        assert!(
            child_command < parent_command,
            "each child receipt must precede its own parent receipt"
        );
    }
    let (transactions, audited): (i64, i64) = sqlx::query_as("SELECT count(DISTINCT r.created_xact_id),count(a.event_id) FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((transactions, audited), (1, 501));
    assert_nested_retirement_audits(&h, selected, &tree.edges).await?;
    assert_eq!(h.count("game_item_decay_retire_receipts").await?, 501);
    assert_eq!(
        h.count("game_item_audit_outbox").await?,
        audits_before + 501
    );
    let (retired, other): (i64, i64) = sqlx::query_as("SELECT count(*) FILTER(WHERE quantity=0 AND lifecycle=2),count(*) FILTER(WHERE quantity<>0 OR lifecycle<>2) FROM game_item_instances")
        .fetch_one(&h.pool).await?;
    assert_eq!((retired, other), (501, 0));
    for relation in [
        "game_item_ground_locations",
        "game_item_container_slots",
        "game_item_container_entries",
        "game_item_nested_entries",
    ] {
        assert_eq!(h.count(relation).await?, 0);
    }
    let retired_rows = nested_death_snapshot(&h, [0; 16]).await?;
    assert_eq!(retired_rows.items.len(), 501);
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    assert_eq!(nested_death_snapshot(&h, [0; 16]).await?, retired_rows);
    assert_eq!(h.count("game_item_decay_retire_receipts").await?, 501);
    assert_eq!(
        h.count("game_item_audit_outbox").await?,
        audits_before + 501
    );
    let replay_order: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT r.item_instance_id::text,r.cmin::text::bigint,r.created_xact_id::text FROM game_item_decay_retire_receipts r WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid ORDER BY r.cmin::text::bigint,r.item_instance_id LIMIT 502",
    )
    .bind(selected.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(replay_order, order);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_nested_maximum_501_item_reset_makes_bounded_atomic_progress() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_maximum_nested_death_reset(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "maximum nested death reset thread panicked")?
        .map_err(Into::into)
}

async fn run_terminal_item_location_guard_refusal(admin: String) -> TestResult {
    let h = Harness::create(admin, "terminal_item_location_guard").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let item = h
        .mint(&authority, crate::item_transfer_postgres_cases::STONE, 1)
        .await?;
    let snapshot = "SELECT row_to_json(i)::text,row_to_json(g)::text FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid";
    let before: (String, String) = sqlx::query_as(snapshot)
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
    let footprint = h.footprint().await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query("UPDATE game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(item.as_slice())
        .bind(id(240).as_slice())
        .execute(&mut *tx)
        .await?;
    assert_eq!(changed.rows_affected(), 1);
    // Run the actual changed callback before the other deferred proofs. A
    // terminal Item must still reject its surviving Ground custody; no trigger
    // is disabled or replaced, and the rejected transaction is rolled back.
    match sqlx::query("SET CONSTRAINTS game_item_instance_location_exclusive IMMEDIATE")
        .execute(&mut *tx)
        .await
    {
        Err(sqlx::Error::Database(error)) => {
            assert_eq!(error.code().as_deref(), Some("23514"));
            assert!(error.message().contains("exactly one location"));
        }
        other => {
            return Err(format!("expected terminal Item location refusal, got {other:?}").into());
        }
    }
    tx.rollback().await?;
    let after: (String, String) = sqlx::query_as(snapshot)
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(after, before);
    assert_eq!(h.footprint().await?, footprint);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_terminal_item_update_still_rejects_surviving_custody() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_terminal_item_location_guard_refusal(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "terminal Item location guard test thread panicked")?
        .map_err(Into::into)
}

async fn run_terminal_item_receipt_collision(admin: String) -> TestResult {
    use crate::item_transfer_postgres_cases::CHARACTER;

    let h = Harness::create(admin, "terminal_item_receipt_collision").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 2).await?;
    let selected = items[0];
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    let reset = prepare_nested_reset(&h, &h.root).await?;
    let before = nested_reset_terminal_snapshot(&h).await?;

    // Obtain the real owner's frozen root reservation, then refuse its first
    // terminal write. All production guards remain installed and active.
    sqlx::raw_sql(
        "CREATE SEQUENCE test_terminal_collision_stop; \
         CREATE FUNCTION test_terminal_collision_stop() RETURNS trigger LANGUAGE plpgsql AS $$ \
          BEGIN IF NEW.lifecycle=2 THEN \
           PERFORM nextval('test_terminal_collision_stop'::regclass); \
           RAISE EXCEPTION 'fixture stops before terminal Item write'; \
          END IF; RETURN NEW; END $$; \
         CREATE TRIGGER test_terminal_collision_stop BEFORE UPDATE ON game_item_instances \
          FOR EACH ROW EXECUTE FUNCTION test_terminal_collision_stop(); \
         GRANT USAGE,SELECT ON SEQUENCE test_terminal_collision_stop TO oteryn_game_runtime;",
    )
    .execute(&h.pool)
    .await?;
    let stopped = h
        .root
        .retire_world_reset_ground(&authority, &h.node, &reset)
        .await;
    sqlx::raw_sql(
        "DROP TRIGGER test_terminal_collision_stop ON game_item_instances; \
         DROP FUNCTION test_terminal_collision_stop();",
    )
    .execute(&h.pool)
    .await?;
    assert!(stopped.is_err());
    let reached: bool = sqlx::query_scalar("SELECT is_called FROM test_terminal_collision_stop")
        .fetch_one(&h.pool)
        .await?;
    assert!(reached, "the real owner reached its terminal Item write");
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, before);
    assert_eq!(h.count("game_item_decay_retire_reservations").await?, 1);
    let frozen: (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(transaction_id),quantity_before \
         FROM game_item_decay_retire_reservations WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(frozen.1, 1);
    let footprint = h.footprint().await?;
    assert_eq!(h.count("game_item_house_shape_proofs").await?, 0);

    let mut tx = h.pool.begin().await?;
    // This private evidence is deliberately conflicting. Its foreign key and
    // full House proof are deferred; the Item BEFORE guard must refuse first.
    let proof = sqlx::query(
        "INSERT INTO game_item_house_shape_proofs( \
          transaction_id,event_id,game_session_id,command_id,character_id,world_id,house_key, \
          shape,item_instance_id,quantity_before,state_revision_before, \
          definition_family,definition_production_key,definition_revision_ref,key_number,source_kind, \
          reclaim_subject,provenance_before,scope_generation,connection_generation,lease_generation, \
          content_revision,ruleset_revision) \
         SELECT r.transaction_id,r.event_id,i.item_instance_id,1,encode($2,'hex')::uuid,i.world_id, \
          'collision-fixture',5,i.item_instance_id,i.quantity,i.state_revision, \
          i.definition_family,i.definition_production_key,i.definition_revision_ref,0,1, \
          encode($2,'hex')::uuid,1,1,1,1,'content-1','ruleset-1' \
         FROM game_item_decay_retire_reservations r JOIN game_item_instances i USING(item_instance_id) \
         WHERE r.item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .bind(id(CHARACTER).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(proof.rows_affected(), 1);
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    match sqlx::query(
        "UPDATE game_item_instances SET quantity=0,lifecycle=2, \
         last_transaction_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .bind(frozen.0.as_slice())
    .execute(&mut *tx)
    .await
    {
        Err(sqlx::Error::Database(error)) => {
            assert_eq!(error.code().as_deref(), Some("23514"));
            assert_eq!(error.message(), "house transfer preserves item state");
        }
        other => {
            return Err(
                format!("expected immediate House receipt collision, got {other:?}").into(),
            );
        }
    }
    tx.rollback().await?;
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, before);
    assert_eq!(h.footprint().await?, footprint);
    assert_eq!(h.count("game_item_house_shape_proofs").await?, 0);
    assert!(
        h.root
            .retire_world_reset_ground(&authority, &h.node, &reset)
            .await
            .map_err(debug)?
    );
    for item in items {
        assert_eq!(h.item_state(item).await?, (0, 2));
    }
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_terminal_item_keeps_competing_receipt_guard() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_terminal_item_receipt_collision(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "terminal Item receipt collision thread panicked")?
        .map_err(Into::into)
}

async fn run_terminal_item_nested_contents_refusal(admin: String) -> TestResult {
    let h = Harness::create(admin, "terminal_item_nested_contents").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 2).await?;
    let selected = items[0];
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    assert_eq!(h.count("game_item_nested_entries").await?, 2);
    let before = nested_reset_terminal_snapshot(&h).await?;
    let footprint = h.footprint().await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_item_instances SET quantity=0,lifecycle=2, \
         last_transaction_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .bind(id(240).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    let removed = sqlx::query(
        "DELETE FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(removed.rows_affected(), 1);
    // The root has no custody, but its real normalized nested child survives.
    // Execute the actual location callback before other deferred proof errors.
    match sqlx::query("SET CONSTRAINTS game_item_instance_location_exclusive IMMEDIATE")
        .execute(&mut *tx)
        .await
    {
        Err(sqlx::Error::Database(error)) => {
            assert_eq!(error.code().as_deref(), Some("23514"));
            assert_eq!(
                error.message(),
                "a retired item cannot hold nested contents"
            );
        }
        other => {
            return Err(format!("expected retired parent contents refusal, got {other:?}").into());
        }
    }
    tx.rollback().await?;
    assert_eq!(nested_reset_terminal_snapshot(&h).await?, before);
    assert_eq!(h.footprint().await?, footprint);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_terminal_item_without_custody_still_rejects_nested_contents() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_terminal_item_nested_contents_refusal(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "terminal Item nested contents thread panicked")?
        .map_err(Into::into)
}

/// Qualified test Content keeps the same weights for the whole scenario. One
/// additional carried bag makes the complete incoming tree exactly one unit
/// overweight; dropping that bag admits the same tree at the exact capacity.
struct WeightedDeathPickup {
    stone_weight: u32,
}

impl crate::durability::item_transfer::ItemWeightLookup for WeightedDeathPickup {
    fn generation_digest(&self) -> [u8; 32] {
        [0xd1; 32]
    }

    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        use crate::durability::item_transfer::ItemWeightLookup;
        let ordinary = ItemWeightLookup::weight_of(&PickupContent, definition)?;
        Ok(
            if definition.production_key == crate::item_transfer_postgres_cases::STONE {
                self.stone_weight
            } else {
                ordinary
            },
        )
    }
}

impl crate::durability::item_loop_move::ItemLoopContent for WeightedDeathPickup {
    fn loop_content_digest(&self) -> [u8; 32] {
        DIGEST
    }

    fn loop_facts(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        use crate::durability::item_loop_move::ItemLoopContent;
        let mut value = ItemLoopContent::loop_facts(&PickupContent, definition)?;
        if definition.production_key == crate::item_transfer_postgres_cases::STONE {
            value.weight = Some(self.stone_weight);
        }
        Some(value)
    }
}

fn nested_death_cell() -> Vec<u8> {
    vec![0, 0, 0, 12, 0, 0, 0, 13, 0, 7]
}

async fn drop_unselected_death_root(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    selected: [u8; 16],
    historical: bool,
) -> TestResult {
    let f = fence()?;
    let mut gameplay = CurrentCharacterGameplayFence {
        character_id: f.character_id,
        game_session_id: f.game_session_id,
        connection_generation: f.connection_generation,
        character_lease_generation: f.character_lease_generation,
        runtime_scope: f.runtime_scope,
        scope_ownership_generation: f.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(h.character_revision().await?.parse()?)
            .map_err(debug)?,
    };
    let mut intent = death()?;
    intent.death_cell.spatial_position = nested_death_cell();
    h.root
        .commit_character_death(authority, &h.node, gameplay, intent)
        .await
        .map_err(debug)?;
    if historical {
        // A disposable database models the previously valid writer version.
        // Only the new representation-conversion trigger is absent while the
        // real death writer runs; every existing custody/fence guard remains on.
        sqlx::query("ALTER TABLE game_player_death_item_records DISABLE TRIGGER game_player_death_container_normalize")
            .execute(&h.pool).await?;
    }
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let dropped = h
        .root
        .commit_player_death_drop(
            &permit,
            authority,
            &h.node,
            f,
            PlayerDeathDropCause {
                death_occurrence: id(170),
                item_instance: selected,
            },
            request(180),
        )
        .await;
    if historical {
        sqlx::query("ALTER TABLE game_player_death_item_records ENABLE TRIGGER game_player_death_container_normalize")
            .execute(&h.pool).await?;
    }
    assert_eq!(dropped?, PlayerDeathItemOutcome::Written);
    drop(permit);
    gameplay.expected_character_revision =
        CharacterRevision::new(h.character_revision().await?.parse()?).map_err(debug)?;
    assert!(
        h.root
            .consume_pending_respawn(
                authority,
                &h.node,
                gameplay,
                Some(PlayerDeathOccurrence::from_bytes(id(170)).map_err(debug)?)
            )
            .await
            .map_err(debug)?
            .is_some()
    );
    Ok(())
}

async fn reject_unproven_custody_change(
    h: &Harness,
    child: [u8; 16],
    normalization: bool,
) -> TestResult {
    let before = nested_death_snapshot(h, [0; 16]).await?;
    let footprint = h.footprint().await?;
    let direct = h.count("game_item_container_entries").await?;
    let nested = h.count("game_item_nested_entries").await?;
    let ground: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g ORDER BY item_instance_id LIMIT 10")
        .fetch_all(&h.pool).await?;
    let receipts = h.count("game_item_loop_move_receipts").await?;
    let lines = h.count("game_item_loop_move_lines").await?;
    let mutations: &[&str] = if normalization {
        &[
            "WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id FROM moved",
        ]
    } else {
        &[
            "DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid",
            "UPDATE game_item_nested_entries SET placement_ordinal=placement_ordinal+1 WHERE item_instance_id=encode($1,'hex')::uuid",
        ]
    };
    for statement in mutations {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let write = sqlx::query(sqlx::AssertSqlSafe(*statement))
            .bind(child.as_slice())
            .execute(&mut *tx)
            .await;
        let result = match write {
            Ok(_) => tx.commit().await,
            Err(error) => {
                tx.rollback().await?;
                Err(error)
            }
        };
        assert!(
            result.is_err(),
            "private conversion evidence must not authorize an unproven custody write"
        );
        assert_eq!(nested_death_snapshot(h, [0; 16]).await?, before);
        assert_eq!(h.footprint().await?, footprint);
        assert_eq!(h.count("game_item_container_entries").await?, direct);
        assert_eq!(h.count("game_item_nested_entries").await?, nested);
        assert_eq!(h.count("game_item_loop_move_receipts").await?, receipts);
        assert_eq!(h.count("game_item_loop_move_lines").await?, lines);
        let after: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g ORDER BY item_instance_id LIMIT 10")
            .fetch_all(&h.pool).await?;
        assert_eq!(after, ground);
    }
    Ok(())
}

async fn run_nested_death_pickup(
    admin: String,
    other_character: bool,
    historical: bool,
    already_carried: bool,
    house_mode: u8,
) -> TestResult {
    use crate::corpse_transfer_postgres_cases::{
        SECOND_CHARACTER, SECOND_SESSION, command_of, fence_of, seed_second_character,
    };
    use crate::durability::item_loop_move::{
        LoopDestination, LoopGround, LoopMoveRefusal, LoopMoveRequest,
    };
    use crate::durability::item_transfer::ItemTransferOutcome;
    use crate::item_transfer_postgres_cases::{CHARACTER, SESSION, uuid_text};

    // Each routed test owns a distinct retained recovery directory, including
    // when the test harness runs all four scenarios concurrently in one PID.
    let tag = match (other_character, historical, already_carried, house_mode) {
        (_, true, true, 1) => "death_carried_house_admission",
        (_, true, true, 2) => "death_carried_house_service",
        (false, true, true, _) => "death_carried_historical_same",
        (true, true, true, _) => "death_carried_historical_other",
        (false, false, _, _) => "death_nested_pickup_same",
        (true, false, _, _) => "death_nested_pickup_other",
        (false, true, false, _) => "death_nested_pickup_historical_same",
        (true, true, false, _) => "death_nested_pickup_historical_other",
    };
    let h = Harness::create(admin, tag).await?;
    if other_character {
        seed_second_character(&h.pool).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    // A main root of height two can legally become an entry at depth one.
    // The depth-eight death/reset cases intentionally cannot use that target.
    let items = carried_chain(&h, &authority, 2).await?;
    let selected = items[0];
    let before_drop = nested_death_snapshot(&h, selected).await?;
    assert_eq!(
        (before_drop.items.len(), before_drop.placements.len()),
        (2, 2)
    );
    reject_unproven_custody_change(&h, items[1], true).await?;
    drop_unselected_death_root(&h, &authority, selected, historical).await?;
    assert_eq!(nested_death_snapshot(&h, selected).await?, before_drop);
    assert_eq!(
        h.count("game_item_container_entries").await?,
        i64::from(historical)
    );
    assert_eq!(
        h.count("game_item_nested_entries").await?,
        if historical { 1 } else { 2 }
    );
    if !historical {
        reject_unproven_custody_change(&h, items[1], false).await?;
    }
    let (receiver, session) = if other_character {
        (SECOND_CHARACTER, SECOND_SESSION)
    } else {
        (CHARACTER, SESSION)
    };
    let f = fence_of(receiver, session)?;
    let destination = h.mint(&authority, BACKPACK, 1).await?;
    assert!(matches!(
        h.transfer(
            &authority,
            f,
            to_slot(command_of(session, 200)?, destination, backpack_facts())
        )
        .await
        .map_err(debug)?,
        ItemTransferOutcome::Committed(_)
    ));
    initialize_for(&h, &authority, &f, command_of(session, 202)?).await?;
    let ballast = h.mint(&authority, BACKPACK, 1).await?;
    assert!(matches!(
        h.transfer(
            &authority,
            f,
            to_backpack(command_of(session, 201)?, ballast, backpack_facts())
        )
        .await
        .map_err(debug)?,
        ItemTransferOutcome::Committed(_)
    ));
    let (level, vocation): (i64, Option<String>) = sqlx::query_as("SELECT p.level,b.vocation FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id) WHERE p.character_id=encode($1,'hex')::uuid")
        .bind(id(receiver).as_slice()).fetch_one(&h.pool).await?;
    let capacity = oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(
        u32::try_from(level)?,
        vocation.as_deref().unwrap_or("none"),
    )
    .map_err(debug)?;
    // Destination main, incoming main and its inner bag weigh one each.
    let content = WeightedDeathPickup {
        stone_weight: u32::try_from(capacity.checked_sub(3).ok_or("capacity")?)?,
    };
    let movement = LoopMoveRequest {
        item: selected,
        count: None,
        pickup_cell: Some(nested_death_cell()),
        destination: LoopDestination::MainBackpack,
    };
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let before_refusal = nested_death_snapshot(&h, [0; 16]).await?;
    let footprint = h.footprint().await?;
    let receipts = h.count("game_item_loop_move_receipts").await?;
    let ground_before: String = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        h.root
            .commit_item_loop_move(
                &permit,
                &authority,
                &h.node,
                &f,
                command_of(session, 210)?,
                &content,
                movement.clone()
            )
            .await?,
        Err(LoopMoveRefusal::Overweight)
    );
    assert_eq!(nested_death_snapshot(&h, [0; 16]).await?, before_refusal);
    assert_eq!(h.footprint().await?, footprint);
    assert_eq!(h.count("game_item_loop_move_receipts").await?, receipts);
    let ground_after: String = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(ground_after, ground_before);
    // The occupied death tile admits only its existing placement pins. Reuse
    // those actual facts when removing the ballast through the real Ground owner.
    let (ballast_position, ballast_map, ballast_content, ballast_context): (
        Vec<u8>,
        String,
        String,
        Vec<u8>,
    ) = sqlx::query_as("SELECT spatial_position,map_revision,content_revision,native_room_placement_context FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    let moved = h
        .root
        .commit_item_loop_move(
            &permit,
            &authority,
            &h.node,
            &f,
            command_of(session, 211)?,
            &content,
            LoopMoveRequest {
                item: ballast,
                count: None,
                pickup_cell: None,
                destination: LoopDestination::Ground(LoopGround {
                    spatial_position: ballast_position,
                    map_revision: ballast_map,
                    content_revision: ballast_content,
                    placement_context: ballast_context,
                }),
            },
        )
        .await?
        .map_err(debug)?;
    assert_eq!(moved.operation, 4);
    assert!(!moved.replayed);
    let before_pickup = nested_death_snapshot(&h, selected).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    let receipts_before = h.count("game_item_loop_move_receipts").await?;
    let lines_before = h.count("game_item_loop_move_lines").await?;
    if already_carried {
        // Only the new hook is absent while the real older pickup writer runs.
        sqlx::query("ALTER TABLE game_item_loop_move_lines DISABLE TRIGGER game_player_death_container_normalize")
            .execute(&h.pool).await?;
    }
    let pickup = h
        .root
        .commit_item_loop_move(
            &permit,
            &authority,
            &h.node,
            &f,
            command_of(session, 212)?,
            &content,
            movement.clone(),
        )
        .await?
        .map_err(debug)?;
    if already_carried {
        sqlx::query("ALTER TABLE game_item_loop_move_lines ENABLE TRIGGER game_player_death_container_normalize")
            .execute(&h.pool).await?;
        reconcile_already_carried_death_tree(
            &h,
            &authority,
            &f,
            &items,
            other_character,
            house_mode,
        )
        .await?;
    }
    assert_eq!(pickup.operation, 5);
    assert!(!pickup.replayed);
    assert!(!h.on_ground(selected).await?);
    assert_eq!(nested_death_snapshot(&h, selected).await?, before_pickup);
    assert_eq!(h.count("game_item_container_entries").await?, 1);
    assert_eq!(h.count("game_item_nested_entries").await?, 2);
    assert_eq!(
        h.count("game_item_loop_move_receipts").await?,
        receipts_before + 1
    );
    // Ordinary loop moves preserve the Type2 outbox and write their own receipt/line.
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before);
    assert_eq!(
        h.count("game_item_loop_move_lines").await?,
        lines_before + 1
    );
    let pickup_rows: Vec<(String, String)> = sqlx::query_as("SELECT to_jsonb(r)::text,to_jsonb(l)::text FROM game_item_loop_move_receipts r JOIN game_item_loop_move_lines l USING(transaction_id) WHERE r.transaction_id=encode($1,'hex')::uuid AND r.event_id=encode($2,'hex')::uuid AND r.character_id=encode($3,'hex')::uuid AND r.operation=5 AND r.line_count=1 AND l.line_ordinal=1 AND l.item_instance_id=encode($4,'hex')::uuid AND l.from_kind=3 AND l.to_kind=1 AND l.to_parent_item_instance_id=encode($5,'hex')::uuid AND l.quantity_before=1 AND l.quantity_after=1 AND l.created_xact_id=r.created_xact_id")
        .bind(pickup.transaction_id.as_slice())
        .bind(pickup.event_id.as_slice())
        .bind(id(receiver).as_slice())
        .bind(selected.as_slice())
        .bind(destination.as_slice())
        .fetch_all(&h.pool).await?;
    assert_eq!(pickup_rows.len(), 1, "one exact Ground-to-main root line");
    for (index, item) in items.iter().enumerate() {
        let actual: (Option<String>, Option<i32>) = sqlx::query_as(
            "SELECT owner_character::text,depth FROM game_item_loop_owner(encode($1,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            actual,
            (
                Some(uuid_text(id(receiver))),
                Some(i32::try_from(index)? + 1)
            )
        );
    }
    for (container, parent, child) in [
        (destination, None, selected),
        (selected, Some(destination), items[1]),
        (items[1], Some(selected), items[2]),
    ] {
        let view = h
            .root
            .read_item_loop_container(&authority, f.character_id, container)
            .await?
            .ok_or("carried death container view")?;
        assert_eq!(view.container.item_instance_id, container);
        assert_eq!(view.parent, parent);
        assert_eq!(view.entries.len(), 1);
        assert_eq!(view.entries[0].item.item_instance_id, child);
        assert_eq!(view.entries[0].item.quantity, 1);
        let ordinal: String = sqlx::query_scalar("SELECT placement_ordinal::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid UNION ALL SELECT placement_ordinal::text FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(child.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(view.entries[0].placement_ordinal, ordinal.parse::<u64>()?);
        if other_character {
            assert!(
                h.root
                    .read_item_loop_container(&authority, fence()?.character_id, container)
                    .await?
                    .is_none()
            );
        }
    }
    let written = nested_death_snapshot(&h, [0; 16]).await?;
    let replay = h
        .root
        .commit_item_loop_move(
            &permit,
            &authority,
            &h.node,
            &f,
            command_of(session, 212)?,
            &content,
            movement,
        )
        .await?
        .map_err(debug)?;
    assert!(replay.replayed);
    assert_eq!(
        (replay.transaction_id, replay.event_id, replay.operation),
        (pickup.transaction_id, pickup.event_id, pickup.operation)
    );
    assert_eq!(replay.floor_effect, None);
    assert_eq!(nested_death_snapshot(&h, [0; 16]).await?, written);
    assert_eq!(
        h.count("game_item_loop_move_receipts").await?,
        receipts_before + 1
    );
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before);
    assert_eq!(
        h.count("game_item_loop_move_lines").await?,
        lines_before + 1
    );
    let replay_rows: Vec<(String, String)> = sqlx::query_as("SELECT to_jsonb(r)::text,to_jsonb(l)::text FROM game_item_loop_move_receipts r JOIN game_item_loop_move_lines l USING(transaction_id) WHERE r.transaction_id=encode($1,'hex')::uuid ORDER BY l.line_ordinal")
        .bind(pickup.transaction_id.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(replay_rows, pickup_rows);
    drop(permit);
    reject_unproven_custody_change(&h, items[1], false).await?;
    drop(authority);
    drop(seal);
    h.cleanup().await
}

fn nested_death_pickup_case(
    other_character: bool,
    historical: bool,
    already_carried: bool,
    house_mode: u8,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_nested_death_pickup(
                    admin,
                    other_character,
                    historical,
                    already_carried,
                    house_mode,
                ))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "nested death pickup thread panicked")?
        .map_err(Into::into)
}

#[test]
fn player_death_nested_backpack_pickup_same_owner_honors_complete_weight() -> TestResult {
    nested_death_pickup_case(false, false, false, 0)
}

#[test]
fn player_death_nested_backpack_pickup_changes_every_descendant_owner() -> TestResult {
    nested_death_pickup_case(true, false, false, 0)
}

#[test]
fn player_death_nested_historical_backpack_pickup_same_owner_is_atomic() -> TestResult {
    nested_death_pickup_case(false, true, false, 0)
}

#[test]
fn player_death_nested_historical_backpack_pickup_changes_every_descendant_owner() -> TestResult {
    nested_death_pickup_case(true, true, false, 0)
}

#[test]
fn historical_carried_death_tree_reconciles_at_current_inventory_admission() -> TestResult {
    nested_death_pickup_case(false, true, true, 0)
}

#[test]
fn historical_carried_death_tree_reconciles_to_current_receiver_without_rewriting_history()
-> TestResult {
    nested_death_pickup_case(true, true, true, 0)
}

async fn reconcile_already_carried_death_tree(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    f: &crate::durability::item_transfer::CurrentCharacterItemFence,
    items: &[[u8; 16]],
    other_character: bool,
    house_mode: u8,
) -> TestResult {
    use crate::durability::item_use::ItemUseError;
    use crate::durability::runtime_scope_assignment::{BootstrapSecret, NodeIncarnationProof};
    use crate::item_transfer_postgres_cases::uuid_text;

    let source_channel_fence = *f;
    let house_fence = if house_mode > 0 {
        Some(enter_carried_test_house(h, authority, f).await?)
    } else {
        None
    };
    let f = house_fence.as_ref().unwrap_or(f);
    assert_eq!(h.count("game_item_container_entries").await?, 2);
    assert_eq!(h.count("game_item_nested_entries").await?, 1);
    let old_owner: Option<String> = sqlx::query_scalar(
        "SELECT owner_character::text FROM game_item_loop_owner(encode($1,'hex')::uuid)",
    )
    .bind(items[1].as_slice())
    .fetch_one(&h.pool)
    .await?;
    // Migration0531 already stopped trusting a direct edge's historical
    // Character annotation: this child's parent is no longer a MAIN slot.
    assert_eq!(old_owner, None, "legacy child has no current MAIN owner");
    let historical_edge: (String, String) = sqlx::query_as(
        "SELECT character_id::text,parent_item_instance_id::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(items[1].as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        historical_edge,
        (
            uuid_text(id(crate::item_transfer_postgres_cases::CHARACTER)),
            uuid_text(items[0]),
        )
    );
    let current_root_owner: (Option<String>, Option<i32>) = sqlx::query_as(
        "SELECT owner_character::text,depth FROM game_item_loop_owner(encode($1,'hex')::uuid)",
    )
    .bind(items[0].as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        current_root_owner,
        (Some(uuid_text(*f.character_id.as_bytes())), Some(1))
    );
    // Recovery-only views remain read-only, even though this old representation
    // cannot yet show a dropped root's direct entries as a nested container.
    let view = h
        .root
        .read_item_loop_container(authority, f.character_id, items[0])
        .await?
        .ok_or("historical root view")?;
    assert!(view.entries.is_empty());
    let before = nested_death_snapshot(h, [0; 16]).await?;
    let direct: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(e)::text FROM game_item_container_entries e ORDER BY item_instance_id LIMIT 10")
        .fetch_all(&h.pool).await?;
    let history = carried_death_history(h).await?;
    let mut wrong_connection = *f;
    wrong_connection.connection_generation = ConnectionGeneration::new(2).map_err(debug)?;
    let mut wrong_lease = *f;
    wrong_lease.character_lease_generation += 1;
    let mut wrong_scope = *f;
    wrong_scope.scope_ownership_generation =
        crate::foundation::ScopeOwnershipGeneration::new(2).map_err(debug)?;
    let mut wrong_character = *f;
    wrong_character.character_id = if other_character {
        fence()?.character_id
    } else {
        crate::domain::CharacterId::from_bytes(id(155)).map_err(debug)?
    };
    for invalid in [wrong_connection, wrong_lease, wrong_scope, wrong_character] {
        assert!(matches!(
            read_carried_test_inventory(h, authority, &h.node, invalid, house_mode).await,
            Err(ItemUseError::AuthorityRejected)
        ));
        assert_eq!(nested_death_snapshot(h, [0; 16]).await?, before);
        assert_eq!(h.count("game_carried_death_reconciliations").await?, 0);
    }
    if house_mode > 0 {
        // House identity and retained source Channel are independent bindings;
        // neither the current House nor the retired Channel may act as activity.
        assert!(matches!(
            h.root
                .read_house_carried_inventory(authority, &h.node, *f, id(155))
                .await,
            Err(crate::durability::DurabilityError::InvalidStoredState)
        ));
        let mut wrong_house = *f;
        wrong_house.runtime_scope = crate::durability::house_scope_handoff::HouseId::new(
            f.runtime_scope.world_id(),
            "oteryn:content.house.admiral_s_avenue_2",
        )
        .ok_or("other House")?
        .runtime_scope()?;
        assert!(matches!(
            h.root
                .read_house_carried_inventory(authority, &h.node, wrong_house, id(CHANNEL))
                .await,
            Err(crate::durability::DurabilityError::InvalidStoredState)
        ));
        assert!(matches!(
            h.root.read_item_use_inventory(authority, &h.node, *f).await,
            Err(ItemUseError::AuthorityRejected)
        ));
        assert!(matches!(
            h.root
                .read_item_use_inventory(authority, &h.node, source_channel_fence)
                .await,
            Err(ItemUseError::AuthorityRejected)
        ));
        assert_eq!(nested_death_snapshot(h, [0; 16]).await?, before);
        assert_eq!(h.count("game_carried_death_reconciliations").await?, 0);
    }
    let wrong_node =
        NodeIncarnationProof::new(h.node.fact(), BootstrapSecret::from_bytes([255; 32]));
    assert!(matches!(
        read_carried_test_inventory(h, authority, &wrong_node, *f, house_mode).await,
        Err(ItemUseError::AuthorityRejected)
    ));
    // A downstream conversion refusal must roll back the private journal and
    // every earlier representation write; the owner can then retry normally.
    sqlx::raw_sql("CREATE FUNCTION test_carried_death_refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'test carried conversion refusal' USING ERRCODE='23514'; END $$; CREATE TRIGGER test_carried_death_refuse BEFORE INSERT ON game_item_nested_entries FOR EACH ROW EXECUTE FUNCTION test_carried_death_refuse();")
        .execute(&h.pool).await?;
    let failed = read_carried_test_inventory(h, authority, &h.node, *f, house_mode).await;
    sqlx::raw_sql("DROP TRIGGER test_carried_death_refuse ON game_item_nested_entries; DROP FUNCTION test_carried_death_refuse();")
        .execute(&h.pool).await?;
    assert!(matches!(failed, Err(ItemUseError::Unavailable(_))));
    assert_eq!(nested_death_snapshot(h, [0; 16]).await?, before);
    let direct_after: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(e)::text FROM game_item_container_entries e ORDER BY item_instance_id LIMIT 10")
        .fetch_all(&h.pool).await?;
    assert_eq!(direct_after, direct);
    assert_eq!(h.count("game_carried_death_reconciliations").await?, 0);
    assert_eq!(h.count("game_carried_death_edges").await?, 0);
    let inventory = read_carried_test_inventory(h, authority, &h.node, *f, house_mode)
        .await
        .map_err(debug)?;
    assert!(
        inventory
            .nested
            .iter()
            .any(|(_, entry)| entry.item.item_instance_id == items[1])
    );
    assert!(
        inventory
            .nested
            .iter()
            .any(|(_, entry)| entry.item.item_instance_id == items[2])
    );
    assert_eq!(nested_death_snapshot(h, [0; 16]).await?, before);
    assert_eq!(carried_death_history(h).await?, history);
    assert_eq!(h.count("game_carried_death_reconciliations").await?, 1);
    assert_eq!(h.count("game_carried_death_edges").await?, 2);
    read_carried_test_inventory(h, authority, &h.node, *f, house_mode)
        .await
        .map_err(debug)?;
    assert_eq!(h.count("game_carried_death_reconciliations").await?, 1);
    assert_eq!(carried_death_history(h).await?, history);
    for statement in [
        "INSERT INTO game_carried_death_reconciliations(transaction_id) SELECT game_character_uuid_v7()",
        "INSERT INTO game_carried_death_edges(transaction_id) SELECT game_character_uuid_v7()",
        "UPDATE game_carried_death_reconciliations SET fence='{}'::jsonb",
        "DELETE FROM game_carried_death_edges",
    ] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(statement))
                .execute(&mut *tx)
                .await
                .is_err()
        );
        tx.rollback().await?;
    }
    let stored_fence: String =
        sqlx::query_scalar("SELECT fence::text FROM game_carried_death_reconciliations")
            .fetch_one(&h.pool)
            .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let refused = sqlx::query("SELECT game_carried_death_reconcile($1::text::jsonb,$2)")
        .bind(stored_fence)
        .bind([255_u8; 32].as_slice())
        .execute(&mut *tx)
        .await;
    assert_eq!(
        refused
            .err()
            .and_then(|error| error
                .as_database_error()
                .and_then(|e| e.code())
                .map(|code| code.into_owned()))
            .as_deref(),
        Some("23514")
    );
    tx.rollback().await?;
    assert_eq!(carried_death_history(h).await?, history);
    Ok(())
}

#[test]
fn historical_carried_death_tree_reconciles_under_current_house_custody() -> TestResult {
    nested_death_pickup_case(true, true, true, 1)
}

#[test]
fn historical_carried_death_tree_reconciles_before_current_house_service_read() -> TestResult {
    nested_death_pickup_case(true, true, true, 2)
}

async fn read_carried_test_inventory(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    f: crate::durability::item_transfer::CurrentCharacterItemFence,
    house_mode: u8,
) -> Result<crate::durability::item_use::ItemUseInventory, crate::durability::item_use::ItemUseError>
{
    use crate::durability::{DurabilityError, item_use::ItemUseError};
    if house_mode == 0 {
        return h.root.read_item_use_inventory(authority, node, f).await;
    }
    let result = if house_mode == 1 {
        h.root
            .read_house_carried_inventory(authority, node, f, id(CHANNEL))
            .await
    } else {
        h.root
            .read_hireling_use_inventory(authority, node, f, id(CHANNEL))
            .await
    };
    result.map_err(|error| match error {
        DurabilityError::InvalidStoredState => ItemUseError::AuthorityRejected,
        other => ItemUseError::Unavailable(other),
    })
}

pub(super) async fn enter_carried_test_house(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    f: &crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult<crate::durability::item_transfer::CurrentCharacterItemFence> {
    use crate::durability::house_scope_handoff::{
        HouseCommitOutcome, HouseEntryCommit, HouseEntryRequest, HouseHandoffDirection, HouseId,
        HousePrepareOutcome, HouseScopeAssignmentCommand, HouseScopeAssignmentOutcome,
        HouseScopeAssignmentRequest,
    };
    use crate::durability::runtime_scope_assignment::{ControlActor, OperationKey};
    // Match the real retained source-session membership expected by native
    // handoff, using the existing House fixture's complete one-session ledger.
    sqlx::query(
        "INSERT INTO game_durability_session_use_ledgers VALUES(encode($1,'hex')::uuid,1,true,1,1)",
    )
    .bind(f.character_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_durability_session_use_memberships VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL)")
        .bind(f.game_session_id.as_bytes().as_slice()).bind(f.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
    let house_key = "oteryn:content.house.admiral_s_avenue_1";
    let house = HouseId::new(f.runtime_scope.world_id(), house_key).ok_or("test House identity")?;
    sqlx::query(include_str!("../owned_house_fixture.sql"))
        .bind(f.runtime_scope.world_id().as_bytes().as_slice())
        .bind(house_key)
        .bind(f.character_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,1")
        .bind(f.runtime_scope.world_id().as_bytes().as_slice()).bind(house_key).execute(&h.pool).await?;
    assert!(matches!(
        h.root
            .assign_house_scope(HouseScopeAssignmentRequest {
                operation_key: OperationKey::from_bytes([220; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                actor_role: "oteryn_test_admin".into(),
                command: HouseScopeAssignmentCommand::Assign {
                    house: house.clone(),
                    target: h.node.fact()
                },
            })
            .await
            .map_err(debug)?,
        HouseScopeAssignmentOutcome::Committed(_)
    ));
    let request = HouseEntryRequest {
        direction: HouseHandoffDirection::Entry,
        handoff_id: id(221),
        character_id: crate::foundation::CharacterId::decode(f.character_id.as_bytes())
            .map_err(debug)?,
        source_game_session_id: f.game_session_id,
        source_connection_generation: f.connection_generation.get(),
        source_character_lease_generation: f.character_lease_generation,
        source_scope: f.runtime_scope,
        source_scope_ownership_generation: f.scope_ownership_generation.get(),
        house,
        house_scope_ownership_generation: 1,
        acl_revision: 1,
        guild_revisions: None,
        reserved_tile: vec![1],
        prepared_at: 1000,
    };
    assert!(matches!(
        h.root
            .prepare_house_entry(authority, &h.node, request)
            .await
            .map_err(debug)?,
        HousePrepareOutcome::Prepared(_)
    ));
    let destination = crate::foundation::GameSessionId::decode(&id(222)).map_err(debug)?;
    assert!(matches!(
        h.root
            .commit_house_entry(
                authority,
                &h.node,
                HouseEntryCommit {
                    handoff_id: id(221),
                    destination_game_session_id: destination,
                    committed_at: 1001
                }
            )
            .await
            .map_err(debug)?,
        HouseCommitOutcome::Committed(_)
    ));
    let row = sqlx::query("SELECT current_generation::text,character_lease_generation::text,scope_ownership_generation::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(destination.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    let current = crate::durability::item_transfer::CurrentCharacterItemFence {
        character_id: f.character_id,
        game_session_id: destination,
        connection_generation: ConnectionGeneration::new(
            row.try_get::<String, _>("current_generation")?.parse()?,
        )
        .map_err(debug)?,
        character_lease_generation: row
            .try_get::<String, _>("character_lease_generation")?
            .parse()?,
        runtime_scope: crate::durability::house_scope_handoff::HouseId::new(
            f.runtime_scope.world_id(),
            house_key,
        )
        .ok_or("current House")?
        .runtime_scope()?,
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(
            row.try_get::<String, _>("scope_ownership_generation")?
                .parse()?,
        )
        .map_err(debug)?,
    };
    // This generic durability fixture seeds admission-guard DATA directly, as
    // its initial Character fixture does. Advance that projection to the actual
    // committed native House session/lease; no guard/publication qualification
    // is claimed, and every production current-House predicate stays installed.
    sqlx::query("UPDATE game_durability_admission_character_guards SET lease_generation=$2::text::numeric,holder_game_session_id=encode($3,'hex')::uuid WHERE character_id=encode($1,'hex')::uuid")
        .bind(current.character_id.as_bytes().as_slice()).bind(current.character_lease_generation.to_string())
        .bind(current.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("UPDATE game_durability_admission_account_guards SET holder_game_session_id=encode($2,'hex')::uuid WHERE presence_character_id=encode($1,'hex')::uuid")
        .bind(current.character_id.as_bytes().as_slice()).bind(current.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
    Ok(current)
}

async fn carried_death_history(h: &Harness) -> TestResult<Vec<(String, String)>> {
    let rows = sqlx::query_as("SELECT 'death'::text,to_jsonb(r)::text FROM game_player_death_item_records r UNION ALL SELECT 'loop',to_jsonb(r)::text FROM game_item_loop_move_receipts r UNION ALL SELECT 'line',to_jsonb(r)::text FROM game_item_loop_move_lines r UNION ALL SELECT 'audit',to_jsonb(r)::text FROM game_item_audit_outbox r UNION ALL SELECT 'mint',to_jsonb(r)::text FROM game_item_mint_receipts r UNION ALL SELECT 'transfer',to_jsonb(r)::text FROM game_item_transfer_receipts r UNION ALL SELECT 'character_death',to_jsonb(r)::text FROM game_character_death_receipts r ORDER BY 1,2 LIMIT 100")
        .fetch_all(&h.pool).await?;
    assert!(
        rows.len() < 100,
        "the frozen-history snapshot must not truncate"
    );
    Ok(rows)
}

async fn run_historical_slot_zero_death(admin: String) -> TestResult {
    use crate::corpse_transfer_postgres_cases::{
        SECOND_CHARACTER, SECOND_SESSION, command_of, fence_of, seed_second_character,
    };
    use crate::durability::character_death::CharacterDeathOutcome;
    use crate::durability::item_loop_move::{LoopDestination, LoopMoveRequest};
    use crate::durability::item_transfer::ItemTransferOutcome;
    use crate::item_transfer_postgres_cases::uuid_text;

    let h = Harness::create(admin, "death_historical_slot_zero").await?;
    seed_second_character(&h.pool).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 2).await?;
    let selected = items[0];
    drop_unselected_death_root(&h, &authority, selected, true).await?;
    let f = fence_of(SECOND_CHARACTER, SECOND_SESSION)?;
    let destination = h.mint(&authority, BACKPACK, 1).await?;
    assert!(matches!(
        h.transfer(
            &authority,
            f,
            to_slot(
                command_of(SECOND_SESSION, 200)?,
                destination,
                backpack_facts()
            )
        )
        .await
        .map_err(debug)?,
        ItemTransferOutcome::Committed(_)
    ));
    initialize_for(&h, &authority, &f, command_of(SECOND_SESSION, 202)?).await?;
    // Preserve only the old writer's representation in this disposable DB.
    // The real historical pickup keeps all existing custody/fence guards;
    // its new normalization trigger is restored before the tested death.
    sqlx::query("ALTER TABLE game_item_loop_move_lines DISABLE TRIGGER game_player_death_container_normalize")
        .execute(&h.pool).await?;
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let picked = h
        .root
        .commit_item_loop_move(
            &permit,
            &authority,
            &h.node,
            &f,
            command_of(SECOND_SESSION, 210)?,
            &PickupContent,
            LoopMoveRequest {
                item: selected,
                count: None,
                pickup_cell: Some(nested_death_cell()),
                destination: LoopDestination::MainBackpack,
            },
        )
        .await;
    sqlx::query("ALTER TABLE game_item_loop_move_lines ENABLE TRIGGER game_player_death_container_normalize")
        .execute(&h.pool).await?;
    let picked = picked?.map_err(debug)?;
    assert_eq!(picked.operation, 5);
    assert!(!picked.replayed);
    drop(permit);
    assert_eq!(h.count("game_item_container_entries").await?, 2);
    assert_eq!(h.count("game_item_nested_entries").await?, 1);
    let source: (String, String) = sqlx::query_as("SELECT character_id::text,parent_item_instance_id::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        source,
        (uuid_text(id(SECOND_CHARACTER)), uuid_text(destination))
    );
    let before = nested_death_snapshot(&h, selected).await?;
    let mut intent = death()?;
    intent.occurrence = PlayerDeathOccurrence::from_bytes(id(171)).map_err(debug)?;
    let second_cell = vec![0, 0, 0, 14, 0, 0, 0, 15, 0, 7];
    intent.death_cell.spatial_position = second_cell.clone();
    let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(SECOND_CHARACTER).as_slice()).fetch_one(&h.pool).await?;
    let gameplay = CurrentCharacterGameplayFence {
        character_id: f.character_id,
        game_session_id: f.game_session_id,
        connection_generation: f.connection_generation,
        character_lease_generation: f.character_lease_generation,
        runtime_scope: f.runtime_scope,
        scope_ownership_generation: f.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(revision.parse()?).map_err(debug)?,
    };
    // Slot zero is an existing historical primitive; the current native
    // selector chooses equipment/main roots, not arbitrary direct entries.
    let committed = match h
        .root
        .commit_character_death(&authority, &h.node, gameplay, intent)
        .await
        .map_err(debug)?
    {
        CharacterDeathOutcome::Committed(value) => value,
        other => {
            return Err(format!("expected new historical primitive death, got {other:?}").into());
        }
    };
    assert!(committed.items.is_none());
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let cause = PlayerDeathDropCause {
        death_occurrence: id(171),
        item_instance: selected,
    };
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert_eq!(
        h.root
            .commit_player_death_drop(&permit, &authority, &h.node, f, cause, request(184))
            .await?,
        PlayerDeathItemOutcome::Written
    );
    assert_eq!(nested_death_snapshot(&h, selected).await?, before);
    let source_slot: i16 = sqlx::query_scalar("SELECT source_slot FROM game_player_death_item_records WHERE death_occurrence_id=encode($1,'hex')::uuid AND item_instance_id=encode($2,'hex')::uuid")
        .bind(id(171).as_slice()).bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(source_slot, 0);
    assert_eq!(h.count("game_player_death_item_records").await?, 2);
    assert_eq!(h.count("game_item_container_entries").await?, 0);
    assert_eq!(h.count("game_item_nested_entries").await?, 2);
    let position: Vec<u8> = sqlx::query_scalar("SELECT spatial_position FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(position, second_cell);
    for item in &items {
        let owner: Option<String> = sqlx::query_scalar(
            "SELECT owner_character::text FROM game_item_loop_owner(encode($1,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(owner, None);
    }
    let written = nested_death_snapshot(&h, [0; 16]).await?;
    assert_eq!(
        h.root
            .commit_player_death_drop(&permit, &authority, &h.node, f, cause, request(184))
            .await?,
        PlayerDeathItemOutcome::Replay
    );
    assert_eq!(nested_death_snapshot(&h, [0; 16]).await?, written);
    assert_eq!(h.count("game_player_death_item_records").await?, 2);
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before + 1);
    drop(permit);
    assert!(
        h.root
            .consume_pending_respawn(
                &authority,
                &h.node,
                CurrentCharacterGameplayFence {
                    expected_character_revision: committed.committed_character_revision,
                    ..gameplay
                },
                Some(committed.occurrence)
            )
            .await
            .map_err(debug)?
            .is_some()
    );
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_nested_historical_repickup_remains_a_legal_slot_zero_primitive() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_historical_slot_zero_death(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "historical slot-zero death thread panicked")?
        .map_err(Into::into)
}

async fn run_selected_quiver_death_reset(admin: String, slot: u8) -> TestResult {
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::durability::character_progression::CharacterProgressionError;
    use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
    use crate::durability::item_loop_move::{LoopDestination, LoopMoveRequest};
    use crate::durability::{DurabilityError, SqlxFailureClass};
    use oteryn_gameplay_spell::spell::mana_training::CompiledTrainingFormula;

    assert!(matches!(slot, 6 | 10));
    let h = Harness::create(
        admin,
        if slot == 6 {
            "death_selected_quiver_left"
        } else {
            "death_selected_quiver_ammo"
        },
    )
    .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let main = h.mint(&authority, BACKPACK, 1).await?;
    h.committed(&authority, to_slot(command(1)?, main, backpack_facts()))
        .await?;
    initialize(&h, &authority).await?;
    let quiver = pickup_quiver_fixture_item(&h, &authority, DEATH_QUIVER, 2).await?;
    let arrow = pickup_quiver_fixture_item(&h, &authority, DEATH_ARROW, 3).await?;
    let f = fence()?;
    let content = QuiverDeathContent;
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let moved = h
        .root
        .commit_item_loop_move(
            &permit,
            &authority,
            &h.node,
            &f,
            command(40)?,
            &content,
            LoopMoveRequest {
                item: arrow,
                count: None,
                pickup_cell: None,
                destination: LoopDestination::Container(quiver),
            },
        )
        .await?
        .map_err(debug)?;
    assert_eq!(moved.operation, 1);
    assert!(!moved.replayed);
    drop(permit);
    let equipped = h
        .root
        .commit_equipment_move(
            &authority,
            &h.node,
            &f,
            command(41)?,
            &content,
            EquipmentMove {
                item: quiver,
                from_slot: None,
                to_slot: Some(slot),
            },
        )
        .await?
        .map_err(debug)?;
    assert!(!equipped.replayed);
    let equipped_id: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND slot=$2")
        .bind(f.character_id.as_bytes().as_slice()).bind(i16::from(slot)).fetch_one(&h.pool).await?;
    assert_eq!(equipped_id, quiver);
    let opened = h
        .root
        .read_item_loop_container(&authority, f.character_id, quiver)
        .await?
        .ok_or("owned equipped quiver must open")?;
    assert_eq!(opened.container.item_instance_id, quiver);
    assert_eq!(opened.parent, None);
    assert_eq!(opened.entries.len(), 1);
    assert_eq!(opened.entries[0].item.item_instance_id, arrow);
    let arrow_before: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(arrow.as_slice()).fetch_one(&h.pool).await?;
    let edge_before: String = sqlx::query_scalar("SELECT to_jsonb(e)::text FROM game_item_nested_entries e WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid")
        .bind(arrow.as_slice()).bind(quiver.as_slice()).fetch_one(&h.pool).await?;
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!("../../../../../tools/content-schema/native-gameplay/build-training.json"),
        "content-1",
    )
    .map_err(debug)?;
    let mut gameplay = CurrentCharacterGameplayFence {
        character_id: f.character_id,
        game_session_id: f.game_session_id,
        connection_generation: f.connection_generation,
        character_lease_generation: f.character_lease_generation,
        runtime_scope: f.runtime_scope,
        scope_ownership_generation: f.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(h.character_revision().await?.parse()?)
            .map_err(debug)?,
    };
    let build = DurableBuildState::default();
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            gameplay,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(160)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                after: convert_vocation(&formula, &build, "druid").map_err(debug)?,
                before: build,
                pruned_stance: None,
            },
            &formula,
        )
        .await
        .map_err(debug)?;
    gameplay.expected_character_revision =
        CharacterRevision::new(h.character_revision().await?.parse()?).map_err(debug)?;
    let mut intent = death()?;
    intent.occurrence = quiver_loss_occurrence(main, quiver, slot)?;
    intent.death_cell.spatial_position = nested_death_cell();
    let committed = h
        .root
        .settle_runtime_player_death_with_items(
            &CharacterRevisionSequencer::new(),
            &authority,
            &h.node,
            gameplay,
            intent,
            Some(&formula),
            None,
            Some(DIGEST),
        )
        .await
        .map_err(debug)?;
    let selection = committed.items.as_ref().ok_or("selected quiver death")?;
    assert_eq!(selection.root, DIGEST);
    assert_eq!(selection.amulet, None);
    assert_eq!(selection.lost, vec![main, quiver]);
    let pending = CurrentCharacterGameplayFence {
        expected_character_revision: committed.committed_character_revision,
        ..gameplay
    };
    let quiver_cause = PlayerDeathDropCause {
        death_occurrence: *committed.occurrence.as_bytes(),
        item_instance: quiver,
    };
    let main_cause = PlayerDeathDropCause {
        item_instance: main,
        ..quiver_cause
    };
    let quiver_request = PlayerDeathItemRequest::selected(&committed, quiver, false)?;
    let main_request = PlayerDeathItemRequest::selected(&committed, main, false)?;
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let before_quiver_drop = nested_death_snapshot(&h, quiver).await?;
    let audits_before = h.count("game_item_audit_outbox").await?;
    assert_eq!(
        h.root
            .commit_player_death_drop(
                &permit,
                &authority,
                &h.node,
                f,
                quiver_cause,
                quiver_request.clone()
            )
            .await?,
        PlayerDeathItemOutcome::Written
    );
    assert_eq!(nested_death_snapshot(&h, quiver).await?, before_quiver_drop);
    let actual_slot: i16 = sqlx::query_scalar("SELECT source_slot FROM game_player_death_item_records WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(quiver.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(actual_slot, i16::from(slot));
    assert!(matches!(
        h.root
            .consume_pending_respawn(&authority, &h.node, pending, Some(committed.occurrence))
            .await,
        Err(CharacterProgressionError::Unavailable(
            DurabilityError::Database(SqlxFailureClass::Database(_))
        ))
    ));
    assert_eq!(h.count("game_character_pending_respawns").await?, 1);
    assert_eq!(
        h.root
            .commit_player_death_drop(
                &permit,
                &authority,
                &h.node,
                f,
                main_cause,
                main_request.clone()
            )
            .await?,
        PlayerDeathItemOutcome::Written
    );
    let arrow_after: String = sqlx::query_scalar("SELECT to_jsonb(i)::text FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(arrow.as_slice()).fetch_one(&h.pool).await?;
    let edge_after: String = sqlx::query_scalar("SELECT to_jsonb(e)::text FROM game_item_nested_entries e WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(arrow.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(arrow_after, arrow_before);
    assert_eq!(edge_after, edge_before);
    let owner: Option<String> = sqlx::query_scalar(
        "SELECT owner_character::text FROM game_item_loop_owner(encode($1,'hex')::uuid)",
    )
    .bind(arrow.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(owner, None);
    let written = nested_death_snapshot(&h, [0; 16]).await?;
    let grounds: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g ORDER BY item_instance_id LIMIT 3")
        .fetch_all(&h.pool).await?;
    assert_eq!(grounds.len(), 1);
    let corpse = player_corpse_of(&h, quiver).await?;
    assert_eq!(player_corpse_of(&h, main).await?, corpse);
    for (cause, request) in [(quiver_cause, quiver_request), (main_cause, main_request)] {
        assert_eq!(
            h.root
                .commit_player_death_drop(&permit, &authority, &h.node, f, cause, request)
                .await?,
            PlayerDeathItemOutcome::Replay
        );
    }
    assert_eq!(nested_death_snapshot(&h, [0; 16]).await?, written);
    let replay_grounds: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(g)::text FROM game_item_ground_locations g ORDER BY item_instance_id LIMIT 3")
        .fetch_all(&h.pool).await?;
    assert_eq!(replay_grounds, grounds);
    assert_eq!(h.count("game_item_audit_outbox").await?, audits_before + 3);
    drop(permit);
    assert!(
        h.root
            .consume_pending_respawn(&authority, &h.node, pending, Some(committed.occurrence))
            .await
            .map_err(debug)?
            .is_some()
    );
    retire_player_corpse_for_reset(&h, &h.root, &authority, &[arrow, quiver, main, corpse]).await?;
    drop(authority);
    drop(seal);
    h.cleanup().await
}

fn selected_quiver_death_case(slot: u8) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_selected_quiver_death_reset(admin, slot))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "selected quiver death/reset thread panicked")?
        .map_err(Into::into)
}

#[test]
fn player_death_nested_selected_left_quiver_retires_with_ammunition() -> TestResult {
    selected_quiver_death_case(6)
}

#[test]
fn player_death_nested_selected_extra_quiver_retires_with_ammunition() -> TestResult {
    selected_quiver_death_case(10)
}

async fn run_death_ground_regression(admin: String, reset: Option<super::gpo_9_confiscation::ItemCommitRole>) -> TestResult {
    use crate::durability::item_loop_move::{LoopDestination, LoopMoveRequest};
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    use crate::item_transfer_postgres_cases::scope;
    use oteryn_gameplay_durability::durability::world_reset::test_support as retiring_fixture;

    let h = Harness::create(admin, if reset.is_some() { "death_reset" } else { "death_pickup" }).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let a = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let backpack = h.mint(&a, BACKPACK, 1).await?;
    h.committed(&a, to_slot(command(1)?, backpack, backpack_facts()))
        .await?;
    let child = give(&h, &a, crate::item_transfer_postgres_cases::STONE, 2).await?;
    initialize(&h, &a).await?;
    let f = fence()?;
    let mut death = death()?;
    let cell = vec![0, 0, 0, 12, 0, 0, 0, 13, 0, 7];
    death.death_cell.spatial_position = cell.clone();
    h.root
        .commit_character_death(
            &a,
            &h.node,
            CurrentCharacterGameplayFence {
                character_id: f.character_id,
                game_session_id: f.game_session_id,
                connection_generation: f.connection_generation,
                character_lease_generation: f.character_lease_generation,
                runtime_scope: f.runtime_scope,
                scope_ownership_generation: f.scope_ownership_generation,
                expected_character_revision: CharacterRevision::new(1).map_err(debug)?,
            },
            death,
        )
        .await
        .map_err(debug)?;
    let permit = SpellLanePermit::of_fresh_scope(f.runtime_scope).await?;
    let dropped = if reset.is_some() { backpack } else { child };
    assert_eq!(
        h.root
            .commit_player_death_drop(
                &permit,
                &a,
                &h.node,
                f,
                PlayerDeathDropCause {
                    death_occurrence: id(170),
                    item_instance: dropped
                },
                request(180)
            )
            .await?,
        PlayerDeathItemOutcome::Written
    );
    assert_eq!(h.count("game_item_ground_locations").await?, 1);
    if let Some(role) = reset {
        let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
        retiring_fixture::seed_retiring(&h.pool, world).await?;
        let reset = h.root.retiring_world_reset(world).await?.ok_or("reset")?;
        sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3")
            .execute(&h.pool)
            .await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)")
            .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
        let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "item-transfer-writer")
            .await
            .map_err(debug)?;
        let predecessor = h
            .root
            .read_runtime_scope_predecessor(scope()?)
            .await
            .map_err(debug)?
            .ok_or("predecessor")?;
        let outcome = writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([9; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Replace {
                    scope: scope()?,
                    predecessor,
                    target: h.node.fact(),
                },
            })
            .await
            .map_err(debug)?;
        assert!(matches!(outcome, AssignmentOutcome::Committed(_)));
        assert!(
            h.root
                .retire_world_reset_ground(&a, &h.node, &reset)
                .await
                .map_err(debug)?
        );
        assert!(
            h.root
                .retire_world_reset_ground(&a, &h.node, &reset)
                .await
                .map_err(debug)?
        );
        assert_eq!(h.count("game_item_ground_locations").await?, 0);
        assert_eq!(h.count("game_item_container_entries").await?, 0);
        assert_eq!(h.count("game_item_decay_retire_receipts").await?, 2);
        let (transactions, audited): (i64, i64) = sqlx::query_as("SELECT count(DISTINCT r.created_xact_id),count(a.event_id) FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id WHERE r.cause_kind='WORLD_RESET' AND r.ground_root_item_instance_id=encode($1,'hex')::uuid")
            .bind(backpack.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!((transactions, audited), (1, 2));
        for item in [backpack, child] {
            assert_eq!(h.item_state(item).await?, (0, 2));
        }
        super::gpo_9_compensation::compensation_debits_one_native_loss_across_cases(&h.pool, child, role)
            .await?;
    } else {
        let receipt = h
            .root
            .commit_item_loop_move(
                &permit,
                &a,
                &h.node,
                &f,
                command(200)?,
                &PickupContent,
                LoopMoveRequest {
                    item: child,
                    count: None,
                    pickup_cell: Some(cell),
                    destination: LoopDestination::Container(backpack),
                },
            )
            .await?
            .map_err(debug)?;
        assert!(!receipt.replayed);
        assert_eq!(receipt.operation, 5);
        assert_eq!(h.count("game_item_ground_locations").await?, 0);
        let placed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid)")
            .bind(child.as_slice()).bind(backpack.as_slice()).fetch_one(&h.pool).await?;
        assert!(placed);
        assert_eq!(h.item_state(child).await?, (1, 1));
        assert_eq!(h.count("game_player_death_item_records").await?, 1);
    }
    drop(permit);
    drop(a);
    drop(seal);
    h.cleanup().await
}

fn death_ground_case(reset: Option<super::gpo_9_confiscation::ItemCommitRole>) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_death_ground_regression(admin, reset))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "death ground test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn player_death_ground_drop_can_be_picked_up_by_item_loop() -> TestResult {
    death_ground_case(None)
}

#[test]
fn player_death_ground_backpack_and_contents_retire_on_world_reset() -> TestResult {
    death_ground_case(Some(super::gpo_9_confiscation::ItemCommitRole::Control))
}

#[test]
fn player_death_ground_compensation_previews_and_commits_as_runtime() -> TestResult {
    death_ground_case(Some(super::gpo_9_confiscation::ItemCommitRole::Runtime))
}

struct MissingDeepSlotWeight;
impl crate::durability::item_transfer::ItemWeightLookup for MissingDeepSlotWeight {
    fn generation_digest(&self) -> [u8; 32] {
        [0xd1; 32]
    }
    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        use crate::durability::item_transfer::{ItemWeightLookup, ItemWeightRefused};
        if definition.production_key == crate::item_transfer_postgres_cases::STONE {
            Err(ItemWeightRefused::Unknown)
        } else {
            ItemWeightLookup::weight_of(&PickupContent, definition)
        }
    }
}

// ContainerSlot reentry is the native TRANSFER path, independently of the
// Ground-to-entry loop pickup cases above. No production wire caller is assumed.
async fn run_canonical_container_slot_reentry(admin: String, historical: bool) -> TestResult {
    use crate::durability::item_transfer::{
        ItemTransferError, ItemTransferOutcome, ItemTransferRefusal, ItemWeightLookup,
    };
    let h = Harness::create(
        admin,
        if historical {
            "slot_tree_legacy_refusal"
        } else {
            "slot_tree_reentry"
        },
    )
    .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let items = carried_chain(&h, &authority, 2).await?;
    drop_unselected_death_root(&h, &authority, items[0], historical).await?;
    let before = nested_death_snapshot(&h, items[0]).await?;
    let revision = h.character_revision().await?;
    let root_revision: String = sqlx::query_scalar("SELECT state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(items[0].as_slice()).fetch_one(&h.pool).await?;
    let intent = to_slot(command(230)?, items[0], backpack_facts());
    if historical {
        assert!(matches!(
            h.transfer(&authority, fence()?, intent).await,
            Err(ItemTransferError::Refused(
                ItemTransferRefusal::ContainerNotEmpty
            ))
        ));
        assert_eq!(nested_death_snapshot(&h, items[0]).await?, before);
    } else {
        let (level, vocation): (i64, Option<String>) = sqlx::query_as("SELECT p.level,b.vocation FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id) WHERE p.character_id=encode($1,'hex')::uuid")
            .bind(fence()?.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        let capacity = oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(
            u32::try_from(level)?,
            vocation.as_deref().unwrap_or("none"),
        )
        .map_err(debug)?;
        // Root alone fits; the complete three-node tree exceeds capacity by one.
        let overweight = WeightedDeathPickup {
            stone_weight: u32::try_from(capacity - 1)?,
        };
        assert!(matches!(
            h.root
                .freeze_item_transfer(&authority, &h.node, fence()?, intent.clone(), &overweight)
                .await,
            Err(ItemTransferError::Refused(ItemTransferRefusal::Overweight))
        ));
        assert_eq!(nested_death_snapshot(&h, items[0]).await?, before);
        assert_eq!(
            h.count("game_item_transfer_container_promotion_receipts")
                .await?,
            0
        );
        assert!(matches!(
            h.root
                .freeze_item_transfer(
                    &authority,
                    &h.node,
                    fence()?,
                    intent.clone(),
                    &MissingDeepSlotWeight
                )
                .await,
            Err(ItemTransferError::Refused(
                ItemTransferRefusal::WeightUnknown
            ))
        ));
        assert_eq!(nested_death_snapshot(&h, items[0]).await?, before);
        // Exact total: root and inner bag each weigh one, stone fills the rest.
        let exact = WeightedDeathPickup {
            stone_weight: u32::try_from(capacity - 2)?,
        };
        assert_eq!(exact.generation_digest(), intent.weight_generation_digest);
        // Real current-receipt proof is present for each attack. The injected
        // trigger runs after promotion; no copied guard algorithm is involved.
        let attacks = [
            "NEW.placement_ordinal:=NEW.placement_ordinal+1",
            "NEW.placed_transaction_id:='fa020304-0506-7008-800a-0b0c0d0e0ffa'::uuid",
            "UPDATE game_item_container_entries SET placement_ordinal=placement_ordinal+1 WHERE parent_item_instance_id=NEW.source_item_instance_id",
            "UPDATE game_item_nested_entries SET parent_item_instance_id=NEW.source_item_instance_id WHERE item_instance_id=(SELECT item_instance_id FROM game_item_transfer_container_promotion_edge_receipts WHERE transaction_id=NEW.transaction_id AND depth=2)",
            "DELETE FROM game_item_container_entries WHERE parent_item_instance_id=NEW.source_item_instance_id",
            "DELETE FROM game_item_nested_entries WHERE item_instance_id=(SELECT item_instance_id FROM game_item_transfer_container_promotion_edge_receipts WHERE transaction_id=NEW.transaction_id AND depth=2)",
            "UPDATE game_item_instances SET quantity=quantity+1 WHERE item_instance_id=(SELECT item_instance_id FROM game_item_transfer_container_promotion_edge_receipts WHERE transaction_id=NEW.transaction_id AND depth=2)",
            "INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id FROM game_item_transfer_container_promotion_edge_receipts WHERE transaction_id=NEW.transaction_id AND depth=1",
        ];
        for (index, attack) in attacks.iter().enumerate() {
            let before_insert = attack.starts_with("NEW.");
            let returned = if before_insert { "NEW" } else { "NULL" };
            let ddl = format!(
                "CREATE OR REPLACE FUNCTION slot_tree_test_tamper() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $test$ BEGIN {attack}; RETURN {returned}; END $test$"
            );
            sqlx::query(sqlx::AssertSqlSafe(ddl.as_str()))
                .execute(&h.pool)
                .await?;
            let create = if before_insert {
                "CREATE TRIGGER zz_slot_tree_test_tamper BEFORE INSERT ON game_item_container_entries FOR EACH ROW EXECUTE FUNCTION slot_tree_test_tamper()"
            } else {
                "CREATE TRIGGER zz_slot_tree_test_tamper AFTER INSERT ON game_item_transfer_receipts FOR EACH ROW WHEN (NEW.shape=1) EXECUTE FUNCTION slot_tree_test_tamper()"
            };
            sqlx::query(sqlx::AssertSqlSafe(create))
                .execute(&h.pool)
                .await?;
            let attack_intent = to_slot(
                command(240 + u64::try_from(index)?)?,
                items[0],
                backpack_facts(),
            );
            let mut attack_candidate = h
                .root
                .freeze_item_transfer(&authority, &h.node, fence()?, attack_intent, &exact)
                .await
                .map_err(debug)?;
            let attack_permit = SpellLanePermit::of_fresh_scope(fence()?.runtime_scope).await?;
            assert!(
                h.root
                    .commit_item_transfer(
                        &attack_permit,
                        &authority,
                        &h.node,
                        fence()?,
                        &mut attack_candidate,
                        &exact
                    )
                    .await
                    .is_err(),
                "same-xact tamper: {attack}"
            );
            let drop_trigger = if before_insert {
                "DROP TRIGGER zz_slot_tree_test_tamper ON game_item_container_entries"
            } else {
                "DROP TRIGGER zz_slot_tree_test_tamper ON game_item_transfer_receipts"
            };
            sqlx::query(sqlx::AssertSqlSafe(drop_trigger))
                .execute(&h.pool)
                .await?;
            assert_eq!(nested_death_snapshot(&h, items[0]).await?, before);
            assert!(h.on_ground(items[0]).await?);
            assert_eq!(
                h.count("game_item_transfer_container_promotion_receipts")
                    .await?,
                0
            );
            assert_eq!(
                h.count("game_item_transfer_container_promotion_edge_receipts")
                    .await?,
                0
            );
        }
        let mut candidate = h
            .root
            .freeze_item_transfer(&authority, &h.node, fence()?, intent.clone(), &exact)
            .await
            .map_err(debug)?;
        let permit = SpellLanePermit::of_fresh_scope(fence()?.runtime_scope).await?;
        // Force a failure after the real bridge, at deferred completion. The
        // reservation/retry budget is deliberately not part of the footprint.
        sqlx::query("CREATE FUNCTION slot_tree_test_abort() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected post-bridge failure' USING ERRCODE='23514'; END $$").execute(&h.pool).await?;
        sqlx::query("CREATE CONSTRAINT TRIGGER slot_tree_test_abort AFTER INSERT ON game_item_transfer_container_promotion_receipts DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION slot_tree_test_abort()").execute(&h.pool).await?;
        let audits = h.count("game_item_audit_outbox").await?;
        let receipts = h.count("game_item_transfer_receipts").await?;
        assert!(
            h.root
                .commit_item_transfer(
                    &permit,
                    &authority,
                    &h.node,
                    fence()?,
                    &mut candidate,
                    &exact
                )
                .await
                .is_err()
        );
        assert_eq!(nested_death_snapshot(&h, items[0]).await?, before);
        assert!(h.on_ground(items[0]).await?);
        assert_eq!(h.count("game_item_audit_outbox").await?, audits);
        assert_eq!(h.count("game_item_transfer_receipts").await?, receipts);
        assert_eq!(
            h.count("game_item_transfer_container_promotion_receipts")
                .await?,
            0
        );
        assert_eq!(
            h.count("game_item_transfer_container_promotion_edge_receipts")
                .await?,
            0
        );
        sqlx::query(
            "DROP TRIGGER slot_tree_test_abort ON game_item_transfer_container_promotion_receipts",
        )
        .execute(&h.pool)
        .await?;
        let result = h
            .root
            .commit_item_transfer(
                &permit,
                &authority,
                &h.node,
                fence()?,
                &mut candidate,
                &exact,
            )
            .await
            .map_err(debug)?;
        let ItemTransferOutcome::Committed(committed) = result else {
            return Err("expected fresh slot reentry".into());
        };
        assert_eq!(nested_death_snapshot(&h, items[0]).await?, before);
        assert_eq!(h.character_revision().await?, revision);
        let after_revision: String = sqlx::query_scalar("SELECT state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(items[0].as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(
            after_revision.parse::<u64>()?,
            root_revision.parse::<u64>()? + 1
        );
        assert_eq!(h.count("game_item_container_entries").await?, 1);
        assert_eq!(h.count("game_item_nested_entries").await?, 1);
        let main = h
            .root
            .read_character_backpack(&authority, fence()?.character_id)
            .await
            .map_err(debug)?
            .ok_or("MAIN")?;
        assert_eq!(main.backpack.item_instance_id, items[0]);
        assert_eq!(main.entries.len(), 1);
        assert_eq!(main.entries[0].item.item_instance_id, items[1]);
        let inner = h
            .root
            .read_item_loop_container(&authority, fence()?.character_id, items[1])
            .await?
            .ok_or("inner bag")?;
        assert_eq!(inner.entries.len(), 1);
        assert_eq!(inner.entries[0].item.item_instance_id, items[2]);
        let binding: (i16, Vec<u8>) = sqlx::query_as("SELECT tree_size,tree_sha256 FROM game_item_transfer_container_promotion_receipts WHERE transaction_id=encode($1,'hex')::uuid")
            .bind(committed.transaction_id.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(binding.0, 3);
        assert_eq!(binding.1.len(), 32);
        // The old proof cannot authorize an unreceipted write in a later xact.
        reject_unproven_custody_change(&h, items[2], false).await?;
        for statement in [
            "DELETE FROM game_item_transfer_container_promotion_receipts",
            "TRUNCATE game_item_transfer_container_promotion_edge_receipts",
            "SELECT game_item_transfer_container_promote()",
            "INSERT INTO game_item_container_entries SELECT item_instance_id,world_id,encode($1,'hex')::uuid,parent_item_instance_id,placement_ordinal,placed_transaction_id FROM game_item_nested_entries LIMIT 1",
        ] {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *tx)
                .await?;
            // Bind only the one statement with a parameter.
            let attempted = if statement.contains("$1") {
                sqlx::query(sqlx::AssertSqlSafe(statement))
                    .bind(fence()?.character_id.as_bytes().as_slice())
                    .execute(&mut *tx)
                    .await
            } else {
                sqlx::query(sqlx::AssertSqlSafe(statement))
                    .execute(&mut *tx)
                    .await
            };
            let refused = match attempted {
                Ok(_) => tx.commit().await,
                Err(error) => {
                    tx.rollback().await?;
                    Err(error)
                }
            };
            assert!(refused.is_err(), "private receipt/guard ACL: {statement}");
        }
        // A legitimate later child move changes the current tree. Replay must
        // validate only immutable captured membership, and never promote again.
        use crate::durability::item_loop_move::{LoopDestination, LoopMoveRequest};
        h.root
            .commit_item_loop_move(
                &permit,
                &authority,
                &h.node,
                &fence()?,
                command(231)?,
                &exact,
                LoopMoveRequest {
                    item: items[2],
                    count: None,
                    pickup_cell: None,
                    destination: LoopDestination::MainBackpack,
                },
            )
            .await?
            .map_err(debug)?;
        let later = nested_death_snapshot(&h, items[0]).await?;
        let mut replay = h
            .root
            .freeze_item_transfer(&authority, &h.node, fence()?, intent, &exact)
            .await
            .map_err(debug)?;
        assert_eq!(
            h.root
                .commit_item_transfer(&permit, &authority, &h.node, fence()?, &mut replay, &exact)
                .await
                .map_err(debug)?,
            ItemTransferOutcome::AlreadyCommitted(committed.clone())
        );
        // Failure + retry + replay already consume all three RL08 units.
        // The read-only receipt API reconciles without asking for a fourth.
        assert_eq!(
            h.root
                .read_item_transfer_receipt(&authority, fence()?.character_id, command(230)?)
                .await
                .map_err(debug)?,
            Some(committed)
        );
        assert_eq!(nested_death_snapshot(&h, items[0]).await?, later);
        assert_eq!(
            h.count("game_item_transfer_container_promotion_receipts")
                .await?,
            1
        );
        assert_eq!(
            h.count("game_item_transfer_container_promotion_edge_receipts")
                .await?,
            2
        );
        assert_eq!(h.count("game_item_transfer_receipts").await?, receipts + 1);
        assert_eq!(h.count("game_item_audit_outbox").await?, audits + 1);
    }
    drop(authority);
    drop(seal);
    h.cleanup().await
}

fn canonical_container_slot_case(historical: bool) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_canonical_container_slot_reentry(admin, historical))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "slot reentry thread panicked")?
        .map_err(Into::into)
}

#[test]
fn player_death_canonical_container_slot_reentry_preserves_tree_weight_and_replay() -> TestResult {
    canonical_container_slot_case(false)
}

#[test]
fn player_death_container_slot_legacy_direct_edges_still_refuse() -> TestResult {
    canonical_container_slot_case(true)
}

async fn run_canonical_container_slot_maximum(admin: String) -> TestResult {
    use crate::durability::item_transfer::ItemTransferOutcome;

    let h = Harness::create(admin, "slot_tree_maximum").await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let tree = carried_death_tree_at_item_count(&h, &authority, 500).await?;
    let selected = tree.items[0];
    drop_unselected_death_root(&h, &authority, selected, false).await?;
    let before = nested_death_snapshot(&h, selected).await?;
    assert_eq!((before.items.len(), before.placements.len()), (499, 499));
    let character_revision = h.character_revision().await?;
    let item_revision: String = sqlx::query_scalar(
        "SELECT state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(selected.as_slice()).fetch_one(&h.pool).await?;
    let audits = h.count("game_item_audit_outbox").await?;
    let receipts = h.count("game_item_transfer_receipts").await?;
    let intent = to_slot(command(230)?, selected, backpack_facts());
    let mut candidate = h
        .root
        .freeze_item_transfer(
            &authority,
            &h.node,
            fence()?,
            intent.clone(),
            &PickupContent,
        )
        .await
        .map_err(debug)?;
    let permit = SpellLanePermit::of_fresh_scope(fence()?.runtime_scope).await?;
    // The real owner enforces its unchanged deadline and work budgets.
    let outcome = h
        .root
        .commit_item_transfer(
            &permit,
            &authority,
            &h.node,
            fence()?,
            &mut candidate,
            &PickupContent,
        )
        .await
        .map_err(debug)?;
    let ItemTransferOutcome::Committed(committed) = outcome else {
        return Err("expected fresh maximum slot promotion".into());
    };
    assert_eq!(nested_death_snapshot(&h, selected).await?, before);
    assert_eq!(h.character_revision().await?, character_revision);
    let after_revision: String = sqlx::query_scalar(
        "SELECT state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(selected.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        after_revision.parse::<u64>()?,
        item_revision.parse::<u64>()? + 1
    );
    assert!(!h.on_ground(selected).await?);
    assert_eq!(h.item_state(selected).await?, (1, 1));
    let binding: (i16, i16, i16) = sqlx::query_as(
        "SELECT tree_size,height,immediate_count FROM game_item_transfer_container_promotion_receipts WHERE transaction_id=encode($1,'hex')::uuid",
    ).bind(committed.transaction_id.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(binding, (500, 3, 2));
    let captured: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_transfer_container_promotion_edge_receipts WHERE transaction_id=encode($1,'hex')::uuid",
    ).bind(committed.transaction_id.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(captured, 499);
    assert_eq!(h.count("game_item_container_entries").await?, 2);
    assert_eq!(h.count("game_item_nested_entries").await?, 497);
    let main = h
        .root
        .read_character_backpack(&authority, fence()?.character_id)
        .await
        .map_err(debug)?
        .ok_or("maximum MAIN")?;
    assert_eq!(main.backpack.item_instance_id, selected);
    assert_eq!(main.entries.len(), 2);
    let mut replay = h
        .root
        .freeze_item_transfer(&authority, &h.node, fence()?, intent, &PickupContent)
        .await
        .map_err(debug)?;
    assert_eq!(
        h.root
            .commit_item_transfer(
                &permit,
                &authority,
                &h.node,
                fence()?,
                &mut replay,
                &PickupContent,
            )
            .await
            .map_err(debug)?,
        ItemTransferOutcome::AlreadyCommitted(committed),
    );
    assert_eq!(nested_death_snapshot(&h, selected).await?, before);
    assert_eq!(h.count("game_item_audit_outbox").await?, audits + 1);
    assert_eq!(h.count("game_item_transfer_receipts").await?, receipts + 1);
    assert_eq!(
        h.count("game_item_transfer_container_promotion_receipts")
            .await?,
        1
    );
    assert_eq!(
        h.count("game_item_transfer_container_promotion_edge_receipts")
            .await?,
        499
    );
    drop(authority);
    drop(seal);
    h.cleanup().await
}

#[test]
fn player_death_canonical_container_slot_500_item_boundary_preserves_every_child() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_canonical_container_slot_maximum(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "maximum slot promotion thread panicked")?
        .map_err(Into::into)
}

async fn run_world_reset_proof_cache_qualification(admin: String, case: u8) -> TestResult {
    // libtest runs these scenarios in one PID. fence_parent removes its tag's
    // old directory, so sharing a tag would erase another scenario's fence.
    let tag = match case {
        0 => "world_reset_cache_writes",
        1 => "world_reset_cache_forgery",
        2 => "world_reset_cache_deps",
        _ => return Err("unknown cache qualification case".into()),
    };
    let h = Harness::create(admin, tag).await?;
    let result: TestResult = async {
        match case {
            0 => {
                prepare_nested_reset(&h, &h.root).await?;
                let mut tx = h.pool.begin().await?;
                let proof = "SELECT game_world_reset_drained(encode($1,'hex')::uuid,0)";
                assert!(sqlx::query_scalar::<_, bool>(proof).bind(id(WORLD).as_slice()).fetch_one(&mut *tx).await?);
                assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_temp.game_world_reset_proof_cache_state_v1 WHERE kind=1 AND xact_id=pg_current_xact_id()").fetch_one(&mut *tx).await?,1);
                sqlx::query("SAVEPOINT before_drain_change").execute(&mut *tx).await?;
                let changed=sqlx::query("DELETE FROM game_durability_admission_runtime_guards g USING game_runtime_scope_assignments a WHERE g.scope_key=a.scope_key AND a.world_id=encode($1,'hex')::uuid AND a.scope_kind=1").bind(id(WORLD).as_slice()).execute(&mut *tx).await?;
                assert_eq!(changed.rows_affected(),1);
                assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pg_temp.game_world_reset_proof_cache_state_v1").fetch_one(&mut *tx).await?,0);
                assert!(!sqlx::query_scalar::<_, bool>(proof).bind(id(WORLD).as_slice()).fetch_one(&mut *tx).await?);
                sqlx::query("ROLLBACK TO SAVEPOINT before_drain_change").execute(&mut *tx).await?;
                assert!(sqlx::query_scalar::<_, bool>(proof).bind(id(WORLD).as_slice()).fetch_one(&mut *tx).await?);
                // This second connection cannot invalidate the first connection's TEMP
                // rows. Visibility fencing must still reject its newly committed change.
                let removed=sqlx::query("DELETE FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid").bind(id(WORLD).as_slice()).execute(&h.pool).await?;
                assert_eq!(removed.rows_affected(),1);
                assert!(!sqlx::query_scalar::<_, bool>(proof).bind(id(WORLD).as_slice()).fetch_one(&mut *tx).await?);
                tx.rollback().await?;
            }
            1 => {
                // A fresh backend has no trusted TEMP tables from harness seeding.
                let mut connection = <sqlx::PgConnection as sqlx::Connection>::connect(&h.database.url).await?;
                let mut tx = sqlx::Connection::begin(&mut connection).await?;
                sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ").execute(&mut *tx).await?;
                sqlx::query("SELECT pg_current_xact_id()").execute(&mut *tx).await?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
                sqlx::raw_sql("CREATE TEMP TABLE game_world_reset_proof_cache_state_v1(kind smallint,xact_id xid8,visibility_snapshot text,item_id uuid,world_id uuid,reset_epoch numeric,proven_items uuid[],batch_allowed boolean);").execute(&mut *tx).await?;
                sqlx::query("INSERT INTO pg_temp.game_world_reset_proof_cache_state_v1 VALUES(1,pg_current_xact_id(),pg_current_snapshot()::text,NULL,encode($1,'hex')::uuid,0,NULL,true),(2,pg_current_xact_id(),pg_current_snapshot()::text,encode($2,'hex')::uuid,NULL,NULL,ARRAY[encode($2,'hex')::uuid],true)").bind(id(WORLD).as_slice()).bind(id(99).as_slice()).execute(&mut *tx).await?;
                sqlx::query("RESET ROLE").execute(&mut *tx).await?;
                assert!(!sqlx::query_scalar::<_,bool>("SELECT game_world_reset_drained(encode($1,'hex')::uuid,0)").bind(id(WORLD).as_slice()).fetch_one(&mut *tx).await?);
                assert!(!sqlx::query_scalar::<_,bool>("SELECT game_world_reset_item_proven(encode($1,'hex')::uuid)").bind(id(99).as_slice()).fetch_one(&mut *tx).await?);
                tx.rollback().await?;
                for function in ["game_world_reset_proof_cache_init()","game_world_reset_proof_cache_invalidate()","game_world_reset_items_proven_set(uuid)","game_world_reset_item_proven_uncached(uuid)","game_world_reset_drained_uncached(uuid,numeric)","game_world_reset_proof_visibility(uuid)","game_world_reset_proof_touch_world(uuid)","game_world_reset_proof_world_change()"] {
                    assert!(!sqlx::query_scalar::<_,bool>("SELECT has_function_privilege('oteryn_game_runtime',$1,'EXECUTE') OR has_function_privilege('oteryn_game_control',$1,'EXECUTE')").bind(function).fetch_one(&h.pool).await?,"private helper: {function}");
                }
                for role in ["oteryn_game_runtime", "oteryn_game_control"] {
                    assert!(!sqlx::query_scalar::<_, bool>("SELECT has_table_privilege($1,'game_world_reset_proof_writers','INSERT,UPDATE,DELETE,TRUNCATE')").bind(role).fetch_one(&h.pool).await?, "writer heads are private: {role}");
                }
            }
            2 => {
                let relations:Vec<String>=sqlx::query_scalar(r"SELECT DISTINCT found[1] FROM pg_proc p CROSS JOIN LATERAL regexp_matches(p.prosrc,'\m(?:FROM|JOIN)\s+(?:public\.)?(game_[a-z0-9_]+)\M','gi') found WHERE p.oid IN('game_world_reset_item_proven_uncached(uuid)'::regprocedure,'game_world_reset_drained_uncached(uuid,numeric)'::regprocedure,'game_world_reset_items_proven_set(uuid)'::regprocedure,'game_player_death_retirement_entry_proven(uuid)'::regprocedure,'game_player_death_retirement_root_bounds_proven(uuid)'::regprocedure,'game_node_lock_current_registration(uuid,numeric)'::regprocedure,'game_node_registration_history_valid()'::regprocedure) ORDER BY 1").fetch_all(&h.pool).await?;
                assert!(relations.len()>=24,"complete full-proof dependency closure: {relations:?}");
                for relation in relations {
                    let triggers:Vec<i16>=sqlx::query_scalar("SELECT tgtype FROM pg_trigger WHERE tgrelid=to_regclass($1) AND tgfoid='game_world_reset_proof_cache_invalidate()'::regprocedure AND tgenabled='O' ORDER BY tgtype").bind(&relation).fetch_all(&h.pool).await?;
                    // INSERT | DELETE | UPDATE | TRUNCATE, statement-level, BEFORE and AFTER.
                    assert_eq!(triggers,vec![60,62],"every write invalidates {relation}");
                }
            }
            _ => return Err("unknown cache qualification case".into()),
        }
        Ok(())
    }.await;
    h.cleanup().await?;
    result
}
fn world_reset_proof_cache_qualification(case: u8) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_world_reset_proof_cache_qualification(admin, case))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "World reset proof cache test thread panicked")?
        .map_err(Into::into)
}
#[test]
fn player_death_world_reset_cache_invalidates_own_and_concurrent_changes() -> TestResult {
    world_reset_proof_cache_qualification(0)
}
#[test]
fn player_death_world_reset_cache_cannot_be_forged() -> TestResult {
    world_reset_proof_cache_qualification(1)
}
#[test]
fn player_death_world_reset_cache_tracks_full_proof_dependencies() -> TestResult {
    world_reset_proof_cache_qualification(2)
}

async fn run_world_reset_cohort_index_plan(admin: String) -> TestResult {
    let h = Harness::create(admin, "world_reset_cohort_index").await?;
    let result: TestResult = async {
        let mut tx = h.pool.begin().await?;
        // The fixture has no retirement history. Test index eligibility/range
        // conditions rather than the empty-table sequential-scan cost choice.
        sqlx::query("SET LOCAL enable_seqscan=off").execute(&mut *tx).await?;
        let plan = sqlx::query_scalar::<_, String>(
            "EXPLAIN (COSTS OFF) SELECT ARRAY(SELECT item_instance_id FROM game_item_decay_retire_receipts WHERE cause_kind='WORLD_RESET' AND created_xact_id=pg_current_xact_id() AND world_id=encode($1,'hex')::uuid AND reset_epoch=0::numeric AND ground_root_item_instance_id=encode($2,'hex')::uuid ORDER BY item_instance_id LIMIT 502)",
        ).bind(id(WORLD).as_slice()).bind(id(99).as_slice()).fetch_all(&mut *tx).await?.join("\n");
        assert!(plan.contains("game_world_reset_retire_receipts_cohort"), "{plan}");
        let condition = plan.lines().find(|line| line.contains("Index Cond:")).ok_or("cohort discovery needs an index condition")?;
        for column in ["created_xact_id", "world_id", "reset_epoch", "ground_root_item_instance_id"] {
            assert!(condition.contains(column), "cohort bound {column}: {plan}");
        }
        let plan = sqlx::query_scalar::<_, String>(
            "EXPLAIN (COSTS OFF) SELECT item_instance_id FROM game_item_decay_retire_receipts WHERE cause_kind='WORLD_RESET' AND created_xact_id=pg_current_xact_id()",
        ).fetch_all(&mut *tx).await?.join("\n");
        assert!(plan.contains("game_world_reset_retire_receipts_cohort"), "{plan}");
        assert!(plan.lines().any(|line| line.contains("Index Cond:") && line.contains("created_xact_id")), "transaction receipt reads must not scan history: {plan}");
        tx.rollback().await?;
        Ok(())
    }.await;
    h.cleanup().await?;
    result
}

#[test]
fn player_death_world_reset_cohort_discovery_uses_transaction_index() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_world_reset_cohort_index_plan(admin))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "World reset cohort index test thread panicked")?
        .map_err(Into::into)
}

async fn run_world_reset_cohort_cache_qualification(admin: String, mode: i16) -> TestResult {
    let tag = match mode {
        0 => "world_reset_cohort_writes",
        1 => "world_reset_cohort_concurrent",
        2 => "world_reset_cohort_cursor",
        3 => "world_reset_cohort_other_world",
        _ => return Err("unknown cohort qualification mode".into()),
    };
    let h = Harness::create(admin, tag).await?;
    let result: TestResult = async {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let items = carried_chain(&h, &authority, 3).await?;
        drop_unselected_death_root(&h, &authority, items[0], false).await?;
        let reset = prepare_nested_reset(&h, &h.root).await?;
        let foreign_xid: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text").fetch_one(&h.pool).await?;
        sqlx::raw_sql(r"
CREATE TABLE max501_cohort_probe_config(mode SMALLINT, expected_items INTEGER, foreign_xid XID8, advisory_key BIGINT);
CREATE SEQUENCE max501_cohort_probe_ready;
CREATE SEQUENCE max501_cohort_probe_passed;
CREATE SEQUENCE max501_cohort_producer_called;
CREATE FUNCTION max501_cohort_proof_or_false(item UUID) RETURNS BOOLEAN
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
 RETURN game_world_reset_item_proven(item);
EXCEPTION WHEN check_violation THEN RETURN false;
END $$;
REVOKE ALL ON FUNCTION max501_cohort_proof_or_false(UUID) FROM PUBLIC;
CREATE FUNCTION max501_cohort_probe() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
DECLARE cfg max501_cohort_probe_config%ROWTYPE; active_row game_world_reset_active%ROWTYPE;
 cached RECORD; proven UUID[]; producer_before BIGINT; inner_rolled_back BOOLEAN:=false; outer_rolled_back BOOLEAN:=false;
BEGIN
 IF (SELECT is_called FROM max501_cohort_probe_passed) THEN RETURN NEW; END IF;
 SELECT * INTO STRICT cfg FROM max501_cohort_probe_config;
 IF cfg.mode=2 THEN
  IF (SELECT is_called FROM max501_cohort_producer_called) THEN RAISE EXCEPTION 'hold cursor invoked cohort producer'; END IF;
  IF NOT max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'valid uncached proof missing'; END IF;
  IF NOT EXISTS(SELECT 1 FROM pg_cursors WHERE is_holdable) THEN RAISE EXCEPTION 'hold cursor fixture missing'; END IF;
  IF to_regclass('pg_temp.game_world_reset_proof_cache_state_v1') IS NOT NULL THEN
   IF EXISTS(SELECT 1 FROM pg_temp.game_world_reset_proof_cache_state_v1 WHERE kind=2) THEN
    RAISE EXCEPTION 'hold cursor must bypass cohort reuse';
   END IF;
  END IF;
  PERFORM nextval('max501_cohort_probe_passed'); RETURN NEW;
 END IF;
 IF NOT (SELECT is_called FROM max501_cohort_producer_called) THEN RAISE EXCEPTION 'production skipped cohort producer'; END IF;
 SELECT * INTO STRICT cached FROM pg_temp.game_world_reset_proof_cache_state_v1
  WHERE kind=2 AND xact_id=pg_current_xact_id();
 -- Other databases can change the global visibility snapshot between callbacks,
 -- legitimately replacing the batch with a single-Item fallback. First require
 -- actual production cohort execution and its kind=2 row, then prime the probe
 -- from a fresh FULL proof; this fixture's second writer is still blocked.
 proven:=game_world_reset_items_proven_set(NEW.item_instance_id);
 IF cardinality(proven) IS DISTINCT FROM cfg.expected_items OR NOT (NEW.item_instance_id=ANY(proven)) THEN
  RAISE EXCEPTION 'full kind=2 cohort was not proven';
 END IF;
 UPDATE pg_temp.game_world_reset_proof_cache_state_v1
  SET proven_items=proven,visibility_snapshot=pg_current_snapshot()::text,batch_allowed=true
  WHERE kind=2 AND xact_id=pg_current_xact_id();
 SELECT * INTO STRICT cached FROM pg_temp.game_world_reset_proof_cache_state_v1
  WHERE kind=2 AND xact_id=pg_current_xact_id();
 SELECT * INTO STRICT active_row FROM game_world_reset_active WHERE world_id=NEW.world_id;
 IF cfg.mode IN(1,3) THEN
  -- The other connection holds this lock until it commits its invalidation.
  PERFORM nextval('max501_cohort_probe_ready');
  PERFORM pg_advisory_lock(cfg.advisory_key);
  PERFORM pg_advisory_unlock(cfg.advisory_key);
  IF cfg.mode=1 THEN
   IF game_world_reset_drained_uncached(NEW.world_id,NEW.reset_epoch) THEN RAISE EXCEPTION 'concurrent write did not invalidate the full proof'; END IF;
   IF max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'kind=2 reused after concurrent commit'; END IF;
   INSERT INTO game_world_reset_active SELECT (active_row).*;
  ELSE
   SELECT last_value INTO producer_before FROM max501_cohort_producer_called;
   IF NOT max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'unrelated World invalidated current authority'; END IF;
   IF producer_before<>(SELECT last_value FROM max501_cohort_producer_called) THEN RAISE EXCEPTION 'unrelated World recomputed cohort'; END IF;
   IF NOT EXISTS(SELECT 1 FROM pg_temp.game_world_reset_proof_cache_state_v1 WHERE kind=2 AND cardinality(proven_items)=cfg.expected_items AND batch_allowed) THEN
    RAISE EXCEPTION 'unrelated World discarded cached cohort';
   END IF;
  END IF;
 ELSE
  BEGIN
   DELETE FROM game_world_reset_active WHERE world_id=NEW.world_id;
   IF max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'kind=2 reused after own write'; END IF;
   -- Simulate a trusted stale cache row from another physical transaction.
   -- Current visibility alone is insufficient: the xid fence must reject it.
   INSERT INTO pg_temp.game_world_reset_proof_cache_state_v1
    (kind,xact_id,visibility_snapshot,write_fence,item_id,world_id,reset_epoch,proven_items,batch_allowed)
    VALUES(2,cfg.foreign_xid,pg_current_snapshot()::text,cached.write_fence,cached.item_id,cached.world_id,cached.reset_epoch,cached.proven_items,true);
   IF max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'kind=2 reused a foreign xid'; END IF;
   BEGIN
    INSERT INTO game_world_reset_active SELECT (active_row).*;
    IF NOT max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'savepoint repaired proof missing'; END IF;
    IF NOT EXISTS(SELECT 1 FROM pg_temp.game_world_reset_proof_cache_state_v1 WHERE kind=2 AND NEW.item_instance_id=ANY(proven_items)) THEN
     RAISE EXCEPTION 'savepoint did not cache the repaired cohort';
    END IF;
    RAISE EXCEPTION 'roll back repaired authority and its cache' USING ERRCODE='ZX001';
   EXCEPTION WHEN SQLSTATE 'ZX001' THEN inner_rolled_back:=true;
   END;
   -- The outer state is invalid again. A leaked positive inner proof must fail.
   IF game_world_reset_drained_uncached(NEW.world_id,NEW.reset_epoch) THEN RAISE EXCEPTION 'rollback did not restore invalid authority'; END IF;
   IF NOT inner_rolled_back OR max501_cohort_proof_or_false(NEW.item_instance_id) THEN
    RAISE EXCEPTION 'kind=2 cache leaked across rollback to invalid authority';
   END IF;
   RAISE EXCEPTION 'restore original authority' USING ERRCODE='ZX002';
  EXCEPTION WHEN SQLSTATE 'ZX002' THEN outer_rolled_back:=true;
  END;
  IF NOT outer_rolled_back THEN RAISE EXCEPTION 'outer rollback missing'; END IF;
 END IF;
 IF NOT max501_cohort_proof_or_false(NEW.item_instance_id) THEN RAISE EXCEPTION 'restored cohort proof missing'; END IF;
 PERFORM nextval('max501_cohort_probe_passed');
 RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION max501_cohort_probe() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER zzz_max501_cohort_probe AFTER INSERT ON game_item_decay_retire_receipts
 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION max501_cohort_probe();
").execute(&h.pool).await?;
        // Observe the real producer without changing any of its proof predicates.
        let (definition, body): (String, String) = sqlx::query_as(
            "SELECT pg_get_functiondef(oid),prosrc FROM pg_proc WHERE oid='game_world_reset_items_proven_set(uuid)'::regprocedure",
        ).fetch_one(&h.pool).await?;
        assert_eq!(definition.matches(body.as_str()).count(), 1);
        assert_eq!(body.matches("\nBEGIN\n").count(), 1);
        let observed = body.replacen("\nBEGIN\n", "\nBEGIN\n PERFORM nextval('max501_cohort_producer_called');\n", 1);
        sqlx::raw_sql(sqlx::AssertSqlSafe(definition.replacen(body.as_str(), &observed, 1))).execute(&h.pool).await?;
        const ADVISORY_KEY: i64 = 645_012_837;
        sqlx::query("INSERT INTO max501_cohort_probe_config VALUES($1,$2,$3::text::xid8,$4)")
            .bind(mode).bind(i32::try_from(items.len())?).bind(foreign_xid).bind(ADVISORY_KEY).execute(&h.pool).await?;
        if mode == 2 {
            sqlx::raw_sql(r"
CREATE FUNCTION max501_hold_cursor() RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
 IF NOT EXISTS(SELECT 1 FROM pg_cursors WHERE name='max501_hold_cursor') THEN
  EXECUTE 'DECLARE max501_hold_cursor CURSOR WITH HOLD FOR SELECT 1';
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER max501_hold_cursor BEFORE INSERT ON game_item_decay_retire_receipts
 FOR EACH ROW EXECUTE FUNCTION max501_hold_cursor();
").execute(&h.pool).await?;
        }
        let other_world = id(198);
        if mode == 3 {
            // Clone a valid synthetic reset target, changing only its WorldId.
            // This adds no Items and leaves the measured root's facts untouched.
            sqlx::query("INSERT INTO game_world_reset_epochs SELECT (jsonb_populate_record(NULL::game_world_reset_epochs,to_jsonb(e)||jsonb_build_object('world_id',encode($1,'hex')::uuid))).* FROM game_world_reset_epochs e WHERE world_id=encode($2,'hex')::uuid")
                .bind(other_world.as_slice()).bind(id(WORLD).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_world_reset_jobs SELECT (jsonb_populate_record(NULL::game_world_reset_jobs,to_jsonb(j)||jsonb_build_object('world_id',encode($1,'hex')::uuid))).* FROM game_world_reset_jobs j WHERE world_id=encode($2,'hex')::uuid")
                .bind(other_world.as_slice()).bind(id(WORLD).as_slice()).execute(&h.pool).await?;
        }
        if mode == 1 || mode == 3 {
            let mut blocker = h.pool.acquire().await?;
            sqlx::query("SELECT pg_advisory_lock($1)").bind(ADVISORY_KEY).execute(&mut *blocker).await?;
            let invalidate = async {
                let action: TestResult = async {
                    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
                    loop {
                        let ready: bool = sqlx::query_scalar("SELECT is_called FROM max501_cohort_probe_ready").fetch_one(&h.pool).await?;
                        if ready { break; }
                        if tokio::time::Instant::now() >= until { return Err("cohort commit probe did not become ready".into()); }
                        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                    }
                    let changed = if mode == 1 {
                        sqlx::query("DELETE FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid").bind(id(WORLD).as_slice()).execute(&h.pool).await?
                    } else {
                        sqlx::query("UPDATE game_world_reset_jobs SET revision=revision+1 WHERE world_id=encode($1,'hex')::uuid").bind(other_world.as_slice()).execute(&h.pool).await?
                    };
                    if changed.rows_affected()!=1 { return Err("concurrent invalidation did not change authority".into()); }
                    Ok(())
                }.await;
                let unlocked: bool = sqlx::query_scalar("SELECT pg_advisory_unlock($1)").bind(ADVISORY_KEY).fetch_one(&mut *blocker).await?;
                assert!(unlocked);
                action
            };
            let (retired, invalidated) = tokio::join!(h.root.retire_world_reset_ground(&authority, &h.node, &reset), invalidate);
            invalidated?;
            assert!(retired.map_err(debug)?);
        } else {
            assert!(h.root.retire_world_reset_ground(&authority, &h.node, &reset).await.map_err(debug)?);
        }
        let passed: (i64, bool) = sqlx::query_as("SELECT last_value,is_called FROM max501_cohort_probe_passed").fetch_one(&h.pool).await?;
        assert_eq!(passed, (1,true), "the real deciding transaction exercised the cohort probe");
        for item in items { assert_eq!(h.item_state(item).await?, (0,2)); }
        drop(authority);
        drop(seal);
        Ok(())
    }.await;
    h.cleanup().await?;
    result
}

fn world_reset_cohort_cache_qualification(mode: i16) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(run_world_reset_cohort_cache_qualification(admin, mode))
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "World reset cohort qualification thread panicked")?
        .map_err(Into::into)
}

#[test]
fn player_death_world_reset_cohort_cache_invalidates_writes_and_savepoints() -> TestResult {
    world_reset_cohort_cache_qualification(0)
}
#[test]
fn player_death_world_reset_cohort_cache_invalidates_concurrent_commit() -> TestResult {
    world_reset_cohort_cache_qualification(1)
}
#[test]
fn player_death_world_reset_hold_cursor_bypasses_cohort_cache() -> TestResult {
    world_reset_cohort_cache_qualification(2)
}

#[test]
fn player_death_world_reset_unrelated_world_commit_preserves_cohort() -> TestResult {
    world_reset_cohort_cache_qualification(3)
}
