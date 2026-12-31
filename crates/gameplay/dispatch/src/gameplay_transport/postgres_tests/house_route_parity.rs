use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, initialize_transfer_source,
    prepare_owned_session, prepare_transfer_scene,
};
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command, guild, house, house_podium::preview,
};
use tokio::io::{AsyncWriteExt, DuplexStream};

const HUD_STREAK: u32 = 3;
const GUILD: &str = "House Guild";
const TOWN: &str = "oteryn:content.area.city.liberty_bay";
const EARLIER: &str = "oteryn:content.house.admiral_s_avenue_3";
const LATER: &str = "oteryn:content.house.admiral_s_avenue_2";
const COMMANDS: [u32; 4] = [
    guild::COMMAND_TYPE_GUILD_QUERY,
    preview::COMMAND_PREVIEW,
    house::COMMAND_TYPE_HOUSE_GUILD_ACL,
    house::COMMAND_TYPE_HOUSE_AUCTION_LIST,
];

#[derive(Clone, Copy)]
enum Case {
    Guild,
    Preview,
    Acl,
    Auction,
    Unselected,
    Hud,
}

#[test]
fn house_guild_refresh_own_loads_roster() -> TestResult {
    scenario(Case::Guild)
}

#[test]
fn house_podium_preview_returns_artwork() -> TestResult {
    scenario(Case::Preview)
}

#[test]
fn house_guild_acl_replaces_rules_at_current_revision() -> TestResult {
    scenario(Case::Acl)
}

#[test]
fn house_auction_list_pages_by_end_time() -> TestResult {
    scenario(Case::Auction)
}

#[test]
fn house_unselected_commands_keep_empty_rejections() -> TestResult {
    scenario(Case::Unselected)
}

