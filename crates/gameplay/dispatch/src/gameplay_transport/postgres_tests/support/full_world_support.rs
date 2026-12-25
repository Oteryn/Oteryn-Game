//! Shared E2E-WORLD-1 setup and durable observations.

pub(super) use super::fixture::{Harness, debug, id, run};

pub(super) use super::{
    Dependencies, TestResult, prepare_current_session, reset, track_with_lease,
};

pub(super) use crate::content::channel_content_pin::ChannelContentPin;

pub(super) use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

pub(super) use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};

pub(super) use crate::durability::item_mint::{
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
};

pub(super) use crate::durability::item_transfer::{ItemTransferDestination, ItemTransferRequest};

pub(super) use crate::foundation::{
    CharacterLease, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementFacing,
    MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements,
};

pub(super) use crate::gameplay_transport::ComposedFreshAdmission;

pub(super) use crate::gameplay_transport::capabilities::SelectedCapabilities;

pub(super) use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
    SessionContinuity, UseCommand,
};

pub(super) use crate::gameplay_transport::item_ref_admission::{
    NativeItemWeights, generation_item_facts,
};

pub(super) use crate::gameplay_transport::item_view::{
    ItemKey, ItemViewContinuity, SessionItemView,
};

pub(super) use crate::gameplay_transport::kill_reward::DrainOutcome;

pub(super) use crate::gameplay_transport::last_position::AdmissionPosition;

pub(super) use crate::gameplay_transport::npc_talk::NpcTalkBook;

pub(super) use crate::gameplay_transport::npc_trade_command::NpcTradeStep;

pub(super) use crate::map::boot::{BootPins, boot, tests as bundle_fixture};

pub(super) use crate::map::facts::ItemDefinition;

pub(super) use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

pub(super) use oteryn_protocol_oteryn::attack::AttackIntentDisposition;

pub(super) use oteryn_protocol_oteryn::depot::*;

pub(super) use oteryn_protocol_oteryn::logout::LogoutResult;

pub(super) use oteryn_protocol_oteryn::npc_service::{
    NpcIntentDisposition, NpcTalkIntent, NpcTradeIntent, NpcTradeSide,
};

pub(super) use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

pub(super) use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) use std::sync::Arc;

pub(super) use std::time::Duration;

pub(super) const GOLD: &str = "oteryn:item.tibia.i3031";

pub(super) const BACKPACK: &str = "oteryn:item.tibia.i2854";

/// A generated-reply merchant whose Service sells cheap goods for plain coin.
pub(super) const NPC: &str = "oteryn:npc.asphota";

/// The pinned entry start; two paced West steps reach the trade cell.
pub(super) const ENTRY: (i32, i32) = (10, 0);

pub(super) const TRADE_CELL: MovementLocalPosition = MovementLocalPosition {
    x: 8,
    y: 0,
    floor: 7,
};

/// Beside the depot locker the bundle fixture places at x 6.
pub(super) const LOCKER_CELL: MovementLocalPosition = MovementLocalPosition {
    x: 7,
    y: 0,
    floor: 7,
};

pub(super) const NPC_CELL: (u16, u16) = (9, 1);

pub(super) const RAT_CELL: MovementLocalPosition = MovementLocalPosition {
    x: 8,
    y: 1,
    floor: 7,
};

pub(super) const DEPOT_BOX: u8 = 17;

/// Every durable value the chain can move, as one comparable row set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ledger {
    /// `(production key, quantity, instance)` of the main backpack's entries, ordered.
    pub(super) backpack: Vec<(String, i64, [u8; 16])>,
    pub(super) npc_trades: i64,
    pub(super) npc_trade_lines: i64,
    pub(super) xp_receipts: i64,
    pub(super) experience: i64,
    pub(super) corpse_mints: i64,
    pub(super) corpse_entries: i64,
    pub(super) transfer_receipts: i64,
    pub(super) depot_receipts: i64,
    pub(super) depot_counter: Option<(String, i32)>,
    pub(super) live_items: i64,
    pub(super) live_quantity: i64,
}

