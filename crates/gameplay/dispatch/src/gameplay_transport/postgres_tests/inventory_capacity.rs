//! INVCAP-1: the real connection sends the own character's capacity, read through the
//! session's item fence with the move capacity rules, and the client panel shows Tibia's Cap.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, id, prepare_current_session};
use crate::durability::item_transfer::ItemWeightLookup;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt, FreshAdmissionAuthority,
};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, ComposedFreshAdmission, WorldSpatialObservation,
    item_view::InventoryItems, world_spatial::ChannelEntities,
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::{ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
    tcp_tls::{read_frame, write_frame},
};
use oteryn_dev_client::native_session as client;
use oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2;
use oteryn_protocol_oteryn::inventory_capacity::{CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity};
use oteryn_protocol_oteryn::{
    MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
};
use std::time::Duration;

fn select(capabilities: &[u32]) -> TestResult<SelectedCapabilities> {
    Ok(SelectedCapabilities::select(
        &[
            OfferedCapability {
                id: 4,
                requires: &[6],
            },
            OfferedCapability {
                id: 6,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
                requires: &[6],
            },
            OfferedCapability {
                id: CAPABILITY_INVENTORY_CAPACITY_V1,
                requires: &[4, 6],
            },
        ],
        capabilities,
    )
    .ok_or("capacity capability selection")?)
}

#[test]
fn inventory_capacity_real_connection_postgres() -> TestResult {
    capacity_scenario(false)
}

#[test]
fn initial_capacity_survives_fence_lock_contention_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    capacity_scenario(true)
}