#[test]
fn house_hud_polls_live_status_without_hirelings() -> TestResult {
    scenario(Case::Hud)
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-route-parity", move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "house_route_parity", true, false)
                .await?;
            let result = exercise(&h, case).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    // Qualify the optional routes against their real registered requirements while
    // using the transfer fixture's minimal client profile.
    use oteryn_protocol_oteryn::{
        battle_instinct_status as battle, condition_status as condition, rest_status as rest,
    };
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: guild::CAPABILITY_GUILD_V1,
            requires: &[],
        },
        OfferedCapability {
            id: house::CAPABILITY_HOUSE_V1,
            requires: &[],
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            requires: &[],
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::house_podium::CAPABILITY_HOUSE_PODIUM_V1,
            requires: &[house::CAPABILITY_HOUSE_V1],
        },
        OfferedCapability {
            id: condition::CAPABILITY_CONDITION_STATUS_V1,
            requires: &[],
        },
        OfferedCapability {
            id: rest::CAPABILITY_REST_STATUS_V1,
            requires: &[],
        },
        OfferedCapability {
            id: battle::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            requires: &[],
        },
        OfferedCapability {
            id: house::CAPABILITY_HOUSE_GUILD_ACL_V1,
            requires: &[house::CAPABILITY_HOUSE_V1],
        },
        OfferedCapability {
            id: house::CAPABILITY_HOUSE_AUCTION_ORDER_V1,
            requires: &[house::CAPABILITY_HOUSE_V1],
        },
    ];
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id),
        1,
        "policy-1",
        OFFERS,
    )
    .map_err(debug)?;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    if matches!(case, Case::Hud) {
        owner.states.resting_areas.install(
            source.game_session_id,
            source.runtime_actor.ok_or("HUD source actor")?,
            HUD_STREAK,
        );
    }
    let support = match case {
        Case::Unselected => &[86][..],
        Case::Hud => &[
            86,
            condition::CAPABILITY_CONDITION_STATUS_V1,
            rest::CAPABILITY_REST_STATUS_V1,
            battle::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
        ],
        _ => &[40, 49, 86, 150, 515, 614],
    };
    source.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), support).ok_or("selection")?;
    for kind in COMMANDS {
        assert_eq!(
            source
                .continuity
                .selected_capabilities
                .command_selected(kind),
            !matches!(case, Case::Unselected | Case::Hud),
            "selection for {kind}"
        );
    }
    let mut body = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    body.extend_from_slice(HOUSE.as_bytes());
    let (destination, _) = owner
        .house_transfer(source, source.continuity.next_command_id, &body)
        .await
        .into_result()
        .map_err(|_| "house transfer")?;
    let destination = destination.ok_or("house transfer destination")?;
    assert_eq!(
        destination.continuity.selected_capabilities,
        source.continuity.selected_capabilities
    );
    assert!(destination.item_fence.is_some_and(|fence| {
        matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
    }));

    let digest = owner
        .runtime
        .lock()
        .await
        .content_pin()
        .server_artifact_digest();
    if matches!(case, Case::Guild | Case::Acl) {
        seed_guild(h).await?;
    }
    if matches!(case, Case::Acl) {
        // Match the property's fixture pin to the currently activated server artifact.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_house_properties SET content_digest=$1 WHERE house_key=$2")
            .bind(digest.as_slice())
            .bind(HOUSE)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    let cursor = if matches!(case, Case::Auction) {
        Some(seed_auctions(h, digest).await?)
    } else {
        None
    };

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, destination, &owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        let mut peer = Peer {
            stream: client,
            generation: destination.continuity.connection_generation,
            next: destination.continuity.next_command_id,
        };
        match case {
            Case::Guild => check_guild(&mut peer).await?,
            Case::Preview => {
                let gameplay = owner
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                    .ok_or("active native gameplay")?;
                let policy = gameplay
                    .policies()
                    .policies()
                    .iter()
                    .find(|policy| policy.object_look_type.unwrap_or(policy.outfit_look_type) != 0)
                    .ok_or("podium artwork fixture")?;
                let look = policy.object_look_type.unwrap_or(policy.outfit_look_type);
                let (status, payload) = peer
                    .send(
                        preview::COMMAND_PREVIEW,
                        &preview::Request {
                            display_kind: 3,
                            direction: 2,
                            key: policy.definition_key.clone(),
                        }
                        .encode()
                        .ok_or("preview request")?,
                    )
                    .await?;
                assert_eq!(
                    status,
                    CommandStatus::Accepted,
                    "House must route podium preview"
                );
                assert_eq!(
                    preview::Artwork::decode(&payload),
                    Some(Some(preview::Artwork {
                        object: policy.object_look_type.is_some(),
                        direction: 2,
                        looks: [look; 2],
                    }))
                );
            }
            Case::Acl => check_acl(h, &mut peer).await?,
            Case::Auction => check_auction(&mut peer, cursor.as_deref().ok_or("cursor")?).await?,
            Case::Hud => {
                for _ in 0..2 {
                    let (status, reply) = peer
                        .send(condition::COMMAND_TYPE_CONDITION_STATUS_QUERY, &[])
                        .await?;
                    assert_eq!(status, CommandStatus::Accepted, "House condition status");
                    assert!(condition::ConditionStatus::decode(&reply).is_some());
                    let (status, reply) =
                        peer.send(rest::COMMAND_TYPE_REST_STATUS_QUERY, &[]).await?;
                    assert_eq!(status, CommandStatus::Accepted, "House rest status");
                    let rest = rest::RestStatus::decode(&reply).ok_or("House rest payload")?;
                    assert_eq!(rest.streak, HUD_STREAK);
                    assert!(!rest.inside_resting_area);
                    let (status, reply) = peer
                        .send(battle::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY, &[])
                        .await?;
                    assert_eq!(
                        status,
                        CommandStatus::Accepted,
                        "House Battle Instinct status"
                    );
                    let status = battle::BattleInstinctStatus::decode(&reply)
                        .ok_or("Battle Instinct payload")?;
                    assert_eq!((status.melee, status.shielding), (0, 0));
                }
            }
            Case::Unselected => {
                for kind in COMMANDS {
                    assert_eq!(
                        peer.send(kind, &[]).await?,
                        (CommandStatus::Rejected, Vec::new())
                    );
                }
            }
        }
        peer.stream.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), ()) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::try_join!(
            async {
                serving.await;
                Ok(())
            },
            driving
        )
    })
    .await??;
    Ok(())
}

struct Peer {
    stream: DuplexStream,
    generation: u64,
    next: u64,
}

impl Peer {
    async fn send(&mut self, kind: u32, payload: &[u8]) -> TestResult<(CommandStatus, Vec<u8>)> {
        let id = self.next;
        self.next += 1;
        let frame = encode_client_command(
            self.generation,
            &ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )?;
        write_frame(&mut self.stream, &frame).await?;
        let frame = read_message(&mut self.stream, MessageType::CommandResult).await?;
        let result = decode_command_result(decode_wire_envelope(&frame)?.payload())?;
        assert_eq!(result.command_id, id);
        Ok((result.status, result.payload.to_vec()))
    }
}

async fn read_message(client: &mut DuplexStream, kind: MessageType) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame)?.message_type() == kind {
            return Ok(frame);
        }
    }
}