pub(super) async fn ledger(h: &Harness) -> TestResult<Ledger> {
    let backpack: Vec<(String, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint, decode(replace(i.item_instance_id::text,'-',''),'hex') \
         FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id) \
         WHERE e.character_id = encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    let count = |sql: &'static str| async move {
        Ok::<i64, Box<dyn std::error::Error>>(sqlx::query_scalar(sql).fetch_one(&h.pool).await?)
    };
    Ok(Ledger {
        backpack: backpack
            .into_iter()
            .map(|(key, quantity, id)| Ok((key, quantity, id.as_slice().try_into()?)))
            .collect::<TestResult<_>>()?,
        npc_trades: count("SELECT count(*) FROM game_npc_trades").await?,
        npc_trade_lines: count("SELECT count(*) FROM game_npc_trade_lines").await?,
        xp_receipts: count("SELECT count(*) FROM game_character_xp_receipts").await?,
        experience: count("SELECT coalesce(sum(total_experience),0)::bigint FROM game_character_progression_state")
            .await?,
        corpse_mints: sqlx::query_scalar(
            "SELECT count(*) FROM game_item_mint_receipts WHERE loot_purpose_key = $1 \
             AND materialized_at IS NOT NULL",
        )
        .bind(crate::durability::item_mint::CORPSE_MATERIALIZATION_PURPOSE_KEY)
        .fetch_one(&h.pool)
        .await?,
        corpse_entries: count("SELECT count(*) FROM game_item_corpse_container_entries").await?,
        transfer_receipts: count("SELECT count(*) FROM game_item_transfer_receipts").await?,
        depot_receipts: count(
            "SELECT count(*) FROM game_item_loop_move_receipts WHERE depot_town=0 AND depot_box=17",
        )
        .await?,
        depot_counter: sqlx::query_as(
            "SELECT next_ordinal::text, committed FROM game_character_depot_box_counters \
             WHERE town_id=0 AND box_number=17",
        )
        .fetch_optional(&h.pool)
        .await?,
        live_items: count("SELECT count(*) FROM game_item_instances WHERE lifecycle = 1").await?,
        live_quantity: count(
            "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle = 1",
        )
        .await?,
    })
}

pub(super) fn gold(ledger: &Ledger) -> i64 {
    ledger
        .backpack
        .iter()
        .filter(|(key, _, _)| key == GOLD)
        .map(|(_, quantity, _)| quantity)
        .sum()
}

/// Publish the field policy for the fixture's actual Channel readiness revision.
pub(super) async fn publish_pvp_field_policy(
    h: &Harness,
    scope: crate::foundation::RuntimeScopeRefV1,
) -> TestResult {
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
    };
    let guard = AdmissionGuardStore::from_root(h.root.clone())
        .load(&[AdmissionAuthorityGuardKeyV1::Runtime(scope)])
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or("movement runtime guard")?;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ready: true,
        world_policy_revision,
        ..
    } = guard.state
    else {
        return Err("ready movement runtime guard required".into());
    };
    let world = scope.world_id();
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(world.as_bytes().as_slice()).bind(&world_policy_revision).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'movement-fixture')")
        .bind(world.as_bytes().as_slice()).bind(&world_policy_revision).execute(&h.pool).await?;
    Ok(())
}

pub(super) async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult<MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position())
}

pub(super) async fn step_west(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<MovementLocalPosition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    let (outcome, _) = owner.paced_step(actor, session, StepDirection::West).await;
    assert_eq!(outcome.disposition, StepDisposition::Moved, "{outcome:?}");
    position(owner, actor).await
}

/// The successor admission of the fixture Character, as the loop-training reload does: refresh
/// the fixture Platform sources through their owner API, then commit the next fresh admission.
pub(super) async fn relogin(h: &Harness) -> TestResult<GameSessionId> {
    relogin_as(h, id(41), id(40), id(110)).await
}

pub(super) async fn relogin_as(
    h: &Harness,
    character: [u8; 16],
    account: [u8; 16],
    successor: [u8; 16],
) -> TestResult<GameSessionId> {
    relogin_into(h, character, account, successor, None)
        .await
        .map(|(session, _)| session)
}

pub(super) async fn relogin_request(
    h: &Harness,
) -> TestResult<(
    GameSessionId,
    crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
)> {
    relogin_into(h, id(41), id(40), id(110), None).await
}

/// `relogin_as`, optionally into another assigned Channel of the World (chsw).
pub(super) async fn relogin_into(
    h: &Harness,
    character: [u8; 16],
    account: [u8; 16],
    successor: [u8; 16],
    channel: Option<crate::foundation::ChannelId>,
) -> TestResult<(
    GameSessionId,
    crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
)> {
    relogin_from(&h.pool, &h.root, character, account, successor, channel).await
}