fn capacity_scenario(contended: bool) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "inventory_capacity", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = super::death_ml_loss_composed::production_generation_with_pin(
            world,
            "content-1",
        )?;
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.controller.as_mut().ok_or("controller")?.transport =
            current.current_transport().ok_or("transport")?;
        super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3031", 50)]).await?;
        // Without capability 508 the owner reads nothing.
        admitted.continuity.selected_capabilities = select(&[6])?;
        assert_eq!(owner.observe_inventory_capacity(admitted).await, None);
        admitted.continuity.selected_capabilities = select(&[4, 6, 508])?;
        let expected = owner
            .observe_inventory_capacity(admitted)
            .await
            .ok_or("fenced capacity read")?;
        if contended {
            admitted.continuity.selected_capabilities = select(&[
                4,
                6,
                CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
                CAPABILITY_INVENTORY_CAPACITY_V1,
            ])?;
            assert!(owner.states.chat.speaker_name(admitted.game_session_id).is_none());
            let contended_authority = ContendedCapacity {
                owner: &owner,
                h: &h,
                visibility: true.into(),
                capacity: true.into(),
            };
            let result =
                real_connection(&contended_authority, admitted, expected, COMMAND_HOLDER_WINDOW)
                    .await;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return result;
        }
        // The same derivation the item-move owner checks: capacity and the carried tree.
        let fence = admitted.item_fence.ok_or("item fence")?;
        let native = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native gameplay")?;
        let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
            .with_wheel(owner.premium_coordinator);
        let probe = ObservationLockProbe {
            weights: &weights,
            options: h.pool.connect_options().as_ref().clone(),
            root: Default::default(),
            carried: Default::default(),
        };
        let (capacity, carried) = h
            .root
            .read_inventory_capacity(
                &authority,
                &h.node,
                fence,
                None,
                &probe,
            )
            .await
            .map_err(debug)?
            .ok_or("durable capacity")?;
        assert_eq!(probe.root.get(), Some(&Ok(())), "observation locked the root");
        assert_eq!(
            probe.carried.get(),
            Some(&Ok(())),
            "observation locked carried items"
        );
        assert!(carried > 0, "the lock probe must read actual carried items");
        // Global 15.12: a gold coin weighs 0.01 oz, so 50 coins add exactly 0.50 oz.
        let backpack = h
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        let backpack_weight =
            u64::from(weights.weight_of(&backpack.backpack.definition).map_err(debug)?);
        assert_eq!(carried - backpack_weight, 50, "50 gold coins weigh 0.50 oz");
        assert!(capacity > 0);
        assert_eq!(
            Some(expected),
            InventoryCapacity::from_carried(capacity, carried)
        );
        // Exercise the snapshot's database fence, beyond the connection's early check.
        let mut outdated = fence;
        outdated.connection_generation = crate::foundation::ConnectionGeneration::new(
            fence.connection_generation.get() + 1,
        ).map_err(debug)?;
        assert_eq!(
            h.root.read_inventory_capacity(&authority, &h.node, outdated, None, &weights)
                .await.map_err(debug)?,
            None
        );
        // A stale item fence (another connection generation) reads nothing.
        let mut stale = admitted;
        stale.continuity.connection_generation += 1;
        assert_eq!(owner.observe_inventory_capacity(stale).await, None);
        // The snapshot starts before control is lost; stop it inside the real
        // carried-weight query to exercise the post-read authority check.
        let mut blocker = h.pool.begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker).await?;
        sqlx::query("LOCK TABLE game_item_instances IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker).await?;
        let invalidate = async {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity \
                         WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                    )
                    .bind(blocker_pid)
                    .fetch_one(&h.pool).await?;
                    if waiting {
                        break Ok::<_, sqlx::Error>(());
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }).await??;
            let clocks_available = owner.states.timed_items.imbuement_clocks_available();
            deps.runtime.lock().await.record_control_loss(
                deps.actor,
                admitted.game_session_id,
                crate::foundation::ControlLossMark { epoch: 1, grace_deadline: 100 },
            ).map_err(debug)?;
            blocker.rollback().await?;
            Ok::<_, Box<dyn std::error::Error>>(clocks_available)
        };
        let (stale, clocks_available) = tokio::join!(
            owner.observe_inventory_capacity(admitted),
            invalidate,
        );
        assert_eq!(stale, None, "a snapshot taken before control loss cannot be published");
        assert!(clocks_available?, "a blocked read held the channel imbuement clocks");
        deps.runtime.lock().await.restore_control(deps.actor, admitted.game_session_id, 1)
            .map_err(debug)?;
        real_connection(&owner, admitted, expected, Duration::from_secs(30)).await?;
        // The index-bounded observation still rejects a scope whose row a newer receipt
        // supersedes (a successor's row lost, or a rolled-back row).
        let fact = h.node.fact();
        let node_id = *fact.node_id().as_bytes();
        let scope_key: Vec<u8> = sqlx::query_scalar(
            "SELECT scope_key FROM game_runtime_scope_assignments \
             WHERE holder_node_id = encode($1,'hex')::uuid AND state = 1 ORDER BY scope_key LIMIT 1",
        )
        .bind(node_id.as_slice())
        .fetch_one(&h.pool)
        .await?;
        let observation_valid = "SELECT game_runtime_scope_assignment_observation_valid($1)";
        let mut tx = h.pool.begin().await?;
        assert!(
            sqlx::query_scalar::<_, bool>(observation_valid)
                .bind(&scope_key)
                .fetch_one(&mut *tx)
                .await?,
            "the current scope observes as valid"
        );
        sqlx::query(
            "UPDATE game_runtime_scope_assignment_writer \
             SET source_revision_high_water = source_revision_high_water + 1 WHERE writer_id = 1",
        )
        .execute(&mut *tx)
        .await?;
        // Retain the granted command's kind and actor: the scope-grant trigger decodes
        // these fields even for this synthetic successor used to model a lost scope row.
        sqlx::query(
            "INSERT INTO game_runtime_scope_assignment_receipts (operation_key, command, scope_key, \
             ownership_generation, state, holder_node_id, holder_registration_revision, \
             source_revision, decision_identity, decided_at) \
             SELECT sha256(a.operation_key), r.command, a.scope_key, a.ownership_generation + 1, \
             a.state, a.holder_node_id, a.holder_registration_revision, \
             w.source_revision_high_water, 'invcap-superseded-assignment', a.decided_at \
             FROM game_runtime_scope_assignments a \
             JOIN game_runtime_scope_assignment_receipts r ON r.operation_key = a.operation_key, \
             game_runtime_scope_assignment_writer w \
             WHERE a.scope_key = $1 AND w.writer_id = 1",
        )
        .bind(&scope_key)
        .execute(&mut *tx)
        .await?;
        assert!(
            !sqlx::query_scalar::<_, bool>(observation_valid)
                .bind(&scope_key)
                .fetch_one(&mut *tx)
                .await?,
            "a superseded assignment row must not observe as valid"
        );
        tx.rollback().await?;
        // An ended (revoked) registration of the proven node reads nothing.
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT game_node_end_registration(encode($1,'hex')::uuid, \
                 $2::text::numeric(20,0), 2::smallint, NULL)",
            )
            .bind(node_id.as_slice())
            .bind(fact.registration_revision().to_string())
            .fetch_one(&h.pool)
            .await?
        );
        assert_eq!(
            h.root
                .read_inventory_capacity(&authority, &h.node, fence, None, &weights)
                .await
                .map_err(debug)?,
            None,
            "an ended registration must not observe as current"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

// A second connection probes while the production observer's transaction is active. The
// lookup still delegates to the admitted content; no production test hook or guessed sleep.
struct ObservationLockProbe<'a> {
    weights: &'a dyn crate::durability::item_transfer::ItemWeightLookup,
    options: sqlx::postgres::PgConnectOptions,
    root: std::sync::OnceLock<Result<(), String>>,
    carried: std::sync::OnceLock<Result<(), String>>,
}

