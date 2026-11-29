//! S14b (Team Finder browse and join request/cancel), two live characters:
//! 1. The leader (character 0) advertises; the member (character 1) browses and finds the
//!    advertisement with no request of its own.
//! 2. The member requests to join: accepted, browse shows Pending, the leader's applicant list
//!    shows a Pending applicant and the durable member row exists.
//! 3. The member cancels: accepted, browse shows no status, the applicant and the row are gone.
//! 4. The leader removes the advertisement and its durable template.
//!
//! Member relogs verify request and cancel. A leader relog verifies removal.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::team_finder::{self as leader, LeaderListing, TeamTarget};
use oteryn_protocol_oteryn::team_finder_members as tf;
use sqlx::Connection;

#[path = "full_row_s14b_replay.rs"]
mod replay;
use replay::Client;

const UPDATED: &str = "The team listing was updated.";
const REMOVED: &str = "The team listing was removed.";
// Crystal 201189f871d23597b82caf88fd611454a2ddefb8, protocolgame.cpp:3148.
const REQUEST_LEADER: &str = "There is a new request to join your team.";
const REQUEST_MEMBER: &str = "Your request to join the team was sent.";
const CANCEL_LEADER: &str = "A request to join your team was withdrawn.";
const CANCEL_MEMBER: &str = "Your request to join the team was withdrawn.";

#[derive(Clone, Copy)]
struct ApplicantProfile<'a> {
    name: &'a str,
    level: u16,
    vocation: u8,
}

impl ApplicantProfile<'_> {
    fn matches(self, row: &tf::Applicant, status: tf::MemberStatus) -> bool {
        row.name == self.name
            && row.level == self.level
            && row.vocation == self.vocation
            && row.handle != 0
            && row.status == status
    }
}

async fn query(
    client: &mut Client,
    request: tf::TeamFinderQuery,
) -> TestResult<tf::TeamFinderResult> {
    let payload = tf::encode_query(request)
        .map_err(|error| format!("step=encode-query;observed={error:?}"))?;
    let reply = client
        .record(
            tf::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
            tf::COMMAND_TYPE_TEAM_FINDER_QUERY,
            payload,
        )
        .await?;
    expect(
        reply.status == CommandStatus::Accepted,
        "query",
        reply.status,
    )?;
    Ok(tf::decode_result(&reply.payload)
        .map_err(|error| format!("step=query-decode;observed={error:?}"))?)
}

/// Find the advertisement belonging to the exact leader.
async fn browse(client: &mut Client, leader_name: &str) -> TestResult<Option<tf::BrowseListing>> {
    let result = query(client, tf::TeamFinderQuery::Browse { after: None }).await?;
    unique_listing(result, leader_name)
}

// An action handle is only valid on the current page. An incomplete browse
// cannot prove uniqueness (or absence) on this isolated fixture.
fn unique_listing(
    result: tf::TeamFinderResult,
    leader_name: &str,
) -> TestResult<Option<tf::BrowseListing>> {
    let tf::TeamFinderResult::Browse { listings, next } = result else {
        return Err("step=browse;observed=applicants-result".into());
    };
    expect(next.is_none(), "browse", "incomplete-page")?;
    match listings.as_slice() {
        [] => Ok(None),
        [entry] if entry.name == leader_name && entry.leader_handle != 0 => {
            Ok(listings.into_iter().next())
        }
        _ => Err(format!("step=browse;observed=unexpected-page:{listings:?}").into()),
    }
}

async fn applicants(
    client: &mut Client,
    leader: ApplicantProfile<'_>,
    want: Option<LeaderListing>,
    pending_member: Option<ApplicantProfile<'_>>,
) -> TestResult {
    let observed = query(client, tf::TeamFinderQuery::Applicants { after: None }).await?;
    expect(
        exact_applicants(&observed, leader, want, pending_member),
        "applicants",
        observed,
    )
}