pub(super) async fn relogin_from(
    pool: &sqlx::PgPool,
    root: &crate::durability::DurabilityRoot,
    character: [u8; 16],
    account: [u8; 16],
    successor: [u8; 16],
    channel: Option<crate::foundation::ChannelId>,
) -> TestResult<(
    GameSessionId,
    crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
)> {
    let next = successor_request(pool, root, character, account, successor, channel).await?;
    let store = FreshAdmissionStore::from_root(root.clone());
    assert!(matches!(
        store.commit(&next).await?,
        crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::Committed(_)
    ));
    // A replayed commit of the same request admits no third lease.
    assert!(matches!(
        store.commit(&next).await?,
        crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::ExistingCommitted(_)
    ));
    let next_session = GameSessionId::decode(&successor).map_err(debug)?;
    let predecessor_lease = next
        .operation()
        .authorization
        .current_facts
        .character_lease_generation;
    assert_eq!(
        store
            .current_session(next_session)
            .await?
            .current_character_lease()
            .generation(),
        predecessor_lease + 1
    );
    Ok((next_session, next))
}

pub(super) async fn successor_request(
    pool: &sqlx::PgPool,
    root: &crate::durability::DurabilityRoot,
    character: [u8; 16],
    account: [u8; 16],
    successor: [u8; 16],
    channel: Option<crate::foundation::ChannelId>,
) -> TestResult<crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1> {
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::foundation::admission_authority_publication::AdmissionAuthorityGuardStateV1 as State;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(pool)
            .await?;
    let guards = AdmissionGuardStore::from_root(root.clone());
    let template = super::fresh_fixture::fresh::Source::new(now)?;
    let mut current = crate::foundation::fnd04_verifier::FreshCurrentEvidence {
        account_id: crate::gameplay_transport::canonical_uuid(&account),
        character_id: crate::foundation::CharacterId::decode(&character).map_err(debug)?,
        ..template.current
    };
    if let Some(channel) = channel {
        current.channel_id = channel;
    }
    let mut source = super::fresh_fixture::fresh::Source::with_current(now, current)?;
    let keys = source
        .rows
        .iter()
        .map(|row| row.key.clone())
        .collect::<Vec<_>>();
    source.rows = guards
        .load(&keys)
        .await?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("current source publications")?;
    refresh_login_security(&guards, &source, now).await?;
    source.rows = guards
        .load(&keys)
        .await?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("refreshed current publications")?;
    source.current.character_lease_generation = source
        .rows
        .iter()
        .find_map(|row| match &row.state {
            State::Character {
                lease_generation, ..
            } => Some(*lease_generation),
            _ => None,
        })
        .ok_or("current Character lease generation")?;
    // Bind the successor to the exact current runtime publication, including
    // the policy used by native Trade and the generation used by other Channels.
    for row in &source.rows {
        if let State::Runtime {
            ownership_generation,
            route_revision,
            runtime_observation_revision,
            ruleset_revision,
            content_revision,
            map_revision,
            world_policy_revision,
            offer_revision,
            ..
        } = &row.state
        {
            source.current.scope_ownership_generation = *ownership_generation;
            source.current.route_revision = route_revision.clone();
            source.current.runtime_observation_revision = runtime_observation_revision.clone();
            source.current.ruleset_revision = ruleset_revision.clone();
            source.current.content_revision = content_revision.clone();
            source.current.map_revision = map_revision.clone();
            source.current.world_policy_revision = world_policy_revision.clone();
            source.current.offer_revision = offer_revision.clone();
        }
    }
    let (transport, nonce) = if character == id(41) && successor == id(110) && channel.is_none() {
        ([8; 16], [8; 32])
    } else {
        (id(112), [91; 32])
    };
    source.published_runtime_request(
        GameSessionId::decode(&successor).map_err(debug)?,
        crate::foundation::AuthenticatedTransportRefV1::decode(&transport).map_err(debug)?,
        nonce,
    )
}

