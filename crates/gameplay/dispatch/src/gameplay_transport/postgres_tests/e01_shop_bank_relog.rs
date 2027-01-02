//! E01: authored Sam and Paulie, with only their placement moved into the entry room.
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::tutorial_vitals_fixture::publish_native_activation;
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, ChannelId, CharacterId, GameSessionId,
    GameSessionState, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ConnectionIdentifiers, IDLE_LIVENESS, admit_frame,
    serve_admitted,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_dev_client::{
    client_runtime::npc_shop as runtime,
    native_session::{Admission, Session},
};
use oteryn_protocol_oteryn::{self as protocol, CommandStatus};
use protocol::item_view::{CAPABILITY_ITEM_VIEW_MOVE_V1, CharacterInventory};
use protocol::logout::{self, LogoutResult};
use protocol::npc_service::{self as npc, NpcConversation, NpcIntentDisposition, NpcTradeSide};
use protocol::npc_shop::{self as shop, NpcShopAction};
use protocol::world_spatial_entities::{CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityKind, EntityRef};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::DuplexStream;
use tokio::time::Instant;

#[path = "e01_shop_bank_relog/wire.rs"]
mod wire;

const SAM: &str = "oteryn:npc.sam";
const PAULIE: &str = "oteryn:npc.paulie";
const BACKPACK: &str = "oteryn:item.tibia.i2854";
const GOLD: &str = "oteryn:item.tibia.i3031";
const SEED_GOLD: u32 = 100;
// Crystal 201189f8, data-global/npc/sam.lua:180. A non-stackable dagger.
const DAGGER: &str = "oteryn:item.tibia.i3267";
const BUY_PRICE: u32 = 5;
const SELL_PRICE: u32 = 2;

