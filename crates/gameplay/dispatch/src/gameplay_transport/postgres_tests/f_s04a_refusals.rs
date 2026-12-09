use super::fixture::{self, Harness, debug, id, run};
use super::party_membership_fixtures::read_live_frame;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::guild_chat_fixture as characters;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
    tcp_tls::write_frame,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command, vip,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn vip_refusals_preserve_the_list_and_metadata_respects_donor_bounds() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "VIP refusals thread panicked")??;
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let harness = Harness::create_with_admission_seed(admin, "s04a_refusals", true, false).await?;
    let outcome = exercise(&harness).await;
    harness.cleanup().await?;
    outcome?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED vip_refusals_preserve_the_list_and_metadata_respects_donor_bounds"
    );
    Ok(())
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    characters::historical_character(
        &harness.pool,
        90,
        crate::domain::CharacterId::from_bytes(characters::sid(90, 1)).map_err(debug)?,
        characters::sid(90, 2),
        id(42),
        "Alice",
    )
    .await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let (consumer, clock, _, _) = purchase_fixture::current(id(40));
    let premium =
        SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(harness.root.clone()));
    let mut owner = dependencies.owner(harness, &authority);
    owner.premium_coordinator = Some(&premium);
    dependencies.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(dependencies.actor)
        .map_err(debug)?;

    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[43])
            .ok_or("VIP offer")?;
    let mut fence = fixture::fence(1)?.item_fence();
    fence.character_lease_generation = 2;
    admitted.item_fence = Some(fence);
    let (mut server, mut client) = tokio::io::duplex(128 * 1024);
    let serving = async {
        serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        server.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let driving = async {
        loop {
            let frame = read_live_frame(&mut client, 1).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut sequence = admitted.continuity.next_command_id;
        let add = exchange(&mut client, &mut sequence, 48, b"\x08\x01\x1a\x05Alice").await?;
        assert_eq!((add.code, add.number), (1, 1));
        let alice = characters::uuid(characters::sid(90, 1));
        let alice_account = characters::uuid(characters::sid(90, 2));
        let world = characters::uuid(id(42));
        let hero = characters::uuid(id(41));
        let mut seed = harness.pool.begin().await?;
        sqlx::query("INSERT INTO game_vip_lists(account_id, world_id) VALUES($1::uuid, $2::uuid)")
            .bind(&alice_account)
            .bind(&world)
            .execute(&mut *seed)
            .await?;
        sqlx::query("INSERT INTO game_vip_entries(account_id, world_id, character_id, entry_no) VALUES($1::uuid, $2::uuid, $3::uuid, 1)")
            .bind(&alice_account).bind(&world).bind(&hero).execute(&mut *seed).await?;
        sqlx::query("INSERT INTO game_vip_consents(account_id, world_id, inviter_character_id, character_id, consent, invite_expires_at) VALUES($1::uuid, $2::uuid, $3::uuid, $4::uuid, 1, clock_timestamp() + interval '1 day')")
            .bind(&alice_account).bind(&world).bind(&alice).bind(&hero).execute(&mut *seed).await?;
        let foreign: i64 = sqlx::query_scalar("INSERT INTO game_vip_handles(game_session_id, character_id, invitation_id) SELECT $1::uuid, character_id, invitation_id FROM game_vip_consents WHERE character_id=$2::uuid RETURNING handle")
            .bind(characters::uuid(id(91))).bind(&alice).fetch_one(&mut *seed).await?;
        seed.commit().await?;
        let pending = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
        let view: serde_json::Value = serde_json::from_str(&pending.view)?;
        assert_eq!(view["consents"][0]["name"], "Alice");
        let expired = view["consents"][0]["handle"]
            .as_u64()
            .ok_or("missing consent handle")?;
        let no_accepts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_vip_consents WHERE consent=2")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(no_accepts, 0);
        sqlx::query("UPDATE game_vip_consents SET invite_expires_at=clock_timestamp() - interval '1 second' WHERE character_id=$1::uuid")
            .bind(&hero).execute(&harness.pool).await?;
        let before = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
        for handle in [u64::try_from(foreign)?, expired] {
            let (kind, payload) = vip::encode_request(&vip::Request {
                operation: vip::Operation::Accept,
                number: handle,
                text: String::new(),
                icon: 0,
                notify: false,
                groups: Vec::new(),
            })
            .map_err(debug)?;
            let refused = exchange(&mut client, &mut sequence, kind, &payload).await?;
            assert_eq!((refused.code, refused.number, refused.wait), (7, 0, 0));
            assert_eq!(
                exchange(&mut client, &mut sequence, 50, &[8, 12])
                    .await?
                    .view,
                before.view
            );
        }
        let consents: Vec<i16> =
            sqlx::query_scalar("SELECT consent FROM game_vip_consents ORDER BY invitation_id")
                .fetch_all(&harness.pool)
                .await?;
        assert_eq!(consents, [1, 1]);
        let cases: &[(&str, u32, &[u8], u8, bool)] = &[
            ("edit without description", 48, &[8, 3, 16, 1], 10, true),
            ("group without name", 48, &[8, 4], 10, true),
            ("rename without group", 48, &[8, 5, 26, 1, b'A'], 10, true),
            (
                "unknown contact name",
                48,
                b"\x08\x01\x1a\x07Unknown",
                2,
                false,
            ),
            ("unknown entry", 48, &[8, 3, 16, 99, 26, 0], 7, false),
            ("unknown group", 48, &[8, 6, 16, 8], 7, false),
            (
                "duplicate edit groups",
                48,
                &[8, 3, 16, 1, 26, 0, 48, 1, 48, 1],
                10,
                false,
            ),
            ("blank group name", 48, &[8, 4, 26, 1, b' '], 10, false),
        ];
        for &(label, kind, payload, code, malformed) in cases {
            let result = exchange(&mut client, &mut sequence, kind, payload).await?;
            assert_eq!(
                (result.code, result.number, result.wait),
                (code, 0, 0),
                "{label}"
            );
            assert!(result.view.is_empty(), "{label}");
            let current = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
            assert_eq!(current.code, 1, "{label}");
            assert_eq!(current.view, before.view, "{label}");
            if malformed {
                assert_eq!(result.revision, 0, "{label}");
            } else {
                assert_eq!(result.revision, current.revision, "{label}");
            }
        }
        // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:2293-2297.
        for (requested, stored) in [(0, 0), (10, 10), (11, 10)] {
            let edit = [8, 3, 16, 1, 26, 0, 32, requested, 40, 1, 48, 3, 48, 1];
            assert_eq!(
                exchange(&mut client, &mut sequence, 48, &edit).await?.code,
                1
            );
            let query = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
            let view: serde_json::Value = serde_json::from_str(&query.view)?;
            let entry = &view["entries"][0];
            assert_eq!(entry["icon"], stored);
            assert_eq!(entry["notify"], true);
            assert_eq!(entry["groups"], serde_json::json!([1, 3]));
        }

        // Crystal 201189f8 src/creatures/players/vip/player_vip.cpp:26-46.
        // The three built-in IDs precede five available custom group IDs.
        for (number, name) in (4..=8).zip(["Zulu", "Alpha", "Raids", "Hunts", "Teams"]) {
            let group = vip::Request {
                operation: vip::Operation::GroupAdd,
                number: 0,
                text: name.to_owned(),
                icon: 0,
                notify: false,
                groups: Vec::new(),
            };
            let (kind, payload) = vip::encode_request(&group).map_err(debug)?;
            let added = exchange(&mut client, &mut sequence, kind, &payload).await?;
            assert_eq!((added.code, added.number), (1, number));
        }
        let full = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
        let view: serde_json::Value = serde_json::from_str(&full.view)?;
        assert_eq!(
            view["groups"],
            serde_json::json!([
                {"group": 4, "name": "Zulu"},
                {"group": 5, "name": "Alpha"},
                {"group": 6, "name": "Raids"},
                {"group": 7, "name": "Hunts"},
                {"group": 8, "name": "Teams"},
            ])
        );
        let excess = exchange(&mut client, &mut sequence, 48, b"\x08\x04\x1a\x05Extra").await?;
        assert_eq!((excess.code, excess.number, excess.wait), (5, 0, 0));
        let after = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
        assert_eq!(after.view, full.view);
        // Crystal 201189f8 src/creatures/players/vip/player_vip.cpp:32-39,82-85.
        // Seed the historical portion, then exercise the last available slot on the wire.
        let account = characters::uuid(id(40));
        for number in 2..=101 {
            let name = boundary_contact_name(number);
            let character = characters::sid(900 + number, 1);
            characters::historical_character(
                &harness.pool,
                900 + number,
                crate::domain::CharacterId::from_bytes(character).map_err(debug)?,
                characters::sid(900 + number, 2),
                id(42),
                &name,
            )
            .await?;
            if number < 100 {
                sqlx::query("INSERT INTO game_vip_entries(account_id, world_id, character_id, entry_no) VALUES($1::uuid, $2::uuid, $3::uuid, $4)")
                    .bind(&account).bind(&world).bind(characters::uuid(character)).bind(i64::from(number))
                    .execute(&harness.pool).await?;
            }
        }
        sqlx::query("UPDATE game_vip_lists SET next_entry_no=100, rate_tokens=20 WHERE account_id=$1::uuid AND world_id=$2::uuid")
            .bind(&account).bind(&world).execute(&harness.pool).await?;
        for (number, expected) in [(100, (1, 100, 0)), (101, (4, 0, 0))] {
            let (kind, payload) = vip::encode_request(&vip::Request {
                operation: vip::Operation::Add,
                number: 0,
                text: boundary_contact_name(number),
                icon: 0,
                notify: false,
                groups: Vec::new(),
            })
            .map_err(debug)?;
            let added = exchange(&mut client, &mut sequence, kind, &payload).await?;
            assert_eq!((added.code, added.number, added.wait), expected);
        }
        let entries: Vec<(i64, String)> = sqlx::query_as("SELECT e.entry_no, r.name FROM game_vip_entries e JOIN game_character_roots r USING(character_id) WHERE e.account_id=$1::uuid AND e.world_id=$2::uuid AND e.entry_no>=99 ORDER BY e.entry_no")
            .bind(&account).bind(&world).fetch_all(&harness.pool).await?;
        assert_eq!(
            entries,
            [
                (99, boundary_contact_name(99)),
                (100, boundary_contact_name(100))
            ]
        );
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_vip_entries WHERE account_id=$1::uuid AND world_id=$2::uuid",
        )
        .bind(&account)
        .bind(&world)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(count, 100);
        let before = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
        let mut presence_session = admitted;
        presence_session.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 7, 43, 258])
                .ok_or("VIP presence offer")?;
        assert!(owner.states.chat.relay().is_none());
        let refused = owner
            .vip_command(presence_session, sequence + 1, 48, &[8, 2, 16, 1])
            .await
            .ok_or("typed unavailable observation refusal")?;
        let refused = vip::decode_result(&refused).map_err(debug)?;
        assert_eq!((refused.code, refused.number, refused.wait), (9, 0, 0));
        assert!(refused.view.is_empty());
        let after = exchange(&mut client, &mut sequence, 50, &[8, 12]).await?;
        assert_eq!(after.view, before.view);
        assert_eq!(after.revision, refused.revision);
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let outcome = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::try_join!(serving, driving)
    })
    .await;
    outcome??;
    Ok(())
}

fn boundary_contact_name(number: u32) -> String {
    let first = char::from(b'A' + u8::try_from(number / 26).unwrap_or_default());
    let last = char::from(b'a' + u8::try_from(number % 26).unwrap_or_default());
    format!("Contact {first}{last}")
}

async fn exchange(
    client: &mut DuplexStream,
    sequence: &mut u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<vip::ResultView> {
    let command_id = *sequence;
    *sequence += 1;
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = read_live_frame(client, 1).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                (reply.command_id, reply.status),
                (command_id, CommandStatus::Accepted)
            );
            return vip::decode_result(reply.payload).map_err(|error| debug(error).into());
        }
    }
}