/// Publish current signing and account observations without changing their authority state.
pub(super) async fn refresh_login_security(
    guards: &crate::durability::admission_authority_guards::AdmissionGuardStore,
    source: &super::fresh_fixture::fresh::Source,
    now: i64,
) -> TestResult {
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1 as Key, AdmissionAuthorityGuardStateV1 as State,
        AdmissionAuthorityPublicationV1, AdmissionPublicationPreconditionV1,
    };
    let mut refresh =
        super::fresh_fixture::fresh::Source::with_current(now, source.current.clone())?;
    refresh.rows = source
        .rows
        .iter()
        .filter(|row| matches!(row.key, Key::Account { .. } | Key::SigningTrust { .. }))
        .cloned()
        .collect();
    for row in &mut refresh.rows {
        row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
            expected_publication_revision: row.publication_revision,
        };
        row.publication_revision += 1;
        row.source.source_revision += 1;
        row.source.decision_identity = format!("full-world-source-{}", row.source.source_revision);
        row.source.source_observed_at = now;
        if let State::Account { security, .. } = &mut row.state {
            security.provenance.publication_revision = row.publication_revision;
            security.provenance.source_revision = row.source.source_revision;
            security.provenance.accepted_source_revision = row.source.source_revision;
            security.provenance.decision_identity = row.source.decision_identity.clone();
            security.provenance.accepted_decision_identity = row.source.decision_identity.clone();
            security.provenance.source_observed_at = now;
        }
    }
    let publication = AdmissionAuthorityPublicationV1::prepare(&refresh, now).map_err(debug)?;
    guards.publish(&publication).await.map_err(debug)?;
    Ok(())
}

// Shared lexical fixture: the controller, authority and owner borrow each other. Keeping
// their setup in one macro preserves those lifetimes without copying setup into each case.
pub(super) fn default_world_cast_facts() -> crate::spell::cast::CharacterCastFacts {
    crate::spell::cast::CharacterCastFacts {
        vocation: crate::spell::Vocation::Monk,
        // Minimum fist damage stays above the rat's defence and armor.
        level: 50,
        ..crate::gameplay_transport::actor_spell::tests::FACTS
    }
}