impl ObservationLockProbe<'_> {
    fn probe(&self) -> Result<(), String> {
        let options = self.options.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(async {
                use sqlx::Connection;
                let mut connection = sqlx::PgConnection::connect_with(&options).await?;
                let mut tx = connection.begin().await?;
                for (sql, required) in [
                    ("SELECT 1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE NOWAIT", true),
                    ("SELECT 1 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE NOWAIT", true),
                    ("SELECT 1 FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE NOWAIT", false),
                ] {
                    let rows = sqlx::query(sql)
                        .bind(id(41).as_slice())
                        .fetch_all(&mut *tx)
                        .await?;
                    // An unassigned vocation legitimately has no build row.
                    if required {
                        assert!(!rows.is_empty(), "lock probe needs the fixture row");
                    }
                }
                sqlx::query("SELECT 1 FROM game_item_instances WHERE world_id=encode($1,'hex')::uuid FOR UPDATE NOWAIT")
                    .bind(id(42).as_slice()).fetch_all(&mut *tx).await?;
                tx.rollback().await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .map_err(|error| error.to_string())
        })
        .join()
        .map_err(|_| "capacity lock probe thread panicked".to_owned())?
    }
}

impl crate::durability::item_transfer::ItemWeightLookup for ObservationLockProbe<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.weights.generation_digest()
    }

    fn wheel_premium_current(&self, account: [u8; 16]) -> bool {
        self.root.get_or_init(|| self.probe());
        self.weights.wheel_premium_current(account)
    }

    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        self.carried.get_or_init(|| self.probe());
        self.weights.weight_of(definition)
    }
}

// The admission and lease are the fixture's committed facts; the serve loop, the sidecar
// delta, the client session decoder and the client panel reducer are production code.
async fn real_connection(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    expected: InventoryCapacity,
    capacity_deadline: Duration,
) -> TestResult {
    let (mut server, stream) = tokio::io::duplex(256 * 1024);
    let serving = async {
        let bytes = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bytes).map_err(debug)?.message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let mut session = client::Session::admit(
            stream,
            client::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: b"committed fixture admission",
                client_build_id: "inventory-capacity-e2e",
                supported_capabilities: client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        let received = tokio::time::timeout(capacity_deadline, async {
            loop {
                let pushed = session.take_events().into_iter().find_map(|event| match event {
                    client::SessionEvent::InventoryCapacity(delta) => Some(delta.value),
                    _ => None,
                });
                if let Some(capacity) = pushed {
                    break Ok::<_, Box<dyn std::error::Error>>(capacity);
                }
                session.service_liveness(Duration::from_millis(20)).await?;
            }
        })
        .await??;
        assert_eq!(received, expected);
        let mut panel = oteryn_client_ui::inventory::InventoryPanel::default();
        oteryn_client_ui::inventory_capacity::apply(&mut panel, received);
        assert_eq!(
            oteryn_client_ui::inventory_capacity::cap_text(&panel),
            Some(format!("Cap: {}", expected.free / 100))
        );
        // An unchanged capacity is not sent again.
        session.service_liveness(Duration::from_millis(500)).await?;
        assert!(!session.take_events().iter().any(|event| matches!(
            event,
            client::SessionEvent::InventoryCapacity(_)
        )));
        drop(session);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await
    .map_err(|_| "inventory capacity real connection timed out")??;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenControlLost(_)
        ),
        "{end:?}"
    );
    Ok(())
}

struct ContendedCapacity<'a, 'r, 'c, 's> {
    owner: &'a ComposedFreshAdmission<'r, 'c, 's>,
    h: &'a Harness,
    visibility: std::cell::Cell<bool>,
    capacity: std::cell::Cell<bool>,
}

impl ContendedCapacity<'_, '_, '_, '_> {
    async fn contend<T>(&self, read: impl std::future::Future<Output = T>) -> TestResult<T> {
        let mut blocker = self.h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_character_recovery_admissions IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        assert!(self.h.root.is_ready());
        let returned = self.h.root.holder_return_notification();
        // Only the tested observation can check out the holder here. Release the
        // relation once its first pass has hit the 1 ms timeout and returned. Only the
        // periodic budget carries that timeout; a foreground pass waits to its deadline.
        let read = self.h.root.with_periodic_lock_budget(read);
        let (value, released) = tokio::time::timeout(COMMAND_HOLDER_WINDOW, async {
            tokio::join!(biased; read, async {
                returned.await;
                blocker.rollback().await
            })
        })
        .await?;
        released?;
        Ok(value)
    }
}

impl FreshAdmissionAuthority for ContendedCapacity<'_, '_, '_, '_> {
    async fn admit(&self, _: FreshAdmissionAttempt<'_>) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<InventoryItems> {
        self.owner.observe_character_inventory(actor, session).await
    }

    async fn observe_projected_entities(
        &self,
        actor: ExactActorRef,
        selected: SelectedCapabilities,
    ) -> Result<ChannelEntities, AdmissionRefusal> {
        let read = self.owner.observe_projected_entities(actor, selected);
        if self.visibility.replace(false) {
            return self.contend(read).await.map_err(|error| {
                eprintln!("contended visibility fixture: {error}");
                AdmissionRefusal::Rejected
            })?;
        }
        read.await
    }

    async fn observe_inventory_capacity(
        &self,
        admitted: AdmittedSession,
    ) -> Option<InventoryCapacity> {
        let read = self.owner.observe_inventory_capacity(admitted);
        if self.capacity.replace(false) {
            return self
                .contend(read)
                .await
                .map_err(|error| {
                    eprintln!("contended capacity fixture: {error}");
                })
                .ok()?;
        }
        read.await
    }
}
