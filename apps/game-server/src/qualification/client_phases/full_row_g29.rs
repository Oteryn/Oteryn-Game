//! G29: quest tracker and filters, achievements, titles, defence stats, blessings.
//! The peer character (slot 0) runs it, so the shared character's quest journal stays untouched.
//! 1. Fixture bank gold of 1,000,000 earns the Gold Hoarder title at the next admission.
//! 2. Drive the Cyclopedia achievements, defence-stat (protection) and blessings requests
//!    through the shared client panel and require each reply to apply.
//! 3. Start Mr Morris's amulet mission, track the new journal entry and apply the client
//!    tracker's visibility filters and search to the confirmed line.
//! 4. Query Character Info, select the earned title and require it after a fresh admission,
//!    where the journal still lists the quest.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{quest_log as journal, raw_feature};
use oteryn_dev_client::client_ui::cyclopedia_character as cyc;
use oteryn_dev_client::client_ui::quest_log::{QuestPanel, TrackerFilter, tracker_lines};
use oteryn_protocol_oteryn::{character_info as info, quest_log as wire};

const NPC: &str = "oteryn:npc.mr_morris";
const GOLD_HOARDER_BALANCE: i64 = 1_000_000;
const MISSION_TRACKING: u32 = 577;

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    let started = std::time::Instant::now();
    let result = async {
        full_row_e06::deposit_bank_gold(clients, 0, "G29", GOLD_HOARDER_BALANCE).await?;
        character_prep::from_npc_fixture(
            clients,
            fixture,
            NPC,
            Duration::from_secs(150),
            async |client| verdict::observe(journey(clients, client)).await,
        )
        .await
    }
    .await;
    let (status, detail) = match result {
        Ok(detail) => ("PASS", token(&detail)),
        Err(error) => ("FAIL", token(&error.to_string())),
    };
    evidence(&format!(
        "e2e_all scenario=G29.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

async fn panel_call(
    client: &mut DevClientSession,
    panel: &mut cyc::CyclopediaCharacterPanel,
    intent: cyc::Intent,
) -> TestResult<bool> {
    let command = cyc::request(panel, intent).ok_or_else(|| {
        format!(
            "step=cyclopedia-request observed=local-refusal:{:?}",
            panel.feedback
        )
    })?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    Ok(cyc::apply_result(panel, &reply))
}

fn require_cyclopedia(client: &DevClientSession) -> TestResult {
    if !client.selected_capabilities().contains(&199) {
        return Err("step=admit observed=capability-199-not-selected".into());
    }
    Ok(())
}

/// The journal allows one query a second.
async fn settle_rate(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1050);
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    client.take_events();
    Ok(())
}

async fn quest_query(
    client: &mut DevClientSession,
    query: &wire::QuestLogQuery,
) -> TestResult<wire::QuestLog> {
    settle_rate(client).await?;
    let payload = wire::encode_quest_log_query(query)
        .map_err(|error| format!("step=quest-encode observed={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            journal::CAPABILITY_QUEST_LOG_V1,
            journal::COMMAND_TYPE_QUEST_LOG_QUERY,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=quest-query observed=status:{:?}", reply.status).into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    wire::decode_quest_log(&delta.payload)
        .map_err(|error| format!("step=quest-decode observed={error:?}").into())
}

async fn listed(client: &mut DevClientSession) -> TestResult<Vec<u32>> {
    match quest_query(client, &wire::QuestLogQuery::List).await?.view {
        Some(wire::QuestLogView::List(entries)) => {
            Ok(entries.iter().map(|entry| entry.quest_index).collect())
        }
        other => Err(format!("step=quest-list observed={other:?}").into()),
    }
}

async fn start_mission(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service as service;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let npc = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == NPC)
        .ok_or("step=select observed=no-mr-morris-placement")?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        npc.placements.iter().any(|place| {
            place.floor == at.floor && at.x.abs_diff(place.x).max(at.y.abs_diff(place.y)) <= 3
        })
    })
    .ok_or("step=walk observed=no-route-to-mr-morris")?;
    walk(client, world, &path).await?;
    let actor = npc_lookup::live_npc(client, world, npc).await?;
    for text in ["hi", "amulet", "yes"] {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let reply = runtime::talk(
                client.session_mut(),
                &service::NpcTalkIntent {
                    npc_actor: actor,
                    text: text.into(),
                },
            )
            .await?;
            if reply == service::NpcIntentDisposition::Ok {
                break;
            }
            if reply != service::NpcIntentDisposition::RateLimited
                || tokio::time::Instant::now() >= deadline
            {
                return Err(format!("step=talk;text={text};observed={reply:?}").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }
    Ok(())
}

/// Start a mission, track its new journal entry and drive the tracker filters on it.
async fn quest_tracker(client: &mut DevClientSession, world: &BundleWorld) -> TestResult<u32> {
    let before = listed(client).await?;
    start_mission(client, world).await?;
    let index = listed(client)
        .await?
        .into_iter()
        .find(|index| !before.contains(index))
        .ok_or("step=quest-start observed=no-new-journal-entry")?;
    let log = quest_query(
        client,
        &wire::QuestLogQuery::Track {
            quest_indexes: vec![index],
        },
    )
    .await?;
    let mut panel = QuestPanel::default();
    panel.state.mission_tracking = client.selected_capabilities().contains(&MISSION_TRACKING);
    panel.state.log = log;
    let shows = |panel: &QuestPanel| {
        tracker_lines(panel)
            .iter()
            .any(|line| line.quest_index == index)
    };
    panel.tracker.filter = TrackerFilter::Active;
    let active = shows(&panel);
    panel.tracker.filter = TrackerFilter::Completed;
    let completed = shows(&panel);
    panel.tracker.filter = TrackerFilter::All;
    panel.tracker.search = "no quest has this text".into();
    let unmatched = shows(&panel);
    if !active || completed || unmatched {
        return Err(format!(
            "step=quest-filter observed=active:{active},completed:{completed},unmatched:{unmatched}"
        )
        .into());
    }
    Ok(index)
}

async fn character_info(client: &mut DevClientSession, payload: &[u8]) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=character-info observed=status:{:?}", reply.status).into());
    }
    Ok(reply.payload)
}