macro_rules! world_scenario {
    ($tag:literal, $(configure = $configure:expr,)? $(forge_at: $forge_at:expr,)? $(actor_capacity: $capacity:expr, cast_facts: $facts:expr,)? |$h:ident, $request:ident, $seal:ident, $authority:ident, $world_id:ident, $native:ident, $world:ident, $cells:ident, $room:ident, $pin:ident, $deps:ident, $actor:ident, $session:ident, $owner:ident, $fence:ident, $admitted:ident| $body:block $(, $book_text:expr)?) => {{
        use $crate::gameplay_transport::monk_save::postgres_tests::full_world_support::*;
        run(async |admin| {
        use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
        // These scenarios assert ordinary combat awards independently of the live calendar.
        let _event_clock = test_clock::set(Schedule::default(), 0);
        let (actor_capacity, cast_facts) = (4, default_world_cast_facts());
        $(let (actor_capacity, cast_facts) = { let _ = (actor_capacity, cast_facts); ($capacity, $facts) };)?
        reset();
        let $h = Harness::create_with_admission_seed(admin, $tag, false, false).await?;
        let version: String = sqlx::query_scalar("SHOW server_version").fetch_one(&$h.pool).await?;
        eprintln!("POSTGRES_DATABASE_STARTED {} version={version}", $tag);
        let $request = prepare_current_session(&$h).await?;
        let $seal = $h.recovery.seal_current().map_err(debug)?;
        let $authority = $h
            .root
            .open_character_authority(&$seal)
            .await
            .map_err(debug)?;
        let $world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;

        // One production generation (spells manifest with loot tables) for items, NPC offers,
        // the rat and its loot. Its training formula uses the fixture's durable content revision.
        let (controller, activated) =
            $crate::gameplay_transport::monk_save::postgres_tests::death_ml_loss_composed_fixtures::production_generation_with_pin($world_id, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let $native = active.native_gameplay().ok_or("native gameplay")?;
        let index = $native.item_index().ok_or("item index")?;
        let typed = |key: &str| {
            crate::gameplay_transport::item_look::typed_definition(
                index,
                index.definition_ref("Item", key, "definition-r1")?,
            )
        };
        let backpack_definition = typed(BACKPACK).ok_or("backpack definition")?;
        let gold_definition = typed(GOLD).ok_or("gold definition")?;
        let backpack_facts = generation_item_facts($native, &backpack_definition).map_err(debug)?;
        let gold_facts = generation_item_facts($native, &gold_definition).map_err(debug)?;
        let wire_id = |key: &str| -> TestResult<u32> {
            Ok(index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("wire id")?
                .get()
                - 1)
        };

        // The depot bundle fixture (locker at x 6), widened with open grass for the walk, the
        // NPC and the rat, through the production writer, loader and boot.
        let (bytes, mut bundle_pins) = bundle_fixture::bundle_with_item_ids(
            (BACKPACK, wire_id(BACKPACK)?),
            (GOLD, wire_id(GOLD)?),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        // The fixture's `terrain:grass` carries no Tibia source id, which leaves its tiles'
        // spell facts unknown and refuses every attack on them (BUNDLE-TILES-1): route the
        // ground through a Tibia ground key, as the PvP bundle fixture does.
        bundle.manifest.palette.first_mut().ok_or("ground palette")?.key =
            "oteryn:item.tibia.i100".into();
        let sector = bundle.sectors.first_mut().ok_or("bundle sector")?;
        sector
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 6)
            .ok_or("locker tile")?
            .items
            .get_mut(1)
            .ok_or("locker item")?
            .attrs
            .depot = Some(0);
        let grass = |x, y| oteryn_world_bundle::sector::Tile {
            x,
            y,
            flags: 0,
            house: 0,
            zones: vec![],
            items: vec![oteryn_world_bundle::sector::Item {
                palette: 0,
                depth: 0,
                attrs: oteryn_world_bundle::sector::Attrs::default(),
            }],
        };
        sector.tiles.extend((8..=12).map(|x| grass(x, 0)));
        sector.tiles.extend((6..=12).map(|x| grass(x, 1)));
        $(
            use oteryn_world_bundle::bundle::{Family, PaletteEntry};
            use oteryn_world_bundle::sector::{Attrs, Item};
            let key = "oteryn:item.tibia.i11441";
            let palette = u32::try_from(bundle.manifest.palette.len())?;
            bundle.manifest.palette.push(PaletteEntry {
                key: key.into(), family: Family::Item, id: wire_id(key)?, terrain: None,
            });
            for (x, text) in [(9, $book_text), (11, "Observations about sea creatures")] {
                sector.tiles.iter_mut().find(|tile| (tile.x, tile.y) == (x, 1))
                    .ok_or("training book tile")?.items.push(Item {
                        palette, depth: 0, attrs: Attrs { text: Some(text.into()), ..Attrs::default() },
                    });
            }
        )?
        $(($configure)(sector);)?
        sector.tiles.sort_by_key(|tile| (tile.y, tile.x));
        $(
            if let Some(forge_at) = $forge_at {
                $crate::gameplay_transport::monk_save::postgres_tests::item_forge_fixtures::support::place_forge(
                    &mut bundle, index, forge_at,
                )?;
            }
        )?
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        bundle_pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &bundle_pins).map_err(debug)?;
        let $world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: bundle_pins,
                start: crate::map::overlay::TilePos {
                    x: u16::try_from(ENTRY.0)?,
                    y: u16::try_from(ENTRY.1)?,
                    floor: -7,
                },
            },
            $world_id,
            crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
            |key| {
                Some(ItemDefinition {
                    reference: index.definition_ref("Item", key, "definition-r1")?,
                    solid: Some(key == BACKPACK || key == $crate::gameplay_transport::monk_save::postgres_tests::item_forge_fixtures::support::FORGE_KEY),
                    blocks_projectile: false,
                    pickupable: key == GOLD,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let $cells = $world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let $room = activated
            .qualified_room()
            .bundle_view(
                $cells.clone(),
                $world.frame_binding_digest($world_id),
                $world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: ENTRY.0,
                    y: ENTRY.1,
                    floor: 7,
                },
            )
            .ok_or("bundle combat room")?;
        let $pin = ChannelContentPin::from_activation(
            $world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            $room.frame_binding().digest(),
            $room.map_revision_digest(),
            (ENTRY.0, ENTRY.1, 7),
        );
        let mut $deps =
            Dependencies::with_content($pin.clone(), $room.clone(), $native.spell_book().clone())?;
        $deps.combat_room = Some($room.clone());
        // The Channel holds the player, the merchant, the rat and the successor's $actor, as the
        // autowalk case widens its runtime: the fixture default seats two.
        let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
            $deps.$admitted.$world_id,
            $deps.$admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            actor_capacity,
            $pin.clone(),
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session($deps.$admitted.game_session_id)
            .map_err(debug)?;
        $deps.$actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        $native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        $deps.runtime = tokio::sync::Mutex::new(runtime);
        let $actor = $deps.$actor;
        let $session = $deps.$admitted.game_session_id;

        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&$h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&$h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(activated.frame_binding().digest().as_slice())
            .execute(&$h.pool).await?;

        let mut $owner = $deps.$owner(&$h, &$authority);
        $owner.active_generation = Some(active);
        $owner.movement_cells = (&$cells).into();
        $owner.clock_origin = std::time::Instant::now()
            .checked_sub(Duration::from_secs(600))
            .ok_or("a monotonic clock older than ten minutes")?;

        // 1. Login and admission: the committed fresh $session enters the Channel on the pinned
        // entry start with its Character lease bound, and its $session is tracked for logout.
        let $fence = crate::gameplay_transport::item_fence_of(
            FreshAdmissionStore::from_root($h.root.clone())
                .current_session_at($session)
                .await?
                .0,
        )
        .ok_or("item fence")?;
        {
            let mut runtime = $deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position($actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    $actor,
                    $session,
                    CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            // Only a Monk owns Harmony and forced Serene time.
            let monk = if cast_facts.vocation == $crate::spell::Vocation::Monk {
                (3, 7_000_000)
            } else {
                (0, 0)
            };
            let mut states = $owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(
                        &runtime,
                        $actor,
                        $session,
                        cast_facts,
                        monk,
                        $owner.owner_now(),
                    )
                    .is_some()
            );
        }
        track_with_lease(&$owner, &$deps, $fence.character_lease_generation)?;
        let mut $admitted = $deps.$admitted;
        $admitted.first_entry = FirstEntryOutcome::Positioned;
        $admitted.item_fence = Some($fence);
        $owner.admit_progression_session(&mut $admitted).await;
        assert!($owner.progression_binding($session).is_some());
        $owner.admit_loop_training(&mut $admitted).await;
        assert_eq!($admitted.first_entry, FirstEntryOutcome::Positioned);
        assert_eq!(
            position(&$owner, $actor).await?,
            MovementLocalPosition {
                x: ENTRY.0,
                y: ENTRY.1,
                floor: 7
            }
        );

        // The purse: a backpack and 100 gold through the existing MINT and TRANSFER owners.
        for (ordinal, definition, quantity) in [
            (0_u64, &backpack_definition, 1_u32),
            (1, &gold_definition, 100_u32),
        ] {
            let mut seed = $h
                .root
                .freeze_item_mint(
                    &$authority,
                    &$h.node,
                    ItemMintRequest {
                        cause: ItemMintCause::for_test(
                            $world_id,
                            $deps.$admitted.channel_id,
                            $fence.scope_ownership_generation,
                            u32::try_from(ordinal + 1)?,
                            1,
                            TypedDefinitionRef {
                                family: "LootTable".into(),
                                production_key: "fixture:loot.full-world-purse".into(),
                                revision_ref: "definition-r1".into(),
                            },
                            "fixture:purpose.full-world-purse".into(),
                            0,
                        ),
                        item: definition.clone(),
                        quantity,
                        ground: GroundPlacement {
                            spatial_position:
                                crate::durability::map_item_mint_audit::map_item_spatial_position(
                                    u16::try_from(ENTRY.0)?, u16::try_from(ENTRY.1)?, -7,
                                ),
                            corpse_ref: id(3).to_vec(),
                            map_revision: $world.map_revision().into(),
                            content_revision: "content-1".into(),
                            native_room_placement_context: $world.base().digest().to_vec(),
                        },
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                )
                .await
                .map_err(debug)?;
            let permit = $owner.optional_spell_lane_permit().await.ok_or("lane")?;
            let minted = match $h
                .root
                .commit_item_mint(&permit, &$authority, &$h.node, &mut seed)
                .await
                .map_err(debug)?
            {
                ItemMintOutcome::Committed(item) => item.item_instance_id,
                other => return Err(debug(other)),
            };
            let mut transfer = $h
                .root
                .freeze_item_transfer(
                    &$authority,
                    &$h.node,
                    $fence,
                    ItemTransferRequest {
                        weight_generation_digest: $native.source_digest(),
                        command: CommandRef::new(
                            $session,
                            CommandId::new(900 + ordinal).map_err(debug)?,
                        ),
                        source_item_instance_id: minted,
                        destination: if ordinal == 0 {
                            ItemTransferDestination::ContainerSlot
                        } else {
                            ItemTransferDestination::MainBackpack
                        },
                        item: if ordinal == 0 {
                            backpack_facts.clone()
                        } else {
                            gold_facts.clone()
                        },
                        backpack: (ordinal != 0).then(|| backpack_facts.clone()),
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                    &NativeItemWeights($native),
                )
                .await
                .map_err(debug)?;
            $h.root
                .commit_item_transfer(
                    &permit,
                    &$authority,
                    &$h.node,
                    $fence,
                    &mut transfer,
                    &NativeItemWeights($native),
                )
                .await
                .map_err(debug)?;
        }

            $body
        })
    }};
}

pub(super) use world_scenario;

/// Wait for the session's actual query limiter to make room for a LOG command.
pub(super) async fn await_quest_log_slot(admitted: &super::AdmittedSession) -> TestResult {
    use crate::gameplay_transport::quest_log::QUEST_LOG_QUERY_WINDOW;

    let window = admitted.continuity.quest_log.queries;
    let mut poll = tokio::time::interval(Duration::from_millis(10));
    tokio::time::timeout(2 * QUEST_LOG_QUERY_WINDOW, async {
        loop {
            poll.tick().await;
            let mut candidate = window;
            if candidate.admit(tokio::time::Instant::now()) {
                break;
            }
        }
    })
    .await?;
    Ok(())
}

pub(super) async fn journey_quest_line(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    quest: &str,
) -> TestResult<(
    u32,
    Option<oteryn_gameplay_quests::quest::log::ProjectedLine>,
)> {
    use crate::gameplay_transport::quest_log::QuestLogObservation;
    use oteryn_gameplay_quests::quest::{
        loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    };
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let QuestLogObservation::Changed(copy) = owner
        .quest_log_observation(
            admitted.runtime_actor.ok_or("journey actor")?,
            admitted.game_session_id,
            None,
        )
        .await
    else {
        return Err("journey quest log copy".into());
    };
    let state = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&state)?.content;
    let index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|entry| entry.key == quest)
            .ok_or("journey quest log entry")?,
    )?;
    Ok((index, journal.line(&*copy.copy, index)))
}