#[test]
fn e01_npc_shop_and_bank_persist_after_fresh_login() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("e01-shop-bank", || {
        let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
            return Ok(());
        };
        let runtime = crate::bestiary_postgres_harness::runtime()?;
        let h = runtime.block_on(Harness::create_newhaven(admin, "e01_shop_bank"))?;
        eprintln!("POSTGRES_STARTED E01 shop and bank");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            runtime.block_on(journey(&h))
        }));
        let cleanup = runtime.block_on(h.cleanup());
        match result {
            Ok(result) => {
                result?;
                cleanup?;
                eprintln!("POSTGRES_COMPLETED E01 shop and bank");
                Ok(())
            }
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

async fn journey(h: &Harness) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    publish_native_activation(h, &pin).await?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let item_ref = |key: &str| index.definition_ref("Item", key, index.revision(key)?);
    let gold_ref = item_ref(GOLD).ok_or("gold definition")?;
    let gold = gold_ref.get();
    let item = item_ref(DAGGER).ok_or("dagger definition")?.get();
    let item_revision = index.revision(DAGGER).ok_or("dagger revision")?;
    let dagger = native
        .item_policy(DAGGER, item_revision)
        .ok_or("dagger policy")?;
    let look = oteryn_gameplay_items::look::item_text(
        &dagger.record().semantics,
        std::num::NonZeroU32::MIN,
        1,
    )
    .ok_or("dagger description")?;

    // NPC service and shop are offered only to sessions in a bundle World.
    // Use the existing bounded terrain fixture and the production bundle loader.
    let (bytes, bundle) = crate::map::boot::tests::bundle_with_item_ids(
        (
            BACKPACK,
            item_ref(BACKPACK).ok_or("backpack definition")?.get() - 1,
        ),
        (GOLD, gold - 1),
    );
    let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
    let start = crate::map::overlay::TilePos {
        x: 2,
        y: 0,
        floor: -7,
    };
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle,
            start,
        },
        world,
        ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            let reference = item_ref(key)?;
            let policy = native.item_policy(key, index.revision(key)?)?.record();
            Some(crate::map::facts::ItemDefinition {
                reference,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: key == GOLD,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.0,
                y: start.1,
                floor: start.2,
            },
        )
        .ok_or("bundle combat room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        start,
    );
    let deps =
        Dependencies::with_content_and_capacity(channel_pin, room, native.spell_book().clone(), 4)?;
    let source = RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &source.evidence;
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
    owner.active_generation = Some(active);
    let quest_state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(quest_state.catalogue().clone()));
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;

    let catalogue = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    let book = NpcTalkBook::from_model_with_native_quests(&model, &[SAM]);
    let offers: Vec<_> = oteryn_gameplay_npc::npc_command::projected(
        book.get(SAM).ok_or("Sam's authored service")?.offers(),
        index,
    )
    .map(|(row, _)| {
        (
            row.item_definition_ref,
            row.side as u32,
            row.count,
            row.unit_price,
        )
    })
    .collect();
    let oracle = serde_json::json!({
        "gold": gold, "item": item, "catalogue_revision": book.catalogue_revision(),
        "offers": offers, "look": look,
    });
    owner.states.chat.install_npc_talk(Arc::new(book));

    seed_recipient(h).await?;
    publish_runtime_readiness(h).await?;
    let ((admitted, original), cash) = connect(
        &owner,
        91,
        Some((h, index.revision(GOLD).ok_or("gold revision")?)),
        async |session| {
            let mut client = Client::new(session);
            let sam = client.npc("Sam")?;
            let paulie = client.npc("Paulie")?;
            assert_eq!(units(client.bag()?, gold), SEED_GOLD);
            let cash = shop_journey(&mut client, sam, gold, item).await?;
            assert_eq!(client.conversation(sam, "bye").await?.open, None);
            bank_journey(&mut client, paulie, gold, item, cash).await?;
            client.logout().await?;
            Ok(cash - 5)
        },
    )
    .await?;

    let store = FreshAdmissionStore::from_root(h.root.clone());
    assert_eq!(
        store
            .current_session(admitted.game_session_id)
            .await?
            .session_state(),
        GameSessionState::Terminal
    );
    let ((fresh, relog), ()) = connect(&owner, 92, None, async |session| {
        let mut client = Client::new(session);
        let paulie = client.npc("Paulie")?;
        assert_eq!(
            units(client.bag()?, item),
            1,
            "bought item in fresh inventory snapshot"
        );
        assert_eq!(
            units(client.bag()?, gold),
            cash,
            "carried gold in fresh inventory snapshot"
        );
        client.greet(paulie).await?;
        client
            .line(paulie, "balance", "Your account balance is 2 gold.")
            .await?;
        client.logout().await
    })
    .await?;
    assert_ne!(fresh.game_session_id, admitted.game_session_id);
    assert!(
        fresh
            .item_fence
            .ok_or("fresh lease")?
            .character_lease_generation
            > admitted
                .item_fence
                .ok_or("original lease")?
                .character_lease_generation
    );

    let trades: Vec<(i16, i64)> = sqlx::query_as(
        "SELECT side,quantity FROM game_npc_trades WHERE game_session_id=encode($1,'hex')::uuid
         AND npc_key=$2 ORDER BY command_id LIMIT 7",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(SAM)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(trades, [(1, 1), (1, 1), (1, 1), (2, 1), (2, 2), (1, 1)]);
    let ledger: Vec<(i16, i64, i64, i64)> = sqlx::query_as(
        "SELECT kind,amount,balance_before,balance_after FROM game_account_bank_entries
         WHERE acting_character_id=encode($1,'hex')::uuid ORDER BY kind LIMIT 5",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        ledger,
        [(1, 10, 0, 10), (2, 5, 10, 5), (3, 3, 5, 2), (4, 3, 0, 3)]
    );
    let received: i64 = sqlx::query_scalar(
        "SELECT b.balance FROM game_account_bank_balances b
         JOIN game_character_roots r USING(account_id,world_id)
         WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(id(61).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(received, 3);
    wire::publish(&original, &relog, &oracle)
}

// The recipient only needs an independent account and a live name in this World.
async fn seed_recipient(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
        .bind(id(60).as_slice())
        .execute(&mut *tx)
        .await?;
    let inserted = sqlx::query(
        "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
             character_revision,profile_revision,ruleset_revision,content_revision,
             starter_template_revision,name,sex)
         SELECT encode($2,'hex')::uuid,encode($3,'hex')::uuid,world_id,1,1,profile_revision,
             ruleset_revision,content_revision,starter_template_revision,'Bank Friend',sex
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(id(61).as_slice())
    .bind(id(60).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(inserted.rows_affected(), 1);
    tx.commit().await?;
    // Paulie's bank serves only characters that have left the starter island.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for character in [41, 61] {
        sqlx::query(
            "INSERT INTO game_character_home_towns(character_id,town_id)
             VALUES(encode($1,'hex')::uuid,34)",
        )
        .bind(id(character).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn publish_runtime_readiness(h: &Harness) -> TestResult {
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut source = super::fresh_fixture::fresh::Source::new(now)?;
    source
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    Ok(())
}

async fn place_npcs(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let position = runtime
        .read_actor_position(admitted.runtime_actor.ok_or("entry actor")?)
        .map_err(debug)?
        .position();
    let placements = [PAULIE, SAM]
        .into_iter()
        .zip([-1, 1])
        .map(|(key, offset)| {
            Ok(NpcPlacements {
                key: key.into(),
                placements: vec![NpcPlacement {
                    x: u16::try_from(position.x + offset)?,
                    y: u16::try_from(position.y)?,
                    floor: -i8::try_from(position.floor)?,
                    direction: MovementFacing::West,
                }],
            })
        })
        .collect::<TestResult<_>>()?;
    let book = owner.states.chat.npc_talk().ok_or("NPC talk catalogue")?;
    runtime
        .place_npcs(
            &NpcPlacementTable { npcs: placements },
            |key| book.get(key).is_some(),
            true,
        )
        .map_err(debug)?;
    Ok(())
}

async fn seed_gold(h: &Harness, revision: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
            definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,$5,1,encode($6,'hex')::uuid)",
    ).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(GOLD).bind(revision)
        .bind(i64::from(SEED_GOLD)).bind(id(71).as_slice()).execute(&mut *tx).await?;
    let placed = sqlx::query(
        "INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,
             parent_item_instance_id,placement_ordinal,placed_transaction_id)
         SELECT encode($2,'hex')::uuid,s.world_id,s.character_id,s.item_instance_id,
             coalesce((SELECT max(e.placement_ordinal) FROM game_item_container_entries e
                       WHERE e.parent_item_instance_id=s.item_instance_id),0)+1,encode($3,'hex')::uuid
         FROM game_item_container_slots s WHERE s.character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(71).as_slice()).execute(&mut *tx).await?;
    assert_eq!(
        placed.rows_affected(),
        1,
        "production first entry installed a backpack"
    );
    tx.commit().await?;
    Ok(())
}

async fn shop_journey(
    client: &mut Client,
    sam: EntityRef,
    gold: u32,
    item: u32,
) -> TestResult<u32> {
    client.greet(sam).await?;
    client.talk(sam, "trade").await?;
    let delta = client
        .session
        .read_gated_delta(
            npc::STATE_DOMAIN_NPC_TRADE_WINDOW,
            npc::DELTA_TYPE_NPC_TRADE_WINDOW_V1,
        )
        .await?;
    let window = npc::decode_npc_trade_window(&delta.payload).map_err(debug)?;
    assert_eq!(units(client.bag()?, item), 0);
    let (actor, revision) = window.open.ok_or("Sam's trade window")?;
    assert_eq!(actor, sam);
    let quote = |side, price| {
        window
            .offers
            .iter()
            .position(|offer| {
                offer.side == side
                    && offer.count == 1
                    && offer.item_definition_ref == item
                    && offer.unit_price == price
            })
            .ok_or("Sam's donor quote absent")
    };
    let buy_idx = quote(NpcTradeSide::Buy, BUY_PRICE)?;
    let sell_idx = quote(NpcTradeSide::Sell, SELL_PRICE)?;
    let first = npc::NpcTradeIntent {
        npc_actor: sam,
        catalogue_revision: revision,
        offer_index: u32::try_from(buy_idx)?,
        side: NpcTradeSide::Buy,
        quantity: 1,
        expected_unit_price: BUY_PRICE,
    };
    let sale = npc::NpcTradeIntent {
        offer_index: u32::try_from(sell_idx)?,
        side: NpcTradeSide::Sell,
        quantity: 1,
        expected_unit_price: SELL_PRICE,
        ..first
    };
    let look = client.shop(first, NpcShopAction::Look).await?;
    assert!(
        !look.look_text.is_empty(),
        "Sam gave a description for his quote"
    );
    // Sam's weapons are non-stackable and sold one unit per ordinary trade.
    let mut cash = SEED_GOLD;
    for count in 1..=3 {
        client.trade(first).await?;
        cash -= BUY_PRICE;
        client.expect_bag(gold, cash, item, count).await?;
    }
    client.trade(sale).await?;
    cash += SELL_PRICE;
    client.expect_bag(gold, cash, item, 2).await?;
    let result = client.shop(sale, NpcShopAction::SellAll).await?;
    assert_eq!(
        (result.sold_units, result.total_gold_units),
        (2, 2 * u64::from(SELL_PRICE))
    );
    cash += 2 * SELL_PRICE;
    client.expect_bag(gold, cash, item, 0).await?;
    // Buy one more so the fresh snapshot has a surviving purchase to verify.
    client.trade(first).await?;
    cash -= BUY_PRICE;
    client.expect_bag(gold, cash, item, 1).await?;
    Ok(cash)
}

async fn bank_journey(
    client: &mut Client,
    paulie: EntityRef,
    gold: u32,
    item: u32,
    cash: u32,
) -> TestResult {
    client.greet(paulie).await?;
    client
        .line(paulie, "balance", "Your account balance is 0 gold.")
        .await?;
    client
        .line(paulie, "deposit 10 gold", "Do you want to deposit 10 gold?")
        .await?;
    client
        .line(paulie, "yes", "You have deposited 10 gold.")
        .await?;
    client.expect_bag(gold, cash - 10, item, 1).await?;
    client
        .line(paulie, "withdraw 5 gold", "Do you want to withdraw 5 gold?")
        .await?;
    client
        .line(paulie, "yes", "You have withdrawn 5 gold.")
        .await?;
    client.expect_bag(gold, cash - 5, item, 1).await?;
    client
        .line(
            paulie,
            "transfer 3 gold to Bank Friend",
            "Do you want to transfer 3 gold to Bank Friend?",
        )
        .await?;
    client
        .line(
            paulie,
            "yes",
            "Very well. You have transferred 3 gold to Bank Friend.",
        )
        .await?;
    client
        .line(paulie, "balance", "Your account balance is 2 gold.")
        .await?;
    Ok(())
}

struct Identifiers(u8);

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

async fn connect<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    nonce: u8,
    setup: Option<(&Harness, &str)>,
    drive: impl AsyncFnOnce(Session<DuplexStream>) -> TestResult<T>,
) -> TestResult<((AdmittedSession, Vec<u8>), T)> {
    let capabilities = [
        npc::CAPABILITY_NPC_SERVICE_V1,
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        logout::CAPABILITY_LOGOUT_V1,
        shop::CAPABILITY_NPC_SHOP_V1,
        protocol::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    ];
    let token = RecoverySource::fresh_token(nonce)?;
    let (server, stream) = tokio::io::duplex(1 << 20);
    let mut server = wire::Server::new(server);
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        let admitted = admit_frame(&mut server, &bootstrap, owner, &Identifiers(nonce))
            .await
            .map_err(|err| format!("fresh admission {nonce}: {err:?}"))?;
        if let Some((h, gold_revision)) = setup {
            place_npcs(owner, admitted).await?;
            // Production first entry granted the backpack. Seed only the test purse.
            seed_gold(h, gold_revision).await?;
        }
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        if !matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)) {
            return Err(format!("session {nonce} ended: {end:?}").into());
        }
        Ok((admitted, server.bytes))
    };
    let driving = async {
        let session = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(41)).map_err(debug)?,
                admission_material: token.as_bytes(),
                client_build_id: "e01-shop-bank",
                supported_capabilities: &capabilities,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        assert_eq!(session.selected_capabilities(), capabilities);
        assert_eq!(
            session.join_snapshot().game_session_id,
            GameSessionId::decode(&id(nonce)).map_err(debug)?
        );
        drive(session).await
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await?
}