async fn seed_guild(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,2,9999999999999,1,1)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).bind(GUILD).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,1,'Leader'),(encode($1,'hex')::uuid,2,'Vice Leader'),(encode($1,'hex')::uuid,3,'Member')")
        .bind(id(90).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,1)")
        .bind(id(41).as_slice()).bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn check_guild(peer: &mut Peer) -> TestResult {
    for query in [
        guild::GuildQuery::Own,
        guild::GuildQuery::Invitations,
        guild::GuildQuery::Roster {
            guild: id(90),
            after: None,
        },
    ] {
        let request = guild::encode_guild_query(&query).map_err(debug)?;
        let (status, payload) = peer.send(guild::COMMAND_TYPE_GUILD_QUERY, &request).await?;
        assert_eq!(
            status,
            CommandStatus::Accepted,
            "House must route guild query {query:?}"
        );
        match (
            query,
            guild::decode_guild_query_result(&payload).map_err(debug)?,
        ) {
            (guild::GuildQuery::Own, guild::GuildQueryResult::Own(Some(own))) => {
                assert_eq!(own.guild, id(90));
                assert_eq!(own.name, GUILD);
            }
            (guild::GuildQuery::Invitations, guild::GuildQueryResult::Invitations(invitations)) => {
                assert!(invitations.is_empty())
            }
            (guild::GuildQuery::Roster { .. }, guild::GuildQueryResult::Roster { members, .. }) => {
                assert_eq!(members.len(), 1);
                assert_eq!(members[0].character, id(41));
                assert_eq!(members[0].channel, None);
            }
            other => return Err(format!("unexpected guild result {other:?}").into()),
        }
    }
    Ok(())
}

async fn check_acl(h: &Harness, peer: &mut Peer) -> TestResult {
    let revision: i64 = sqlx::query_scalar(
        "SELECT acl_revision::bigint FROM game_house_properties WHERE house_key=$1",
    )
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?;
    let revision = u64::try_from(revision)?;
    let payload = house::encode_house_guild_acl(id(42), HOUSE, false, revision, &["@House Guild"])
        .map_err(debug)?;
    let kind = house::COMMAND_TYPE_HOUSE_GUILD_ACL;
    assert_eq!(
        peer.send(kind, &payload).await?,
        (
            CommandStatus::Accepted,
            house::encode_house_result(house::HouseDisposition::Ok, revision + 1)
        ),
        "House must route guild ACL"
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_acl_guild_ranks WHERE house_key=$1 AND list_key='guest' AND rules @> jsonb_build_array(jsonb_build_object('guild',encode($2,'hex')::uuid))")
        .bind(HOUSE).bind(id(90).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(count, 1);
    assert_eq!(
        peer.send(kind, &payload).await?,
        (
            CommandStatus::Accepted,
            house::encode_house_result(house::HouseDisposition::Conflict, 0)
        )
    );
    Ok(())
}

async fn seed_auctions(h: &Harness, digest: [u8; 32]) -> TestResult<String> {
    let mut tx = h.pool.begin().await?;
    let mut cursor = String::new();
    for (key, identity, auction, days) in [(EARLIER, 77, 78, 1_i32), (LATER, 79, 80, 2)] {
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest) VALUES(encode($1,'hex')::uuid,$2,'private_house',2,0,$3)")
            .bind(id(42).as_slice()).bind(key).bind(digest.as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership VALUES(encode($1,'hex')::uuid,$2,NULL,1,encode($3,'hex')::uuid)")
            .bind(id(42).as_slice()).bind(key).bind(id(identity).as_slice()).execute(&mut *tx).await?;
        let end: i64 = sqlx::query_scalar("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,0,statement_timestamp()+make_interval(days => $4)) RETURNING (extract(epoch FROM ends_at)*1000)::bigint")
            .bind(id(auction).as_slice()).bind(id(42).as_slice()).bind(key).bind(days).fetch_one(&mut *tx).await?;
        if key == EARLIER {
            cursor = format!("{end}/{key}");
        }
    }
    tx.commit().await?;
    Ok(cursor)
}

async fn check_auction(peer: &mut Peer, cursor: &str) -> TestResult {
    let mut payload = Vec::new();
    for (tag, field) in [(10, id(42).as_slice()), (18, TOWN.as_bytes())] {
        payload.extend([tag, u8::try_from(field.len())?]);
        payload.extend(field);
    }
    let kind = house::COMMAND_TYPE_HOUSE_AUCTION_LIST;
    let position = |body: &[u8], key: &str| {
        body.windows(key.len())
            .position(|bytes| bytes == key.as_bytes())
    };
    let (status, result) = peer.send(kind, &payload).await?;
    assert_eq!(
        status,
        CommandStatus::Accepted,
        "House must route auction order"
    );
    assert!(
        matches!((position(&result, EARLIER), position(&result, LATER)), (Some(first), Some(second)) if first < second)
    );
    payload.extend([26, u8::try_from(cursor.len())?]);
    payload.extend(cursor.as_bytes());
    let (status, result) = peer.send(kind, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(position(&result, EARLIER), None);
    assert!(position(&result, LATER).is_some());
    Ok(())
}