fn exact_applicants(
    observed: &tf::TeamFinderResult,
    leader: ApplicantProfile<'_>,
    want: Option<LeaderListing>,
    pending_member: Option<ApplicantProfile<'_>>,
) -> bool {
    let tf::TeamFinderResult::Applicants {
        listing,
        occupied_slots,
        members,
        next,
    } = observed
    else {
        return false;
    };
    if *listing != want || *occupied_slots != if want.is_some() { 2 } else { 0 } || next.is_some() {
        return false;
    }
    match (want, pending_member, members.as_slice()) {
        (None, None, []) => true,
        (Some(_), None, [row]) => leader.matches(row, tf::MemberStatus::Accepted),
        (Some(_), Some(member), [lead_row, member_row]) => {
            leader.matches(lead_row, tf::MemberStatus::Accepted)
                && member.matches(member_row, tf::MemberStatus::Pending)
                && lead_row.handle != member_row.handle
        }
        _ => false,
    }
}

async fn member_action(client: &mut Client, action: tf::MemberAction) -> TestResult {
    let payload = tf::encode_member_action(action)
        .map_err(|error| format!("step=encode-member;observed={error:?}"))?;
    let reply = client
        .record(
            tf::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
            tf::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
            payload,
        )
        .await?;
    expect_action("member-action", reply)
}

async fn upsert(client: &mut Client, listing: LeaderListing) -> TestResult {
    let payload = leader::encode_upsert(listing)
        .map_err(|error| format!("step=encode;observed={error:?}"))?;
    let reply = client
        .record(
            leader::CAPABILITY_TEAM_FINDER_LEADER_V1,
            leader::COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
            payload,
        )
        .await?;
    expect_action("leader-upsert", reply)
}

async fn remove(client: &mut Client) -> TestResult {
    let reply = client
        .record(
            leader::CAPABILITY_TEAM_FINDER_LEADER_V1,
            leader::COMMAND_TYPE_TEAM_FINDER_LEADER_REMOVE,
            Vec::new(),
        )
        .await?;
    expect_action("leader-remove", reply)
}

