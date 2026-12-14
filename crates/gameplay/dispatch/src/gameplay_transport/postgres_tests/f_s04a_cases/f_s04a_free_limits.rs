use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::guild_chat_fixture::{historical_character, sid, uuid};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::vip::{self, Operation, Request};
use serde_json::json;

#[test]
fn free_vip_list_accepts_contact_twenty_and_refuses_contact_twenty_one_and_custom_groups()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "free VIP limits thread panicked")??;
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "s04a_free_limits", true, false).await?;
    let result = exercise(&h).await;
    h.cleanup().await?;
    result?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED free_vip_list_accepts_contact_twenty_and_refuses_contact_twenty_one_and_custom_groups"
    );
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    assert!(owner.premium_coordinator.is_none());
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[43])
            .ok_or("VIP offer")?;
    let mut item_fence = fence(1)?.item_fence();
    item_fence.character_lease_generation = 2;
    admitted.item_fence = Some(item_fence);

    // Crystal 201189f8 src/creatures/players/vip/player_vip.cpp:32-46,82-86.
    // https://tibia.fandom.com/wiki/VIP_List also documents the 20/100 contact caps
    // and reserves custom group creation for Premium.
    let account = uuid(id(40));
    let world = uuid(id(42));
    sqlx::query("INSERT INTO game_vip_lists(account_id,world_id,next_entry_no) VALUES($1::uuid,$2::uuid,20)")
        .bind(&account).bind(&world).execute(&h.pool).await?;
    for number in 1_u8..=21 {
        let character = sid(500 + u32::from(number), 1);
        historical_character(
            &h.pool,
            500 + u32::from(number),
            crate::domain::CharacterId::from_bytes(character).map_err(debug)?,
            sid(500 + u32::from(number), 2),
            id(42),
            &contact_name(number),
        )
        .await?;
        if number < 20 {
            sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no) VALUES($1::uuid,$2::uuid,$3::uuid,$4)")
                .bind(&account).bind(&world).bind(uuid(character)).bind(i64::from(number))
                .execute(&h.pool).await?;
        }
    }
    let mut command_id = admitted.continuity.next_command_id;
    for (operation, name, expected) in [
        (Operation::Add, contact_name(20), (1, 20, 0)),
        (Operation::Add, contact_name(21), (4, 0, 0)),
        (Operation::GroupAdd, "Friends of Alice".into(), (5, 0, 0)),
    ] {
        let (kind, payload) = vip::encode_request(&Request {
            operation,
            number: 0,
            text: name,
            icon: 0,
            notify: false,
            groups: Vec::new(),
        })
        .map_err(debug)?;
        let reply = owner
            .vip_command(admitted, command_id, kind, &payload)
            .await
            .ok_or("VIP boundary response")?;
        command_id += 1;
        let reply = vip::decode_result(&reply).map_err(debug)?;
        assert_eq!(
            (reply.code, reply.number, reply.wait),
            expected,
            "{operation:?}"
        );
        assert!(reply.view.is_empty());
    }
    let query = owner
        .vip_command(admitted, command_id, 50, &[8, 12])
        .await
        .ok_or("VIP query")?;
    let query = vip::decode_result(&query).map_err(debug)?;
    assert_eq!(query.code, 1);
    let view: serde_json::Value = serde_json::from_str(&query.view)?;
    let entries = view["entries"].as_array().ok_or("projected contacts")?;
    assert_eq!(entries.len(), 20);
    // Crystal's storage query has no ORDER BY (src/io/iologindata.cpp:375-377).
    // The Oteryn wire view has stable list-local ordering independently of names.
    for (number, entry) in (1_u8..=20).zip(entries) {
        assert_eq!(
            (entry["entry"].clone(), entry["name"].clone()),
            (json!(number), json!(contact_name(number)))
        );
    }
    assert_eq!(view["groups"], json!([]));
    assert_eq!(view["next_entry"], 0);
    Ok(())
}

fn contact_name(number: u8) -> String {
    format!("Contact {}", char::from(b'Z' - number))
}
