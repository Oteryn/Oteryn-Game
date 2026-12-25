//! S19: a nearby client sees the sender's typing state and starts clean after relog.
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{CharacterId, GameSessionState, RuntimeScopeRefV1, WorldId};
use crate::gameplay_transport::connection::{
    ConnectionEnd, IDLE_LIVENESS, admit_frame, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use crate::gameplay_transport::world_required_capabilities::{
    BoundRequiredCapabilities, offered_for_scope,
};
use crate::gameplay_transport::{ComposedFreshAdmission, SeamRooms, SecureIdentifiers};
use oteryn_dev_client::client_runtime::player_typing::{
    PlayerTypingCommand, PlayerTypingOrigin, send,
};
use oteryn_dev_client::client_ui::player_typing::{PlayerTypingPanel, TypingIndicator, protocol};
use oteryn_dev_client::native_session::{Admission, Session, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS;
use oteryn_protocol_oteryn::chat::{
    CAPABILITY_CHAT_V1, ChatDisposition, ChatIntent, ChatLine, ChatSpeaker, ChatSpeechMode,
};
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
use oteryn_protocol_oteryn::logout::{CAPABILITY_LOGOUT_V1, LogoutResult};
use oteryn_protocol_oteryn::player_typing::{CAPABILITY_PLAYER_TYPING_V1, TypingUpdate};
use oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1;
use oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use std::{num::NonZeroU64, time::Duration};
use tokio::io::DuplexStream;

// Feature capabilities plus the Bundle admission floor and its dependencies.
const CAPABILITIES: &[u32] = &[
    CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_CHAT_V1,
    CAPABILITY_WORLD_INTERACTION_V1,
    CAPABILITY_ITEM_USE_V1,
    CAPABILITY_WORLD_MAP_VIEW_V1,
    CAPABILITY_LOGOUT_V1,
    CAPABILITY_WORLD_SPATIAL_FIELDS,
    CAPABILITY_PLAYER_TYPING_V1,
];
const WIRE_DEADLINE: Duration = Duration::from_secs(10);
type Client = Session<DuplexStream>;

#[test]
fn player_typing_postgres_observer_sees_sender_and_relogs_cleanly() -> TestResult {
    // The shared PostgreSQL harness returns Ok(()) when its route is absent.
    run_async(async |admin| {
        let h = Harness::create_appearance(admin, "s19_typing_relog").await?;
        eprintln!("S19_POSTGRES_EXECUTED");
        let result = tokio::time::timeout(Duration::from_secs(90), Box::pin(journey(&h))).await;
        let cleanup = h.cleanup().await;
        result.map_err(|_| "S19 typing journey deadline")??;
        cleanup
    })
}

async fn journey(h: &Harness) -> TestResult {
    h.seed_appearance_observer().await?;
    let producer = RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, activation) = production_generation_with_pin(world, "content-1")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let active = generation.active().ok_or("active content")?;
    let map = crate::map::spell_tiles::tests::movement_arena::rectangle((96, 96), (112, 112), -7);
    let entry = activation.qualified_room();
    let cells = map.movement_cells(entry.movement_cells()).map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(entry, &map, world, &cells)?;
    let start = room.entry_start();
    let channel_pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world,
        activation.activation_sequence(),
        activation.identity().server_artifact_digest(),
        activation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        entry.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &producer.evidence;
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(None, Some(&room));
    owner.movement_cells = (&cells).into();
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[
            CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
            CAPABILITY_WORLD_SPATIAL_FIELDS,
        ],
        RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
        1,
        "policy-1",
        offered_for_scope(true, Some(active)),
    )
    .map_err(debug)?;
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    let mut readiness = super::fresh_fixture::fresh::Source::new(now)?;
    readiness
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&readiness, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    // Read the committed leases through a separate holder from the connections' work.
    let reader = h.independent_root()?;
    assert!(reader.maintain_ready_once().await?);
    let store = FreshAdmissionStore::from_root(reader);
    exercise(&owner, &store).await
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    store: &FreshAdmissionStore,
) -> TestResult {
    with_client(owner, 81, 40, 41, async |sender| {
        let entities = sender.world_entities().ok_or("sender entity snapshot")?;
        let entity = entities
            .iter()
            .find(|entry| &entry.entity.identity == entities.own_identity())
            .ok_or("sender own entity")?
            .entity;
        let speaker = ChatSpeaker {
            identity: entity.identity,
            generation: NonZeroU64::new(entity.generation).ok_or("sender entity generation")?,
        };
        let old_id = with_client(owner, 82, 100, 101, async |observer| {
            assert_visible_sender(observer, entity)?;
            set_typing(sender, true).await?;
            let update = expect_typing(observer, speaker, true).await?;
            let mut panel = PlayerTypingPanel::default();
            panel.initialize(observer.is_selected(CAPABILITY_PLAYER_TYPING_V1));
            protocol::reduce(&mut panel, update);
            assert_eq!(
                panel.indicators,
                [TypingIndicator {
                    identity: entity.identity,
                    generation: speaker.generation,
                }]
            );
            // Leave while the sender is still typing.
            Ok(observer.join_snapshot().game_session_id)
        })
        .await?;

        let retired = store.current_session(old_id).await?;
        assert_eq!(retired.session_state(), GameSessionState::Terminal);
        with_client(owner, 83, 100, 101, async |observer| {
            let new_id = observer.join_snapshot().game_session_id;
            assert_ne!(new_id, old_id);
            assert_visible_sender(observer, entity)?;

            expect_clean_chat(sender, observer, speaker).await?;
            set_typing(sender, false).await?;
            expect_typing(observer, speaker, false).await?;
            let current = store.current_session(new_id).await?;
            assert_eq!(current.session_state(), GameSessionState::Active);
            assert_eq!(
                current.current_character_lease().character_id(),
                retired.current_character_lease().character_id()
            );
            assert!(
                current.current_character_lease().generation()
                    > retired.current_character_lease().generation()
            );
            Ok(())
        })
        .await
    })
    .await
}