/// Earned title ids and the selected id (0 = none) of a `QuerySelf` page.
async fn titles(client: &mut DevClientSession) -> TestResult<(Vec<u8>, u8)> {
    // QuerySelf, offset 0, limit 10.
    let page = character_info(client, &[0, 0, 0, 10]).await?;
    let count = usize::from(*page.get(69).ok_or("step=titles observed=short-page")?);
    let earned = page
        .get(70..70 + count)
        .ok_or("step=titles observed=short-title-list")?;
    let selected = *page
        .get(70 + count)
        .ok_or("step=titles observed=no-selection-byte")?;
    Ok((earned.to_vec(), selected))
}

/// The admission refresh may still be committing, so poll until the title is earned.
async fn select_title(client: &mut DevClientSession, title: u8) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let (earned, _) = titles(client).await?;
        if earned.contains(&title) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("step=titles observed=earned:{earned:?};needed=title-{title}").into(),
            );
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
    // Select.
    character_info(client, &[3, title]).await?;
    let (_, selected) = titles(client).await?;
    if selected != title {
        return Err(format!("step=title-select observed={selected};needed={title}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, mut client: DevClientSession) -> TestResult<String> {
    require_cyclopedia(&client)?;
    let mut panel = cyc::CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    if !panel_call(&mut client, &mut panel, cyc::Intent::Achievements).await? {
        return Err("step=achievements observed=reply-not-applied".into());
    }
    if !panel_call(&mut client, &mut panel, cyc::Intent::Protection).await? {
        return Err("step=defence-stats observed=reply-not-applied".into());
    }
    let rows = cyc::combat_rows(&panel).len();
    let command =
        cyc::request_blessings(&mut panel).ok_or("step=blessings observed=local-refusal")?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    if !cyc::apply_result(&mut panel, &reply) || panel.blessings.snapshot.is_none() {
        return Err("step=blessings observed=no-store-summary".into());
    }
    let owned = panel
        .blessings
        .snapshot
        .as_ref()
        .map_or(0, |store| store.blessings.len());
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let quest = quest_tracker(&mut client, world).await?;
    let title = u8::try_from(info::CharacterTitle::GoldHoarder as u16)?;
    select_title(&mut client, title).await?;
    logout(&mut client).await?;
    drop(client);
    wait_character_released(clients, 0).await?;
    let mut fresh = connect_character(clients, 0xd9, 0).await?;
    let (_, selected) = titles(&mut fresh).await?;
    let journal = listed(&mut fresh).await?;
    logout(&mut fresh).await?;
    if selected != title || !journal.contains(&quest) {
        return Err(format!(
            "step=fresh observed=title:{selected},journal:{journal:?};needed=title:{title},quest:{quest}"
        )
        .into());
    }
    Ok(format!(
        "defence-rows:{rows};blessings:{owned};quest:{quest};title:{title}"
    ))
}