pub(super) async fn journey_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    query: oteryn_protocol_oteryn::quest_log::QuestLogQuery,
) -> TestResult<oteryn_protocol_oteryn::quest_log::QuestLogView> {
    use crate::gameplay_transport::connection::ConnectionEnd;
    use oteryn_protocol_oteryn::quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, STATE_DOMAIN_QUEST_LOG, decode_quest_log,
        encode_quest_log_query,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    await_quest_log_slot(admitted).await?;
    let command_id = admitted.continuity.next_command_id;
    let command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &encode_quest_log_query(&query).map_err(debug)?,
        },
    )
    .map_err(debug)?;
    let mut framed = u32::try_from(command.len())?.to_be_bytes().to_vec();
    framed.extend(command);
    let (end, output) = super::weather_wire_fixtures::fixture_access::serve_input_session(
        owner, *admitted, &framed,
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("journey LOG transport ended with {end:?}").into());
    };
    *admitted = next;
    let mut output = output.as_slice();
    let mut accepted = false;
    let mut view = None;
    while !output.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut output).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                accepted = true;
                if query == QuestLogQuery::ListOnly {
                    view = decode_quest_log(result.payload).map_err(debug)?.view;
                }
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_QUEST_LOG && query != QuestLogQuery::ListOnly {
                    view = decode_quest_log(delta.payload).map_err(debug)?.view;
                }
            }
            _ => {}
        }
    }
    assert!(accepted, "LOG command must be accepted");
    view.ok_or_else(|| "LOG command omitted its quest view".into())
}