struct Client {
    session: Session<DuplexStream>,
    talk_acks: VecDeque<Instant>,
}

impl Client {
    fn new(session: Session<DuplexStream>) -> Self {
        Self {
            session,
            talk_acks: VecDeque::new(),
        }
    }

    fn bag(&self) -> TestResult<&CharacterInventory> {
        self.session
            .inventory()
            .ok_or_else(|| "client inventory absent".into())
    }

    fn npc(&self, name: &str) -> TestResult<EntityRef> {
        let mut matches = self
            .session
            .world_entities()
            .ok_or("client entity snapshot")?
            .iter()
            .filter(|entity| {
                entity.kind == EntityKind::Npc
                    && entity
                        .display_name
                        .as_ref()
                        .is_some_and(|n| n.as_str().is_ok_and(|n| n == name))
            });
        let actor = matches
            .next()
            .ok_or_else(|| format!("{name} absent from the client snapshot"))?;
        assert!(matches.next().is_none(), "expected a unique {name}");
        Ok(actor.entity)
    }

    async fn talk(&mut self, actor: EntityRef, text: &str) -> TestResult {
        if self.talk_acks.len() == npc::MAX_TALK_INTENTS_PER_SECOND as usize
            && let Some(oldest) = self.talk_acks.pop_front()
        {
            // The acknowledged request reached the server before this timestamp.
            let window =
                Duration::from_micros(oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS);
            tokio::time::sleep_until(oldest + window).await;
        }
        let disposition = runtime::talk(
            &mut self.session,
            &npc::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        assert_eq!(disposition, NpcIntentDisposition::Ok, "talk {text}");
        self.talk_acks.push_back(Instant::now());
        Ok(())
    }

    async fn conversation(&mut self, actor: EntityRef, text: &str) -> TestResult<NpcConversation> {
        self.talk(actor, text).await?;
        let delta = self
            .session
            .read_gated_delta(
                npc::STATE_DOMAIN_NPC_CONVERSATION,
                npc::DELTA_TYPE_NPC_CONVERSATION_V1,
            )
            .await?;
        npc::decode_npc_conversation(&delta.payload)
            .map_err(|e| format!("talk {text}: {e:?}").into())
    }

    async fn greet(&mut self, actor: EntityRef) -> TestResult {
        let greeting = self.conversation(actor, "hi").await?;
        assert_eq!(
            greeting.open,
            Some((actor, npc::NpcConversationState::Open)),
            "{greeting:?}"
        );
        assert!(!greeting.lines.is_empty(), "NPC gave a greeting");
        Ok(())
    }

    async fn line(&mut self, actor: EntityRef, text: &str, expected: &str) -> TestResult {
        let reply = self.conversation(actor, text).await?;
        assert_eq!(
            reply.open.map(|(npc, _)| npc),
            Some(actor),
            "bank talk {text}"
        );
        assert_eq!(reply.lines, [expected], "bank talk {text}");
        Ok(())
    }

    async fn trade(&mut self, intent: npc::NpcTradeIntent) -> TestResult {
        let disposition = runtime::trade(&mut self.session, &intent).await?;
        assert_eq!(
            disposition,
            NpcIntentDisposition::Ok,
            "shop {:?} {}",
            intent.side,
            intent.quantity
        );
        Ok(())
    }

    async fn shop(
        &mut self,
        quote: npc::NpcTradeIntent,
        action: NpcShopAction,
    ) -> TestResult<shop::NpcShopResult> {
        let reply = runtime::send(
            &mut self.session,
            &runtime::NpcShopCommand(shop::NpcShopIntent {
                npc_actor: quote.npc_actor,
                catalogue_revision: quote.catalogue_revision,
                offer_index: quote.offer_index,
                side: quote.side,
                action,
                expected_unit_price: quote.expected_unit_price,
            }),
        )
        .await?;
        assert_eq!(reply.status, CommandStatus::Accepted, "shop {action:?}");
        let result = reply.result.ok_or("typed shop result")?;
        assert_eq!(
            result.disposition,
            NpcIntentDisposition::Ok,
            "shop {action:?}"
        );
        Ok(result)
    }

    async fn expect_bag(&mut self, gold: u32, cash: u32, item: u32, count: u32) -> TestResult {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let bag = self.bag()?;
            let actual = (units(bag, gold), units(bag, item));
            if actual == (cash, count) {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(
                    format!("inventory expected {:?}, got {actual:?}", (cash, count)).into(),
                );
            }
            self.session.wait_for_events(remaining).await?;
        }
    }

    async fn logout(&mut self) -> TestResult {
        let reply = self.session.logout().await?;
        assert_eq!(
            (reply.status, reply.result),
            (CommandStatus::Accepted, Some(LogoutResult::Accepted))
        );
        Ok(())
    }
}

fn units(bag: &CharacterInventory, item: u32) -> u32 {
    bag.entries
        .iter()
        .filter(|entry| entry.item_definition_ref.get() == item)
        .map(|entry| entry.count.get())
        .sum()
}
