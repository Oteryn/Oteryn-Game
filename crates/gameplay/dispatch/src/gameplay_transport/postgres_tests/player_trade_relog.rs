//! E04: inspect and exchange actual starter items, then join again as both characters.
use super::{
    Dependencies, TestResult, fixture::Harness, full_world_support::relogin_into,
    prepare_current_session,
};
use crate::bestiary_postgres_harness::{
    CHANNEL, WORLD, configured_admin, context, debug, id, runtime,
};
use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
use crate::durability::character_progression::{
    CurrentCharacterGameplayFence, ProgressionInitializationRequest,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::starter_grant::{StarterGrantOutcome, StartingLoadout};
use crate::foundation::{ChannelId, ChannelRuntimeV1, GameSessionId, WorldId};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, SeamRooms,
    capabilities::SelectedCapabilities,
    composed_test_owner::ComposedTestOwner,
    connection::{
        AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    item_ref_admission::NativeItemWeights,
    tcp_tls::{read_frame, write_frame},
};
use crate::world_party_runtime_postgres_cases::committed_fresh_player_with_operation;
use e04::{Inventory, Recording, Transcript};
use oteryn_dev_client::native_session as client;
use oteryn_protocol_oteryn::{
    MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
};
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use std::time::Duration;
use tokio::{io::DuplexStream, sync::Mutex};

type Current =
    crate::foundation::GameSessionAuthoritySnapshot<crate::foundation::AuthenticatedTransportRefV1>;
type Client = client::Session<Recording<DuplexStream>>;

const FIRST_ACCOUNT: u8 = 40;
const SECOND_ACCOUNT: u8 = 63;

#[test]
fn player_trade_e04_look_swap_and_both_fresh_inventories() -> TestResult {
    run(false)
}

#[test]
fn player_trade_e04_recorded_logout_race_and_fresh_custody() -> TestResult {
    run(true)
}

fn run(race: bool) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async move {
                    let h =
                        Harness::create_with_admission_seed(admin, "e04_trade_relog", false, false)
                            .await
                            .map_err(debug)?;
                    eprintln!("POSTGRES_DATABASE_STARTED e04_trade_relog");
                    let result = tokio::time::timeout(Duration::from_secs(120), journey(&h, race))
                        .await
                        .map_err(debug)
                        .and_then(|result| result.map_err(debug));
                    h.cleanup().await.map_err(debug)?;
                    result?;
                    eprintln!("POSTGRES_CASE_COMPLETED e04_trade_relog");
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "E04 PostgreSQL thread panicked")??;
    Ok(())
}