pub(super) async fn reopen_journey_session(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    pool: &sqlx::PgPool,
    wire_logout: bool,
) -> TestResult<crate::durability::character_progression::CurrentCharacterGameplayFence> {
    use crate::gameplay_transport::connection::{ControllerBinding, SessionContinuity};
    use crate::gameplay_transport::last_position::AdmissionPosition;
    use oteryn_protocol_oteryn::logout::{
        COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
    };

    let old_session = admitted.game_session_id;
    let old_actor = admitted.runtime_actor.ok_or("original actor")?;
    let old = owner
        .current_quest_fence(old_session)
        .await
        .map_err(debug)?
        .ok_or("original gameplay fence")?;
    let account_id = admitted.controller.ok_or("original controller")?.account_id;
    let last = position(owner, old_actor).await?;
    // This source fixture drives the owner clock. Advance past the in-fight cooldown.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(120))
        .ok_or("owner clock")?;
    assert!(owner.track_restored(old_session, old_actor, &AdmissionPosition::FirstLogin, old));
    if wire_logout {
        let command = admitted.continuity.next_command_id;
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_LOGOUT_INTENT,
            Vec::new(),
        )
        .await?;
        assert_eq!(
            decode_logout_result(&reply).map_err(debug)?,
            LogoutResult::Accepted
        );
    } else {
        assert_eq!(
            owner.logout_session(*admitted).await,
            LogoutReply::Result(LogoutResult::Accepted)
        );
    }
    let (session, _) = relogin_from(
        pool,
        owner.root,
        *old.character_id.as_bytes(),
        account_id,
        id(110),
        None,
    )
    .await?;
    assert_ne!(session, old_session);
    let current = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("successor gameplay fence")?;
    assert_eq!(fence.character_id, old.character_id);
    assert_eq!(
        fence.character_lease_generation,
        old.character_lease_generation
            .checked_add(1)
            .ok_or("successor lease")?,
    );
    let saved = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(saved, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &saved)
            .await
            .map_err(debug)?;
        actor
    };
    assert_ne!(actor, old_actor);
    assert!(owner.track_restored(session, actor, &saved, fence));
    *admitted = super::AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id,
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..*admitted
    };
    assert_eq!(position(owner, actor).await?, last);
    owner.admit_premium(account_id, session);
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    Ok(fence)
}

