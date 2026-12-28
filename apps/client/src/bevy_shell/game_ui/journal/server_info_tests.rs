use super::*;
use oteryn_client_runtime::raw_feature::{self, FeatureCommand};
use oteryn_client_ui::quest_log::QuestLogView;
use oteryn_client_ui::server_info::{Query, Reply, SpellInfo};
use oteryn_session::test_support::wire;
use oteryn_session::{
    Admission, CommandStatus, GatedCommandResult, Session, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
fn result(payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    }
}
#[test]
fn server_info_quest_reply_reaches_bevy_rows_and_search() -> Result {
    let (host, mut commands, outbox) = super::tests::host()?;
    outbox.bevy_journal_quest_state(super::tests::quest_state());
    outbox.bevy_server_info_initialize();
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.server_info_request(Query::Quests);
    let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
        return Err("title request".into());
    };
    let query = Query::decode(&command.payload).ok_or("query")?;
    assert_eq!(query, Query::Quests);
    let reply = Reply::Quests(vec![(73, "Rat Investigation".into())]);
    outbox.bevy_server_info_result(&query, &result(reply.encode().ok_or("encode")?));
    assert!(link.quest_select_mission(73, 1));
    let panel = link.quest_panel();
    let projection = model::quests(&panel, 0, false);
    assert_eq!(projection.rows[0].label, "Rat Investigation");
    let mut panel = panel;
    panel.set_list_options("Investigation", Default::default());
    assert_eq!(model::quests(&panel, 0, false).rows.len(), 1);
    assert!(projection.detail.contains("Return to the island guide."));
    Ok(())
}
#[test]
fn server_info_spell_reply_reaches_bevy_detail_and_cooldown_bar() -> Result {
    let (host, mut commands, outbox) = super::tests::host()?;
    let link = &host.play.as_ref().ok_or("play")?.link;
    let spell = oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index: 7,
        name: "Light Healing".into(),
        words: "exura".into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![2],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    outbox.bevy_journal_catalogue(
        oteryn_protocol_oteryn::actor_spell_catalog::encode_catalog(&[spell])
            .map_err(|e| format!("{e:?}"))?,
    )?;
    outbox.bevy_server_info_initialize();
    let query = Query::Spells(vec![7]);
    link.server_info_request(query.clone());
    let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
        return Err("spell info request".into());
    };
    assert_eq!(Query::decode(&command.payload), Some(query.clone()));
    let info = SpellInfo {
        cast_index: 7,
        description: Some("Heals the caster.".into()),
        cooldown_ms: 1000,
        group_cooldowns_ms: vec![(2, 1000)],
    };
    outbox.bevy_server_info_result(
        &query,
        &result(Reply::Spells(vec![info]).encode().ok_or("spell encode")?),
    );
    let panel = link.spell_catalog_panel();
    let detail = model::project(
        Tab::Spells,
        &link.quest_panel(),
        &Default::default(),
        &panel,
        Some(7),
        0,
    )
    .detail;
    assert!(detail.contains("Heals the caster."));
    assert!(detail.contains("Base spell cooldown: 1000 ms"));
    assert!(detail.contains("Base group 2 cooldown: 1000 ms"));
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        let detail = model::project(
            Tab::Spells,
            &link.quest_panel(),
            &Default::default(),
            &panel,
            Some(7),
            0,
        )
        .detail;
        assert!(detail.contains("Heals the caster."));
        assert!(detail.contains("Bazowy czas odnowienia: 1000 ms"));
        assert!(detail.contains("Czas odnowienia grupy 2: 1000 ms"));
        assert!(detail.contains("Poznane: tak"));
    });
    assert!(
        link.cooldown_bar_icons()
            .iter()
            .any(|i| i.group && i.id == 2 && i.tooltip.contains("1000"))
    );
    Ok(())
}

#[test]
fn server_info_unsolicited_quest_revision_refreshes_titles_once() -> Result {
    use oteryn_client_ui::quest_log::QuestListEntry;
    let (host, _commands, outbox) = super::tests::host()?;
    let link = &host.play.as_ref().ok_or("play")?.link;
    let mut state = super::tests::quest_state();
    outbox.bevy_journal_quest_state(state.clone());
    assert!(
        outbox
            .bevy_server_info_quest_observation_command()
            .is_none()
    );
    outbox.bevy_server_info_initialize();
    let command = outbox
        .bevy_server_info_quest_observation_command()
        .ok_or("initial titles")?;
    assert_eq!(Query::decode(&command.payload), Some(Query::Quests));
    outbox.bevy_server_info_result(
        &Query::Quests,
        &result(
            Reply::Quests(vec![(73, "Rat Investigation".into())])
                .encode()
                .ok_or("encode")?,
        ),
    );
    assert!(
        outbox
            .bevy_server_info_quest_observation_command()
            .is_none()
    );
    state.revision = Some(2);
    state.list.push(QuestListEntry {
        quest_index: 74,
        completed: false,
    });
    state.log.view = Some(QuestLogView::List(state.list.clone()));
    // A pushed revision, without quest_request or another user command.
    outbox.bevy_journal_quest_state(state);
    let command = outbox
        .bevy_server_info_quest_observation_command()
        .ok_or("pushed titles")?;
    assert_eq!(Query::decode(&command.payload), Some(Query::Quests));
    outbox.bevy_server_info_result(
        &Query::Quests,
        &result(
            Reply::Quests(vec![
                (73, "Rat Investigation".into()),
                (74, "A New Trail".into()),
            ])
            .encode()
            .ok_or("encode")?,
        ),
    );
    let projection = model::quests(&link.quest_panel(), 0, false);
    assert!(
        projection
            .rows
            .iter()
            .any(|r| r.id == model::RowId::Quest(74) && r.label == "A New Trail")
    );
    assert!(
        outbox
            .bevy_server_info_quest_observation_command()
            .is_none()
    );
    Ok(())
}

type WireResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn refused_quest_title_refresh_is_retried() -> WireResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, quest_title_refresh()).await? })
        })?
        .join()
        .map_err(|_| "quest title test thread failed")?
}

async fn quest_title_refresh() -> WireResult {
    let (mut host, _, outbox) = super::tests::host().map_err(|error| error.to_string())?;
    open_quests(&mut host);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .init_resource::<State>()
        .insert_non_send(host)
        .add_systems(Startup, (crate::bevy_shell::ui::setup, setup).chain())
        .add_systems(Update, project);
    let mut quest = super::tests::quest_state();
    let Some(QuestLogView::Line(line)) = &quest.log.view else {
        return Err("fixture quest line missing".into());
    };
    let quest_id = line.quest_index;
    let mission_id = line.missions[0].mission_index;
    outbox.bevy_journal_quest_state(quest.clone());

    let (client, mut peer) = tokio::io::duplex(4096);
    let caps = [oteryn_session::server_info::CAPABILITY_SERVER_INFO_V1];
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&fixture_id(4))?,
                admission_material: b"grant",
                client_build_id: "quest-title-refresh-test",
                supported_capabilities: &caps,
                deadline: DEADLINE,
            },
        ),
        join_quest_title_peer(&mut peer, &caps),
    );
    joined?;
    let mut session = session?;
    assert!(session.is_selected(caps[0]));
    outbox.bevy_server_info_initialize();

    let observation = || outbox.bevy_server_info_quest_observation_command();
    let denied = CommandStatus::Rejected;
    let first = observation().ok_or("initial automatic quest title query")?;
    assert!(
        observation().is_none(),
        "the initial query is still pending"
    );
    let refusal = quest_title_exchange(&mut session, &mut peer, &first, denied, &[]).await?;
    outbox.bevy_server_info_result(&Query::Quests, &refusal);

    let retry = observation().ok_or("refused quest title query must retry at the same revision")?;
    assert!(observation().is_none(), "the retry is still pending");
    app.update();
    app.update();
    let feedback = "The server refused the quest title request.";
    assert!(
        app.world_mut()
            .query_filtered::<&Text, With<Status>>()
            .iter(app.world())
            .any(|text| text.0.contains(feedback))
    );
    let title = "Rat Investigation";
    let payload = Reply::Quests(vec![(quest_id, title.into())])
        .encode()
        .ok_or("encode quest titles")?;
    let accepted = quest_title_exchange(
        &mut session,
        &mut peer,
        &retry,
        CommandStatus::Accepted,
        &payload,
    )
    .await?;
    outbox.bevy_server_info_result(&Query::Quests, &accepted);
    assert!(observation().is_none(), "success handles the revision");
    app.update();
    assert!(
        app.world_mut()
            .query_filtered::<&Text, With<Status>>()
            .iter(app.world())
            .all(|text| !text.0.contains(feedback))
    );
    let mut host = app
        .world_mut()
        .remove_non_send::<HostOwner>()
        .ok_or("host")?;

    let link = &host.play.as_ref().ok_or("play")?.link;
    assert_eq!(
        model::quests(&link.quest_panel(), 0, false).rows[0].label,
        title
    );
    link.quest_set_open(true);
    let key = Key {
        generation: host.generation(),
        tab: Tab::Quests,
    };
    let mut state = State {
        key: Some(key),
        ..default()
    };
    assert!(actions::perform(
        &mut host,
        &mut state,
        Action {
            key,
            kind: Kind::Mission(quest_id, mission_id),
        },
        &actions::Values::default(),
    ));
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert_eq!(link.quest_panel().mission, Some(mission_id));

    quest.revision = quest.revision.map(|revision| revision + 1);
    outbox.bevy_journal_quest_state(quest.clone());
    for attempt in ["initial query", "one retry"] {
        let command = observation().ok_or(attempt)?;
        let refusal = quest_title_exchange(&mut session, &mut peer, &command, denied, &[]).await?;
        outbox.bevy_server_info_result(&Query::Quests, &refusal);
    }
    assert!(
        observation().is_none(),
        "two refusals exhaust this revision"
    );
    quest.revision = quest.revision.map(|revision| revision + 1);
    outbox.bevy_journal_quest_state(quest);
    assert!(
        observation().is_some(),
        "a new revision gets a fresh attempt"
    );
    Ok(())
}

fn fixture_id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn join_quest_title_peer(peer: &mut DuplexStream, caps: &[u32]) -> WireResult {
    read_frame(peer).await?;
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&fixture_id(1))?,
        world_id: wire::WorldId::decode(&fixture_id(2))?,
        channel_id: wire::ChannelId::decode(&fixture_id(3))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    write_frame(peer, &accepted).await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 0,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        wire::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        wire::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn quest_title_exchange(
    session: &mut Session<DuplexStream>,
    peer: &mut DuplexStream,
    command: &FeatureCommand,
    status: CommandStatus,
    payload: &[u8],
) -> WireResult<GatedCommandResult> {
    let (result, sent) = tokio::join!(raw_feature::send(session, command), async {
        let frame = read_frame(peer).await?;
        let incoming = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            incoming.command_type,
            oteryn_session::server_info::COMMAND_TYPE_SERVER_INFO_QUERY
        );
        assert_eq!(Query::decode(incoming.payload), Some(Query::Quests));
        let response = wire::encode_command_result(
            1,
            incoming.command_id,
            incoming.command_id,
            status,
            payload,
        )?;
        write_frame(peer, &response).await?;
        WireResult::Ok(())
    });
    sent?;
    let reply = result?;
    assert_eq!(reply.status, status);
    Ok(reply)
}