async fn journey(h: &Harness, race: bool) -> TestResult {
    // Both fixture grants must bind the same published Runtime/World policy.
    let first_request = prepare_current_session(h).await?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let first = store
        .current_session(GameSessionId::decode(&id(50)).map_err(debug)?)
        .await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let players = crate::world_party_runtime_postgres_cases::FreshPlayerOwners {
        root: h.root.clone(),
        recovery: &h.recovery,
        node: h.node.clone(),
    };
    let (second, second_op) =
        committed_fresh_player_with_operation(&players, 60, SECOND_ACCOUNT, 70, now).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        )?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let room = pin.qualified_room().clone();
    let (pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            h.node.fact().node_id(),
            h.node.fact().registration_revision(),
            1,
            1,
            "runtime-scope-assignment:1",
            5,
            pin.clone(),
        )
        .map_err(debug)?,
    );
    let mut owner = ComposedTestOwner {
        root: &h.root,
        character: &authority,
        holder: &h.node,
        evidence: &deps.evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], first.current_runtime_scope(), 1, "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, Some(active)),
        ).map_err(debug)?,
        runtime: &runtime,
        room: &deps.room,
        door: &deps.door,
        spells: &deps.spells,
        achievements: &deps.achievements,
        imported_charms: &deps.charms,
    }.build();
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        h,
        &pin,
        &pin,
        deps.room.movement_cells().scope().map_revision.as_str(),
    )
    .await?;
    let budget = AdmissionRetryBudget::for_root(&first.current_game_session_id(), &h.root);
    assert!(
        budget
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await
    );

    let refs = |id| {
        let key = format!("oteryn:item.tibia.i{id}");
        index
            .definition_ref("Item", &key, index.revision(&key)?)
            .map(std::num::NonZeroU32::get)
    };
    let rope = refs(3003).ok_or("authored rope ref")?;
    let mut carried = [rope, 0];
    let mut before = [Inventory::new(), Inventory::new()];
    for (side, (current, op)) in [(first, first_request.operation()), (second, &second_op)]
        .into_iter()
        .enumerate()
    {
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let context = context();
        h.root
            .initialize_character_progression(
                &authority,
                &h.node,
                CurrentCharacterGameplayFence {
                    character_id: fence.character_id,
                    game_session_id: fence.game_session_id,
                    connection_generation: fence.connection_generation,
                    character_lease_generation: fence.character_lease_generation,
                    runtime_scope: fence.runtime_scope,
                    scope_ownership_generation: fence.scope_ownership_generation,
                    expected_character_revision: crate::domain::CharacterRevision::new(1)
                        .map_err(debug)?,
                },
                ProgressionInitializationRequest {
                    context: context.clone(),
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                    policy: FiniteProgressionPolicy {
                        context,
                        policy_revision: "policy-1".into(),
                        reward_revision: "reward-1".into(),
                        death_policy_revision: "death-1".into(),
                        declared_difference_revision: "declaration-1".into(),
                        thresholds: [
                            LevelThreshold {
                                level: 1,
                                minimum_experience: ExactI64::new(0),
                            },
                            LevelThreshold {
                                level: 2,
                                minimum_experience: ExactI64::new(100),
                            },
                        ],
                        terminal_exclusive_experience: ExactI64::new(200),
                        death_loss_numerator: 1,
                        death_loss_denominator: 10,
                        death_loss_rounding: RoundingMode::Floor,
                    },
                },
            )
            .await
            .map_err(debug)?;
        let build = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await?;
        let loadout = StartingLoadout::resolve(build.vocation(), |id| {
            let key = format!("oteryn:item.tibia.i{id}");
            crate::gameplay_transport::item_look::typed_definition(
                index,
                index.definition_ref("Item", &key, index.revision(&key)?)?,
            )
        })
        .ok_or("authored starter loadout")?;
        let mut rows = vec![[10, refs(2854).ok_or("authored backpack ref")?, 1, 0]];
        // This room negotiates capability 4. Equipped slots are only on the
        // wire in a bundle World with capability 12, as in the node row.
        for (definition, count, _) in loadout.items.iter().filter(|(_, _, slot)| *slot == 0) {
            let reference = index
                .definition_ref("Item", &definition.production_key, &definition.revision_ref)
                .ok_or("starter definition ref")?
                .get();
            rows.push([0, reference, *count, 0]);
        }
        if side == 1 {
            carried[1] = [3457, 5710]
                .into_iter()
                .filter_map(refs)
                .find(|reference| rows.contains(&[0, *reference, 1, 0]))
                .ok_or("authored starter shovel")?;
        }
        rows.sort_unstable();
        before[side] = rows;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                active.identity().server_artifact_digest(),
                op,
            )
            .await
            .map_err(debug)?;
        let outcome = h
            .root
            .grant_starting_loadout(
                &authority,
                &h.node,
                &fence,
                &NativeItemWeights(native),
                &loadout,
            )
            .await?;
        assert!(
            matches!(outcome, StarterGrantOutcome::Minted(_)),
            "{outcome:?}"
        );
    }
    let first_admitted = place(&owner, first, FIRST_ACCOUNT).await?;
    let second_admitted = place(&owner, second, SECOND_ACCOUNT).await?;
    let transcripts: [Transcript; 4] = Default::default();
    let (serve_a, a) = connection(&owner, first_admitted, first, transcripts[0].clone());
    let (serve_b, b) = connection(&owner, second_admitted, second, transcripts[1].clone());
    let (end_a, end_b, (expected, receipts)) = tokio::try_join!(serve_a, serve_b, async {
        let mut a = a.await?;
        let mut b = b.await?;
        e04::trade(&mut a, &mut b, carried, &before, race).await
    })?;
    for end in [end_a, end_b] {
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end:?}"
        );
    }

    let [expected_a, expected_b] = expected;
    for (side, (previous, account, successor, expected)) in [
        (first, FIRST_ACCOUNT, 110, expected_a),
        (second, SECOND_ACCOUNT, 111, expected_b),
    ]
    .into_iter()
    .enumerate()
    {
        let character = *previous.commit().character_id().as_bytes();
        let (session, _) = relogin_into(h, character, id(account), id(successor), None)
            .await
            .map_err(|error| format!("E04 fresh admission for account {account}: {error}"))?;
        assert_ne!(session, previous.current_game_session_id());
        let current = store.current_session(session).await?;
        assert!(
            current.current_character_lease().generation()
                > previous.current_character_lease().generation()
        );
        let admitted = place(&owner, current, account).await?;
        let (serve, join) = connection(&owner, admitted, current, transcripts[side + 2].clone());
        tokio::try_join!(serve, async {
            let fresh = join.await?;
            assert_eq!(fresh.join_snapshot().game_session_id, session);
            e04::fresh(&fresh, previous.current_game_session_id(), &expected)?;
            Ok::<_, Box<dyn std::error::Error>>(())
        })?;
    }
    let commits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_trades")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        commits, receipts,
        "one durable receipt per completed reciprocal exchange"
    );
    if race && let Some(folder) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        e04::write_capture(
            std::path::Path::new(&folder),
            carried,
            &before,
            &transcripts,
        )?;
    }
    Ok(())
}