fn expect_action(
    step: &str,
    reply: oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> TestResult {
    expect(
        reply.status == CommandStatus::Accepted && reply.payload.is_empty(),
        step,
        reply,
    )
}

fn capable(client: &Client, capability: u32) -> TestResult {
    expect(
        client.wire.selected_capabilities().contains(&capability),
        "capability",
        format!("needed=capability-{capability}-selected-at-join"),
    )
}

fn leader_listing(timestamp: u32) -> LeaderListing {
    LeaderListing {
        min_level: 3,
        max_level: 4_321,
        vocation_mask: 0x3f,
        slots: 7,
        free_slots: 5,
        party_members_join: false,
        timestamp,
        target: TeamTarget::Boss(1),
    }
}

async fn require_premium(wire: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::{character_info, premium_overview};
    let reply = replay::record(
        wire,
        character_info::CAPABILITY_CHARACTER_INFO_V1,
        character_info::COMMAND_TYPE_CHARACTER_INFO,
        &[premium_overview::OPERATION],
    )
    .await?;
    expect(
        reply.status == CommandStatus::Accepted,
        "premium-status",
        &reply,
    )?;
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("S14b Premium overview is malformed")?;
    expect(
        overview.state == premium_overview::State::Active && overview.valid_for_us > 0,
        "premium-active",
        overview,
    )
}

async fn character_fixture(
    connection: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<(String, u16, u8)> {
    let (name, level, vocation): (String, i64, String) = sqlx::query_as(
        "SELECT r.name, p.level, b.vocation FROM game_character_roots r
         JOIN game_character_progression_state p USING (character_id)
         JOIN game_character_build_state b USING (character_id)
         WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(connection)
    .await?;
    // Crystal 201189f8, data/XML/vocations.xml. Node Boot defaults to Sorcerer.
    let vocation = match vocation.as_str() {
        "knight" => 1,
        "paladin" => 2,
        "sorcerer" => 3,
        "druid" => 4,
        "monk" => 5,
        _ => return Err(format!("unexpected S14b fixture vocation {vocation}").into()),
    };
    Ok((name, u16::try_from(level)?, vocation))
}

async fn pending(
    connection: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    expected: Option<i16>,
    step: &str,
) -> TestResult {
    let rows: Vec<(String, String, String, i16)> = sqlx::query_as(
        "SELECT world_id::text, channel_id::text, member_character_id::text, status
         FROM game_team_finder_members
         WHERE leader_character_id=encode($1,'hex')::uuid
         ORDER BY member_character_id LIMIT 2",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(connection)
    .await?;
    let expected: Vec<_> = expected
        .into_iter()
        .map(|status| {
            (
                uuid_text(&clients.world),
                uuid_text(&clients.channel),
                uuid_text(&clients.characters[1]),
                status,
            )
        })
        .collect();
    expect(rows == expected, step, rows)
}

async fn no_party_side_effect(
    connection: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
) -> TestResult {
    let clean: bool = sqlx::query_scalar(
        "WITH participants(character_id) AS (VALUES (encode($1,'hex')::uuid), (encode($2,'hex')::uuid))
         SELECT NOT EXISTS (SELECT 1 FROM game_party_members JOIN participants USING (character_id))
         AND NOT EXISTS (
           SELECT 1 FROM game_party_invitations i JOIN game_parties p USING (party_id)
           JOIN participants x ON x.character_id IN (i.invitee, p.leader_character_id)
         )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_one(connection)
    .await?;
    expect(clean, "ordinary-party-unchanged", clean)
}

async fn durable_listing(
    connection: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    expected: Option<(LeaderListing, &[u8; 16])>,
) -> TestResult {
    let observed: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT jsonb_build_array(l.min_level, l.max_level, l.vocation_mask, l.team_slots,
             l.free_slots, l.party_members_join, l.client_timestamp, l.team_type, l.target_id,
             l.hunt_area, a.world_id, a.channel_id, a.leader_game_session_id)
         FROM game_team_finder_leader_listings l
         LEFT JOIN game_team_finder_active_listings a USING (leader_character_id)
         WHERE l.leader_character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_optional(connection)
    .await?;
    let expected = expected.map(|(listing, session)| {
        serde_json::json!([
            listing.min_level,
            listing.max_level,
            listing.vocation_mask,
            listing.slots,
            listing.free_slots,
            listing.party_members_join,
            listing.timestamp,
            1,
            1,
            null,
            uuid_text(&clients.world),
            uuid_text(&clients.channel),
            uuid_text(session),
        ])
    });
    expect(observed == expected, "durable-listing", observed)
}

async fn inventory_tree(
    connection: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE edges AS (
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS location
             FROM game_item_container_entries e
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
             FROM game_item_nested_entries e
         ), carried AS (
             SELECT item_instance_id, to_jsonb(s) AS location FROM game_item_container_slots s
             WHERE character_id=encode($1,'hex')::uuid
             UNION
             SELECT item_instance_id, to_jsonb(s) FROM game_character_equipment_slots s
             WHERE character_id=encode($1,'hex')::uuid
             UNION
             SELECT e.item_instance_id, e.location FROM carried c
             JOIN edges e ON c.item_instance_id=e.parent_item_instance_id
         )
         SELECT COALESCE(jsonb_agg(jsonb_build_array(c.location, to_jsonb(i))
             ORDER BY i.item_instance_id, c.location), '[]'::jsonb)
         FROM carried c JOIN game_item_instances i USING (item_instance_id)",
    )
    .bind(character.as_slice())
    .fetch_one(connection)
    .await?)
}

// Global Fandom Formulae and the named item pages in this table provide the
// independent weight/level inputs. Apply the Newhaven response's documented
// 200 oz base difference (ITEM-LOOP-1 D1199) before converting to hundredths.
fn fixture_capacity_inputs(
    profile: ApplicantProfile<'_>,
    inventory: &serde_json::Value,
) -> TestResult<(u64, u64)> {
    let level = u64::from(profile.level);
    let capacity = if profile.vocation == 1 && level >= 8 {
        47_000 + 2_500 * level
    } else {
        59_000 + 1_000 * level
    };
    let mut carried = 0;
    for row in inventory
        .as_array()
        .ok_or("S14b fixture inventory is not a tree")?
    {
        let item = &row[1];
        let id = item["definition_production_key"]
            .as_str()
            .and_then(|key| key.strip_prefix("oteryn:item.tibia.i"))
            .ok_or("S14b fixture item has no Global ID")?;
        let weight = match id {
            "266" | "268" => 270,              // Health Potion, Mana Potion
            "2854" | "3003" | "3559" => 1_800, // Backpack, Rope, Leather Legs
            "3031" => 1,                       // Gold Coin
            "3272" | "21348" => 1_500,         // Rapier, The Scorcher
            "3355" => 2_200,                   // Leather Helmet
            "34017" => 500,                    // Lit Torch (Quest)
            "3412" => 4_000,                   // Wooden Shield
            "3457" => 3_500,                   // Shovel
            "3552" => 900,                     // Leather Boots
            "3561" => 2_400,                   // Jacket
            "3578" => 520,                     // Fish
            "21351" => 210,                    // Light Stone Shower Rune
            "21400" => 1_400,                  // Spellbook of the Novice
            _ => return Err(format!("no independent S14b fixture weight for item {id}").into()),
        };
        let quantity = item["quantity"]
            .as_u64()
            .ok_or("S14b item quantity absent")?;
        carried += weight * quantity;
    }
    Ok((capacity, carried))
}

async fn listing_status(
    member: &mut Client,
    leader_name: &str,
    want: LeaderListing,
    status: tf::MemberStatus,
    step: &str,
) -> TestResult<u64> {
    let listing = browse(member, leader_name)
        .await?
        .ok_or_else(|| format!("step={step};observed=listing-missing"))?;
    expect(
        listing.listing == want && listing.occupied_slots == 2 && listing.status == status,
        step,
        &listing,
    )?;
    Ok(listing.leader_handle)
}

async fn dedicated_character(
    scope: &SeamClients<'_>,
    account_env: &str,
    name: &str,
) -> TestResult<(String, [u8; 16])> {
    let account = required(account_env)?;
    let account_id = crate::node::uuid_bytes(&account).ok_or("invalid S14b account")?;
    expect(
        !scope
            .accounts
            .iter()
            .any(|existing| crate::node::uuid_bytes(existing) == Some(account_id)),
        "dedicated-account",
        &account,
    )?;
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let characters: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_character_roots
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid
           AND name=$3 LIMIT 2",
    )
    .bind(&account)
    .bind(scope.world.as_slice())
    .bind(name)
    .fetch_all(&mut database)
    .await?;
    let [character] = characters.as_slice() else {
        return Err(format!("expected one dedicated S14b character named {name}").into());
    };
    Ok((account, character.as_slice().try_into()?))
}

async fn journey(scope: &SeamClients<'_>) -> TestResult<Verdict> {
    const PENDING: Option<i16> = Some(1);
    // Distinct builds make swapped applicants observable.
    let (leader_account, leader_character) =
        dedicated_character(scope, "NODE_BOOT_S14B_LEADER_ACCOUNT", "Wheel Knight").await?;
    let (member_account, member_character) =
        dedicated_character(scope, "NODE_BOOT_S14B_MEMBER_ACCOUNT", "Haste Caster").await?;
    let accounts = [leader_account, member_account];
    let characters = [leader_character, member_character];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*scope
    };
    for (index, tag, profile, level, vocation) in [
        (0, 0xe0, "s14b-knight", 625, "knight"),
        (1, 0xe1, "s14b-sorcerer", 20, "sorcerer"),
    ] {
        let mut wire = connect_character(clients, tag, index).await?;
        let session = uuid_text(wire.join_snapshot().game_session_id.as_bytes());
        evidence(&format!(
            "FIXTURE scenario=S14b.full character={} account={} profile={profile} level={level} vocation={vocation}",
            uuid_text(&characters[index]),
            accounts[index],
        ));
        request_fixture_control(session, "--profile", profile.to_owned()).await?;
        evidence(&format!(
            "FIXTURE scenario=S14b.full account={} premium=active",
            accounts[index]
        ));
        character_prep::grant_premium(&wire).await?;
        require_premium(&mut wire).await?;
        harness_support::asserted_logout(&mut wire, clients.url).await?;
    }
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let leader_id = &clients.characters[0];
    let (leader_name, level, vocation) = character_fixture(&mut connection, leader_id).await?;
    let lead_profile = ApplicantProfile {
        name: &leader_name,
        level,
        vocation,
    };
    let (member_name, level, vocation) =
        character_fixture(&mut connection, &clients.characters[1]).await?;
    let member_profile = ApplicantProfile {
        name: &member_name,
        level,
        vocation,
    };
    expect(
        (
            lead_profile.level,
            lead_profile.vocation,
            member_profile.level,
            member_profile.vocation,
        ) == (625, 1, 20, 3),
        "fixture-builds",
        (
            lead_profile.level,
            lead_profile.vocation,
            member_profile.level,
            member_profile.vocation,
        ),
    )?;
    let mut lead = Client::new(connect_character_recording(clients, 0xe2, 0).await?);
    let mut member = Client::new(connect_character_recording(clients, 0xe3, 1).await?);
    require_premium(&mut lead.wire).await?;
    require_premium(&mut member.wire).await?;
    let baseline = [
        inventory_tree(&mut connection, leader_id).await?,
        inventory_tree(&mut connection, &clients.characters[1]).await?,
    ];
    let capacities = [
        fixture_capacity_inputs(lead_profile, &baseline[0])?,
        fixture_capacity_inputs(member_profile, &baseline[1])?,
    ];
    lead.set_capacity_baseline(capacities[0])?;
    member.set_capacity_baseline(capacities[1])?;
    let client_baseline = [lead.inventory_signature()?, member.inventory_signature()?];
    capable(&lead, leader::CAPABILITY_TEAM_FINDER_LEADER_V1)?;
    capable(&lead, tf::CAPABILITY_TEAM_FINDER_MEMBERS_V1)?;
    capable(&member, tf::CAPABILITY_TEAM_FINDER_MEMBERS_V1)?;
    durable_listing(&mut connection, clients, None).await?;
    expect(
        browse(&mut member, &leader_name).await?.is_none(),
        "baseline",
        "listing-present",
    )?;
    applicants(&mut lead, lead_profile, None, None).await?;
    pending(&mut connection, clients, None, "baseline-member").await?;
    no_party_side_effect(&mut connection, clients).await?;

    let server_now: i64 =
        sqlx::query_scalar("SELECT extract(epoch FROM clock_timestamp())::bigint")
            .fetch_one(&mut connection)
            .await?;
    // Set an upcoming start time so the advertisement is live throughout this journey.
    let want = leader_listing(u32::try_from(server_now + 600)?);
    upsert(&mut lead, want).await?;
    lead.expect_notice(UPDATED).await?;
    let leader_session = lead.wire.join_snapshot().game_session_id;
    durable_listing(
        &mut connection,
        clients,
        Some((want, leader_session.as_bytes())),
    )
    .await?;
    applicants(&mut lead, lead_profile, Some(want), None).await?;
    let handle = listing_status(
        &mut member,
        &leader_name,
        want,
        tf::MemberStatus::None,
        "browse-initial-status",
    )
    .await?;

    member_action(&mut member, tf::MemberAction::Request { leader: handle }).await?;
    lead.expect_notice(REQUEST_LEADER).await?;
    member.expect_notice(REQUEST_MEMBER).await?;
    listing_status(
        &mut member,
        &leader_name,
        want,
        tf::MemberStatus::Pending,
        "request-status",
    )
    .await?;
    applicants(&mut lead, lead_profile, Some(want), Some(member_profile)).await?;
    pending(&mut connection, clients, PENDING, "request-durable").await?;
    no_party_side_effect(&mut connection, clients).await?;

    // Keep the leader online so its advertisement and the member's pending row
    // must survive the member's new session. Browse issues that session's handle.
    logout(&mut member, clients.url, "request-member-logout").await?;
    let requested = member;
    let mut member = Client::new(connect_character_recording(clients, 0xe4, 1).await?);
    require_premium(&mut member.wire).await?;
    let stored = inventory_tree(&mut connection, &clients.characters[1]).await?;
    expect(stored == baseline[1], "relog-inventory-tree", stored)?;
    member.set_capacity_baseline(capacities[1])?;
    let projected = member.inventory_signature()?;
    expect(
        projected == client_baseline[1],
        "relog-client-inventory",
        projected,
    )?;
    let handle = listing_status(
        &mut member,
        &leader_name,
        want,
        tf::MemberStatus::Pending,
        "request-relog-status",
    )
    .await?;
    applicants(&mut lead, lead_profile, Some(want), Some(member_profile)).await?;
    pending(&mut connection, clients, PENDING, "request-relog-durable").await?;
    durable_listing(
        &mut connection,
        clients,
        Some((want, leader_session.as_bytes())),
    )
    .await?;

    member_action(&mut member, tf::MemberAction::Cancel { leader: handle }).await?;
    lead.expect_notice(CANCEL_LEADER).await?;
    member.expect_notice(CANCEL_MEMBER).await?;
    listing_status(
        &mut member,
        &leader_name,
        want,
        tf::MemberStatus::None,
        "cancel-status",
    )
    .await?;
    applicants(&mut lead, lead_profile, Some(want), None).await?;
    pending(&mut connection, clients, None, "cancel-durable").await?;
    no_party_side_effect(&mut connection, clients).await?;

    logout(&mut member, clients.url, "cancel-member-logout").await?;
    let canceled = member;
    let mut member = Client::new(connect_character_recording(clients, 0xe5, 1).await?);
    require_premium(&mut member.wire).await?;
    let stored = inventory_tree(&mut connection, &clients.characters[1]).await?;
    expect(stored == baseline[1], "relog-inventory-tree", stored)?;
    member.set_capacity_baseline(capacities[1])?;
    let projected = member.inventory_signature()?;
    expect(
        projected == client_baseline[1],
        "relog-client-inventory",
        projected,
    )?;
    listing_status(
        &mut member,
        &leader_name,
        want,
        tf::MemberStatus::None,
        "cancel-relog-status",
    )
    .await?;
    applicants(&mut lead, lead_profile, Some(want), None).await?;
    pending(&mut connection, clients, None, "cancel-relog-durable").await?;
    no_party_side_effect(&mut connection, clients).await?;
    durable_listing(
        &mut connection,
        clients,
        Some((want, leader_session.as_bytes())),
    )
    .await?;

    remove(&mut lead).await?;
    lead.expect_notice(REMOVED).await?;
    expect(
        browse(&mut member, &leader_name).await?.is_none(),
        "leader-remove",
        "listing-still-browsable",
    )?;
    applicants(&mut lead, lead_profile, None, None).await?;
    durable_listing(&mut connection, clients, None).await?;

    logout(&mut lead, clients.url, "removal-leader-logout").await?;
    let removed = lead;
    let mut lead = Client::new(connect_character_recording(clients, 0xe6, 0).await?);
    require_premium(&mut lead.wire).await?;
    let stored = inventory_tree(&mut connection, &clients.characters[0]).await?;
    expect(stored == baseline[0], "relog-inventory-tree", stored)?;
    lead.set_capacity_baseline(capacities[0])?;
    let projected = lead.inventory_signature()?;
    expect(
        projected == client_baseline[0],
        "relog-client-inventory",
        projected,
    )?;
    expect(
        browse(&mut member, &leader_name).await?.is_none(),
        "removal-relog",
        "listing-still-browsable",
    )?;
    applicants(&mut lead, lead_profile, None, None).await?;
    durable_listing(&mut connection, clients, None).await?;
    logout(&mut member, clients.url, "member-logout").await?;
    logout(&mut lead, clients.url, "leader-logout").await?;
    no_party_side_effect(&mut connection, clients).await?;
    pending(&mut connection, clients, None, "final-member").await?;
    durable_listing(&mut connection, clients, None).await?;
    for (index, character) in clients.characters.iter().enumerate() {
        let stored = inventory_tree(&mut connection, character).await?;
        expect(stored == baseline[index], "final-inventory-tree", stored)?;
    }
    let capture = required("S14B_CAPTURE_DIR")?;
    let directory = std::path::Path::new(&capture);
    expect(
        directory.read_dir()?.next().is_none(),
        "capture",
        "directory-not-empty",
    )?;
    let mut captures = Vec::new();
    for (index, mut client) in [removed, requested, canceled, member, lead]
        .into_iter()
        .enumerate()
    {
        captures.push(client.write_capture(directory, index)?);
    }
    std::fs::write(
        directory.join("profiles.json"),
        serde_json::to_vec(&(
            clients.characters[0],
            clients.characters[1],
            (lead_profile.name, lead_profile.level, lead_profile.vocation),
            (
                member_profile.name,
                member_profile.level,
                member_profile.vocation,
            ),
            want.timestamp,
            captures,
        ))?,
    )?;
    evidence(&format!("S14b_CAPTURE directory={capture} sessions=5"));
    Ok((
        "PASS",
        "browse-request-cancel-removal-relogs-captured".to_owned(),
    ))
}

type Verdict = (&'static str, String);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok((status, detail))) => (status, token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=S14b.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

/// One evidence token: no whitespace, bounded length.
fn token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:/=<>,;".contains(character) {
                character
            } else {
                '-'
            }
        })
        .take(240)
        .collect()
}