/// End the admitted session, then restore the same character under the next durable lease.
pub(super) async fn relog_quest_journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let previous_session = admitted.game_session_id;
    let previous_actor = admitted.runtime_actor.ok_or("journey actor")?;
    let last = position(owner, previous_actor).await?;
    let previous = owner
        .current_quest_fence(previous_session)
        .await
        .map_err(|()| "journey logout fence")?
        .ok_or("journey logout session")?;
    assert!(owner.track_restored(
        previous_session,
        previous_actor,
        &AdmissionPosition::FirstLogin,
        previous
    ));
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("journey logout clock")?;
    assert_eq!(
        owner.logout_session(*admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );

    let session = relogin(h).await?;
    assert_ne!(session, previous_session);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "journey relog fence")?
        .ok_or("journey relog session")?;
    assert_eq!(fence.character_id, previous.character_id);
    assert_eq!(
        fence.character_lease_generation,
        previous.character_lease_generation + 1
    );
    let saved = owner
        .read_admission_position(fence)
        .await
        .map_err(|()| "journey stored position")?;
    assert!(matches!(saved, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &saved)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &saved, fence));
    *admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry: crate::gameplay_transport::connection::FirstEntryOutcome::Positioned,
        item_fence: Some(fence.item_fence()),
        controller: Some(ControllerBinding {
            transport: current
                .current_transport()
                .ok_or("journey relog controller")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            connection_generation: current.current_connection_generation().get(),
            ..SessionContinuity::FRESH
        },
        ..*admitted
    };
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    assert_eq!(position(owner, actor).await?, last);
    Ok(())
}

pub(super) async fn venore_journey_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: &mut u64,
    quest_index: u32,
    completed: Option<bool>,
) -> TestResult<Option<oteryn_protocol_oteryn::quest_log::QuestLine>> {
    use oteryn_protocol_oteryn::quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    };

    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    // All queries share the live client's sliding rate window, including ListOnly.
    // Poll a copy so the actual command still owns admission to the window.
    let deadline = tokio::time::Instant::now()
        + 2 * crate::gameplay_transport::quest_log::QUEST_LOG_QUERY_WINDOW;
    loop {
        let now = tokio::time::Instant::now();
        let mut window = admitted.continuity.quest_log.queries;
        if window.admit(now) {
            break;
        }
        assert!(now < deadline, "quest log query window stayed full");
        tokio::task::yield_now().await;
    }
    let query = match completed {
        Some(_) => QuestLogQuery::Quest { quest_index },
        None => QuestLogQuery::ListOnly,
    };
    let payload = encode_quest_log_query(&query).map_err(debug)?;
    let Some(completed) = completed else {
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            *command,
            COMMAND_TYPE_QUEST_LOG_QUERY,
            payload,
        )
        .await?;
        *command += 1;
        let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view
        else {
            return Err("missing initial quest log list".into());
        };
        assert!(entries.iter().all(|entry| entry.quest_index != quest_index));
        return Ok(None);
    };

    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
        encode_client_command,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: *command,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&u32::try_from(frame.len())?.to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("journey journal connection: {end:?}").into());
    };
    *admitted = next;
    *command += 1;
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut frames = output.as_slice();
    while !frames.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG
                && let Some(QuestLogView::Line(line)) =
                    decode_quest_log(delta.payload).map_err(debug)?.view
            {
                assert_eq!(line.quest_index, quest_index);
                assert_eq!(line.completed, completed);
                return Ok(Some(line));
            }
        }
    }
    Err(format!("missing production journal line {quest_index}, completed={completed}").into())
}