async fn expect_clean_chat(
    sender: &mut Client,
    observer: &mut Client,
    speaker: ChatSpeaker,
) -> TestResult {
    // Production CHAT refresh sends queued typing updates before local speech.
    // Receiving this line fences the absence check without a timer or a typing command
    // that could coalesce away the stale state.
    let text = "S19 relog barrier";
    let reply = sender
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: text.into(),
        })
        .await?;
    assert_eq!(reply.disposition, ChatDisposition::Ok);
    tokio::time::timeout(WIRE_DEADLINE, async {
        loop {
            let events = observer.wait_for_events(WIRE_DEADLINE).await?;
            assert!(
                !events
                    .iter()
                    .any(|event| matches!(event, SessionEvent::PlayerTyping(_))),
                "relogged observer received stale typing: {events:?}"
            );
            if events.iter().any(|event| {
                matches!(event,
                    SessionEvent::ChatLine(line) if matches!(&line.value,
                        ChatLine::Local { speaker: actual, text: message, .. }
                        if *actual == speaker && message == text
                    )
                )
            }) {
                return Ok::<_, oteryn_dev_client::SessionError>(());
            }
        }
    })
    .await
    .map_err(|_| "relogged observer did not receive the chat barrier")??;
    Ok(())
}

async fn with_client<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    nonce: u8,
    account: u8,
    character: u8,
    drive: impl AsyncFnOnce(&mut Client) -> TestResult<T>,
) -> TestResult<T> {
    let (mut server, stream) = tokio::io::duplex(1 << 20);
    let grant = RecoverySource::fresh_token_for(nonce, id(account), id(character))?;
    let serving = async {
        let frame = read_frame(&mut server).await?;
        let admitted = admit_frame(&mut server, &frame, owner, &SecureIdentifiers)
            .await
            .map_err(|end| format!("client {nonce} admission: {end:?}"))?;
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        if !matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)) {
            return Err(format!("client {nonce} connection end: {end:?}").into());
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let driving = async {
        let mut client = Client::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&id(character)).map_err(debug)?,
                admission_material: grant.as_bytes(),
                client_build_id: "s19-typing-relog",
                supported_capabilities: CAPABILITIES,
                deadline: WIRE_DEADLINE,
            },
        )
        .await?;
        assert_eq!(client.selected_capabilities(), CAPABILITIES);
        let result = drive(&mut client).await?;
        let logout = client.logout().await?;
        assert_eq!(
            logout.result,
            Some(LogoutResult::Accepted),
            "client {nonce} logout"
        );
        Ok(result)
    };
    // Each connection owns its place for the durability holder, as in the listener. The clients
    // of this journey share one task: without it, one client's lane refuses the other's wait.
    let serving = crate::durability::DurabilityRoot::with_holder_owner(serving);
    let ((), result) = tokio::try_join!(Box::pin(serving), Box::pin(driving))?;
    Ok(result)
}

fn assert_visible_sender(observer: &Client, entity: EntityRef) -> TestResult {
    let visible = observer
        .world_entities()
        .ok_or("observer entity snapshot")?;
    assert_ne!(*visible.own_identity(), entity.identity);
    assert!(
        visible.get(&entity).is_some(),
        "observer cannot see sender {entity:?}"
    );
    Ok(())
}

async fn set_typing(client: &mut Client, typing: bool) -> TestResult {
    let reply = send(
        client,
        &PlayerTypingCommand {
            typing,
            origin: PlayerTypingOrigin::Manual,
        },
    )
    .await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    Ok(())
}

async fn expect_typing(
    observer: &mut Client,
    speaker: ChatSpeaker,
    typing: bool,
) -> TestResult<TypingUpdate> {
    tokio::time::timeout(WIRE_DEADLINE, async {
        loop {
            for event in observer.wait_for_events(WIRE_DEADLINE).await? {
                if let SessionEvent::PlayerTyping(delta) = event {
                    assert_eq!(delta.value.speaker, speaker);
                    assert_eq!(delta.value.typing, typing);
                    return Ok::<_, oteryn_dev_client::SessionError>(delta.value);
                }
            }
        }
    })
    .await
    .map_err(|_| format!("observer did not receive typing={typing} from {speaker:?}"))?
    .map_err(Into::into)
}