async fn place(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    current: Current,
    account: u8,
) -> TestResult<AdmittedSession> {
    let session = current.current_game_session_id();
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        actor
    };
    let mut admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            account_id: id(account),
            transport: current.current_transport().ok_or("current transport")?,
        }),
        item_fence: crate::gameplay_transport::item_fence_of(current),
        continuity: SessionContinuity::FRESH,
    };
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 21, 60])
            .ok_or("trade capability negotiation")?;
    assert!(admitted.continuity.selected_capabilities.contains(60));
    Ok(admitted)
}

// Account admission is already committed by the authority harness. From the join
// snapshot onwards the production serve loop and native client own every frame.
fn connection<'a>(
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    current: Current,
    transcript: Transcript,
) -> (
    impl Future<Output = TestResult<ConnectionEnd>> + 'a,
    impl Future<Output = TestResult<Client>>,
) {
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let serve = async move {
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
        Ok(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await)
    };
    let join = async move {
        Ok(Client::admit(
            Recording::new(stream, transcript),
            client::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: current.commit().character_id(),
                admission_material: b"committed fixture admission",
                client_build_id: "e04-trade-relog",
                supported_capabilities: client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?)
    };
    (serve, join)
}

// E04 originally shipped these helpers on the source branch alongside the case.
// Keep the commands, assertions and replay format together in the dispatch test.
mod e04 {
    use super::TestResult;
    // E04's client commands, used against both a live connection and its recorded wire.
    use oteryn_client_runtime::player_trade::{PlayerTradeCommand, PlayerTradeResponse, send};
    use oteryn_client_ui::player_trade::{PlayerTradePanel, apply_result};
    use oteryn_protocol_oteryn::{
        CommandStatus, GameSessionId,
        item_view::{CharacterInventory, ItemEntry},
        logout::LogoutResult,
        player_trade::{Intent, ResultCode, STATE_DOMAIN_PLAYER_TRADE, State},
        world_spatial_entities::EntityRef,
    };
    use oteryn_session::{Session, SessionStream};
    use std::time::Duration;
    use std::{
        io,
        path::Path,
        pin::Pin,
        sync::{Arc, Mutex},
        task::{Context, Poll},
    };
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    /// Wire slot (0 for a direct entry, 10 for the main backpack), definition, quantity, subtype.
    pub(super) type Inventory = Vec<[u32; 4]>;
    // Pinned rope i3003 semantics in content/items/definitions/items-17000-17499.json
    // and the near-look formatting in crates/gameplay/items/src/look.rs.
    const LOOK: &str = "You see rope.\nIt weighs 18.00 oz.";

    fn inventory<S: SessionStream>(client: &Session<S>) -> TestResult<Inventory> {
        fn row(slot: u32, item: &ItemEntry) -> [u32; 4] {
            [
                slot,
                item.item_definition_ref.get(),
                item.count.get(),
                item.sub_type,
            ]
        }
        let inventory: &CharacterInventory = client.inventory().ok_or("missing inventory")?;
        let mut rows = vec![row(
            10,
            inventory.main_backpack.as_ref().ok_or("missing backpack")?,
        )];
        rows.extend(inventory.entries.iter().map(|item| row(0, item)));
        rows.extend(
            inventory
                .equipment
                .iter()
                .map(|entry| row(entry.slot as u32, &entry.item)),
        );
        rows.sort_unstable();
        Ok(rows)
    }

    fn require(ok: bool, detail: impl std::fmt::Display) -> TestResult {
        if !ok {
            return Err(detail.to_string().into());
        }
        Ok(())
    }

    fn own<S: SessionStream>(client: &Session<S>) -> TestResult<EntityRef> {
        let entities = client.world_entities().ok_or("missing entities")?;
        Ok(entities
            .iter()
            .find(|entry| &entry.entity.identity == entities.own_identity())
            .ok_or("missing own actor")?
            .entity)
    }

    fn carried<S: SessionStream>(client: &Session<S>, item: u32) -> TestResult<ItemEntry> {
        client
            .inventory()
            .and_then(|inventory| {
                inventory.entries.iter().find(|entry| {
                    entry.item_definition_ref.get() == item
                        && entry.count.get() == 1
                        && entry.sub_type == 0
                })
            })
            .copied()
            .ok_or_else(|| format!("missing single carried item {item}").into())
    }

    async fn command<S: SessionStream>(
        client: &mut Session<S>,
        intent: Intent,
    ) -> TestResult<PlayerTradeResponse> {
        let command = PlayerTradeCommand::new(intent).ok_or("trade intent")?;
        Ok(send(client, &command).await?)
    }

    fn applied(
        reply: &PlayerTradeResponse,
        expected: ResultCode,
        phase: u8,
        reason: u8,
    ) -> TestResult {
        require(
            reply.status == CommandStatus::Accepted && reply.result == expected,
            format_args!("trade expected {expected:?}, got {reply:?}"),
        )?;
        let mut panel = PlayerTradePanel {
            selected: true,
            pending: true,
            ..Default::default()
        };
        apply_result(&mut panel, reply);
        require(
            !panel.pending
                && panel
                    .state
                    .as_ref()
                    .is_some_and(|s| (s.phase, s.reason) == (phase, reason)),
            format_args!(
                "trade panel expected phase {phase} reason {reason}, got {:?}",
                panel.state
            ),
        )
    }

    async fn peer<S: SessionStream>(client: &mut Session<S>) -> TestResult<State> {
        client
            .read_gated_delta(STATE_DOMAIN_PLAYER_TRADE, 1)
            .await?;
        client
            .player_trade_state()
            .ok_or_else(|| "missing peer trade state".into())
    }

    async fn open<S: SessionStream>(
        a: &mut Session<S>,
        b: &mut Session<S>,
        [give, take]: [u32; 2],
    ) -> TestResult<[u8; 16]> {
        let offer = Intent::Offer {
            partner: own(b)?,
            item: carried(a, give)?.handle.get(),
        };
        let initiator = own(a)?;
        let counter = Intent::Offer {
            partner: initiator,
            item: carried(b, take)?.handle.get(),
        };
        let reply = command(a, offer).await?;
        applied(&reply, ResultCode::Offered, 1, 0)?;
        require(
            reply
                .state
                .as_ref()
                .ok_or("missing initial offer state")?
                .trade_id
                .is_none(),
            "initial offer already had a paired ID",
        )?;
        let seen = |state: &State| {
            state.phase == 1 && state.trade_id.is_none() && state.partner == Some(initiator)
        };
        if !b.player_trade_state().as_ref().is_some_and(seen) {
            require(seen(&peer(b).await?), "peer did not see the initial offer")?;
        }
        let reply = command(b, counter).await?;
        applied(&reply, ResultCode::Offered, 2, 0)?;
        let state = reply.state.ok_or("missing paired trade state")?;
        let trade_id = state.trade_id.ok_or("missing paired trade ID")?;
        for (state, [own_item, other_item]) in
            [(peer(a).await?, [give, take]), (state, [take, give])]
        {
            require(
                state.trade_id == Some(trade_id)
                    && state.phase == 2
                    && state.accepted == [false; 2],
                "both panels must show the same READY trade",
            )?;
            for (offer, definition) in [(state.own, own_item), (state.counter, other_item)] {
                require(
                    offer.is_some_and(|item| {
                        (item.definition, item.count, item.sub_type) == (definition, 1, 0)
                    }),
                    format_args!("trade panel did not show one item {definition}"),
                )?;
            }
        }
        Ok(trade_id)
    }

    fn check_inventory<S: SessionStream>(
        client: &Session<S>,
        expected: &Inventory,
        step: &str,
    ) -> TestResult {
        let actual = inventory(client)?;
        require(
            actual == *expected,
            format_args!("{step}: expected {expected:?}, got {actual:?}"),
        )
    }

    async fn wait_inventory<S: SessionStream>(
        client: &mut Session<S>,
        expected: &Inventory,
    ) -> TestResult {
        tokio::time::timeout(Duration::from_secs(8), async {
            while inventory(client)? != *expected {
                client.wait_for_events(Duration::from_secs(8)).await?;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await
        .map_err(|_| "trade inventory did not reach expected custody")??;
        Ok(())
    }

    fn swap(before: &[Inventory; 2], [give, take]: [u32; 2]) -> TestResult<[Inventory; 2]> {
        let mut after = before.clone();
        let [a, b] = &mut after;
        for (rows, from, to) in [(a, give, take), (b, take, give)] {
            let index = rows
                .iter()
                .position(|row| *row == [0, from, 1, 0])
                .ok_or("oracle lacks offered item")?;
            rows[index] = [0, to, 1, 0];
            rows.sort_unstable();
        }
        Ok(after)
    }

    async fn first_accept<S: SessionStream>(
        who: &mut Session<S>,
        other: &mut Session<S>,
        trade_id: [u8; 16],
    ) -> TestResult {
        let accepted = command(who, Intent::Accept { trade_id }).await?;
        applied(&accepted, ResultCode::Accepted, 2, 0)?;
        require(
            accepted.state.ok_or("missing first accept state")?.accepted == [true, false],
            "first accept did not arm the trade",
        )?;
        require(
            peer(other).await?.accepted == [false, true],
            "peer did not see first accept",
        )
    }

    async fn logout<S: SessionStream>(client: &mut Session<S>) -> TestResult {
        let id = client.next_command_id();
        let reply = client.logout().await?;
        require(
            reply.command_id == id
                && client.next_command_id() == id + 1
                && reply.result == Some(LogoutResult::Accepted),
            format_args!("one accepted logout required: {reply:?}"),
        )
    }

    /// The two orders allowed by the server owner are one commit or terminal cancellation.
    /// Any other accept or logout frame fails the journey. Reconnect both peers for the final check.
    pub(super) async fn trade<S: SessionStream>(
        a: &mut Session<S>,
        b: &mut Session<S>,
        carried_refs: [u32; 2],
        before: &[Inventory; 2],
        race: bool,
    ) -> TestResult<([Inventory; 2], i64)> {
        check_inventory(a, &before[0], "initial A")?;
        check_inventory(b, &before[1], "initial B")?;
        let id = open(a, b, carried_refs).await?;
        let reply = command(
            a,
            Intent::Look {
                trade_id: id,
                counter_offer: false,
            },
        )
        .await?;
        applied(&reply, ResultCode::Offered, 2, 0)?;
        let state = reply.state.ok_or("missing trade look state")?;
        require(
            state.trade_id == Some(id) && state.look == LOOK,
            format_args!("authored rope look differs: {:?}", state.look),
        )?;

        let cancelled = command(a, Intent::Cancel).await?;
        applied(&cancelled, ResultCode::Cancelled, 4, 2)?;
        let closed = peer(b).await?;
        require(
            (closed.phase, closed.reason) == (4, 2),
            "peer missed explicit cancel",
        )?;
        check_inventory(a, &before[0], "cancel A")?;
        check_inventory(b, &before[1], "cancel B")?;

        let id2 = open(a, b, carried_refs).await?;
        require(id != id2, "reopen reused a cancelled trade ID")?;
        first_accept(a, b, id2).await?;
        let reply = command(b, Intent::Accept { trade_id: id2 }).await?;
        applied(&reply, ResultCode::Completed, 4, 1)?;
        let closed = peer(a).await?;
        require(
            (closed.phase, closed.reason) == (4, 1),
            "peer missed settlement",
        )?;
        let swapped = swap(before, carried_refs)?;
        wait_inventory(a, &swapped[0]).await?;
        wait_inventory(b, &swapped[1]).await?;

        if !race {
            logout(a).await?;
            logout(b).await?;
            return Ok((swapped, 1));
        }

        let [give, take] = carried_refs;
        let raced = open(a, b, [take, give]).await?;
        require(
            raced != id && raced != id2,
            "race reused a previous trade ID",
        )?;
        first_accept(b, a, raced).await?;
        let (released, reply) =
            tokio::join!(logout(b), command(a, Intent::Accept { trade_id: raced }));
        released?;
        let reply = reply?;
        let (expected, receipts) = match reply.result {
            ResultCode::Completed => {
                applied(&reply, ResultCode::Completed, 4, 1)?;
                (before.clone(), 2)
            }
            ResultCode::Stale | ResultCode::Cancelled => {
                require(
                    reply.status == CommandStatus::Accepted,
                    "race returned an unaccepted command",
                )?;
                // The closing delta can arrive before the stale receipt, or after it.
                let mut state = a.player_trade_state().ok_or("race trade state missing")?;
                if state.phase != 4 {
                    state = peer(a).await?;
                }
                require(
                    state.phase == 4
                        && (state.reason == 2
                            || (reply.result == ResultCode::Stale && state.reason == 4)),
                    "logout did not close the open trade",
                )?;
                (swapped, 1)
            }
            other => return Err(format!("unexpected final accept during logout: {other:?}").into()),
        };
        wait_inventory(a, &expected[0]).await?;
        logout(a).await?;
        Ok((expected, receipts))
    }

    pub(super) fn fresh<S: SessionStream>(
        client: &Session<S>,
        previous: GameSessionId,
        expected: &Inventory,
    ) -> TestResult {
        require(
            client.join_snapshot().game_session_id != previous,
            "relog reused the old session",
        )?;
        check_inventory(client, expected, "fresh inventory")
    }

    const MAX_CAPTURE_BYTES: usize = 16 << 20;

    #[derive(Default, Clone)]
    pub(super) struct Transcript(Arc<Mutex<Vec<u8>>>);

    impl Transcript {
        fn record(&self, direction: u8, bytes: &[u8]) -> io::Result<()> {
            if bytes.is_empty() {
                return Ok(());
            }
            let mut data = self
                .0
                .lock()
                .map_err(|_| io::Error::other("E04 transcript lock poisoned"))?;
            if data.len().saturating_add(5).saturating_add(bytes.len()) > MAX_CAPTURE_BYTES {
                return Err(io::Error::other("E04 transcript exceeds the capture bound"));
            }
            data.push(direction);
            data.extend(
                u32::try_from(bytes.len())
                    .map_err(io::Error::other)?
                    .to_be_bytes(),
            );
            data.extend(bytes);
            Ok(())
        }

        fn write(&self, path: &Path) -> io::Result<()> {
            let data = self
                .0
                .lock()
                .map_err(|_| io::Error::other("E04 transcript lock poisoned"))?;
            if data.is_empty() {
                return Err(io::Error::other("E04 transcript is empty"));
            }
            std::fs::write(path, &*data)
        }
    }

    pub(super) struct Recording<S> {
        inner: S,
        transcript: Transcript,
        reading_started: bool,
    }

    impl<S> Recording<S> {
        pub(super) fn new(inner: S, transcript: Transcript) -> Self {
            Self {
                inner,
                transcript,
                reading_started: false,
            }
        }
    }

    impl<S: AsyncRead + Unpin> AsyncRead for Recording<S> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            self.reading_started = true;
            let from = buf.filled().len();
            std::task::ready!(Pin::new(&mut self.inner).poll_read(cx, buf))?;
            Poll::Ready(self.transcript.record(b'R', &buf.filled()[from..]))
        }
    }

    impl<S: AsyncWrite + Unpin> AsyncWrite for Recording<S> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            let written = std::task::ready!(Pin::new(&mut self.inner).poll_write(cx, bytes))?;
            if self.reading_started {
                self.transcript.record(b'W', &bytes[..written])?;
            }
            Poll::Ready(Ok(written))
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_shutdown(cx)
        }
    }

    /// Metadata comes from the pinned content index and a starter recipe before the first command.
    /// Only the .wire files contain observations.
    pub(super) fn write_capture(
        folder: &Path,
        items: [u32; 2],
        before: &[Inventory; 2],
        transcripts: &[Transcript; 4],
    ) -> TestResult {
        use std::fmt::Write as _;
        let mut oracle = format!("{} {}\n", items[0], items[1]);
        for bag in before {
            for [slot, definition, quantity, subtype] in bag {
                write!(oracle, "{slot} {definition} {quantity} {subtype};")?;
            }
            oracle.push('\n');
        }
        for (number, transcript) in transcripts.iter().enumerate() {
            transcript.write(&folder.join(format!("e04-{number}.wire")))?;
        }
        std::fs::write(folder.join("e04-oracle.txt"), oracle)?;
        Ok(())
    }
}