fn expect(ok: bool, step: &str, observed: impl std::fmt::Debug) -> TestResult {
    if ok {
        Ok(())
    } else {
        Err(format!("step={step};observed={observed:?}").into())
    }
}

async fn logout(client: &mut Client, url: &str, step: &str) -> TestResult {
    harness_support::asserted_logout(&mut client.wire, url)
        .await
        .map_err(|error| format!("step={step};observed={error}"))?;
    client.check_events()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browse_rejects_duplicates_conflicts_and_incomplete_pages() -> TestResult {
        let correct = tf::BrowseListing {
            leader_handle: 1,
            name: "Leader".to_owned(),
            listing: leader_listing(1_790_000_000),
            occupied_slots: 0,
            status: tf::MemberStatus::None,
        };
        let conflicting = tf::BrowseListing {
            leader_handle: 2,
            status: tf::MemberStatus::Pending,
            ..correct.clone()
        };
        let page = |listings, next| tf::TeamFinderResult::Browse { listings, next };

        assert_eq!(
            unique_listing(page(vec![correct.clone()], None), "Leader")?,
            Some(correct.clone()),
        );
        assert!(
            unique_listing(page(vec![correct.clone(), correct.clone()], None), "Leader").is_err()
        );
        assert!(unique_listing(page(vec![correct.clone(), conflicting], None), "Leader").is_err());
        assert!(unique_listing(page(vec![correct], Some(1)), "Leader").is_err());
        assert!(unique_listing(page(Vec::new(), Some(1)), "Leader").is_err());
        Ok(())
    }

    #[test]
    fn applicants_rejects_stale_member_and_wrong_leader_status() {
        let want = Some(leader_listing(1_790_000_000));
        let leader = tf::Applicant {
            handle: 1,
            name: "Leader".to_owned(),
            level: 8,
            vocation: 1,
            status: tf::MemberStatus::Accepted,
        };
        let stale = tf::Applicant {
            handle: 2,
            name: "Member".to_owned(),
            status: tf::MemberStatus::Denied,
            ..leader.clone()
        };
        let pending = tf::Applicant {
            status: tf::MemberStatus::Pending,
            ..stale.clone()
        };
        let wrong_status = tf::Applicant {
            status: tf::MemberStatus::Denied,
            ..leader.clone()
        };
        let leader_profile = ApplicantProfile {
            name: "Leader",
            level: 8,
            vocation: 1,
        };
        let member_profile = ApplicantProfile {
            name: "Member",
            level: 8,
            vocation: 1,
        };
        let page = |members| tf::TeamFinderResult::Applicants {
            listing: want,
            occupied_slots: 2,
            members,
            next: None,
        };

        assert!(exact_applicants(
            &page(vec![leader.clone()]),
            leader_profile,
            want,
            None
        ));
        assert!(exact_applicants(
            &page(vec![leader.clone(), pending.clone()]),
            leader_profile,
            want,
            Some(member_profile)
        ));
        assert!(!exact_applicants(
            &page(vec![stale.clone()]),
            leader_profile,
            want,
            None
        ));
        assert!(!exact_applicants(
            &page(vec![wrong_status.clone()]),
            leader_profile,
            want,
            None
        ));
        assert!(!exact_applicants(
            &page(vec![stale, pending.clone()]),
            leader_profile,
            want,
            Some(member_profile)
        ));
        assert!(!exact_applicants(
            &page(vec![wrong_status, pending]),
            leader_profile,
            want,
            Some(member_profile)
        ));
    }

    #[test]
    fn token_has_no_whitespace_and_is_bounded() {
        let value = token(&format!("step=a b\tc\n{}", "x".repeat(400)));
        assert!(!value.contains(char::is_whitespace));
        assert!(value.len() <= 240);
        assert!(value.starts_with("step=a-b-c-"));
    }
}
