//! Captures the real domain-14 payload that exposes a carried container's capacity and entries.

use super::*;
use oteryn_protocol_oteryn::container_tree as wire;
use std::num::NonZeroU64;

fn visible(views: &wire::ContainerViews) -> String {
    let mut output = String::new();
    for view in &views.views {
        output.push_str(&format!(
            "view {} {} {} {}\n",
            view.view_id,
            view.container_handle,
            view.parent_handle.map_or(0, NonZeroU64::get),
            view.capacity
        ));
        for entry in &view.entries {
            output.push_str(&format!(
                "item {} {} {}\n",
                entry.handle, entry.item_definition_ref, entry.count
            ));
        }
    }
    output
}

fn capture(snapshot: &[u8], update: &[u8], revisions: &str, expected: &str) {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    let result = (|| -> TestResult {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        let directory = Path::new(&directory).canonicalize()?;
        if !directory.starts_with(root) {
            return Err("E2E_ALL_CAPTURE_DIR must be inside the Game worktree".into());
        }
        std::fs::write(directory.join("i01-snapshot.bin"), snapshot)?;
        std::fs::write(directory.join("i01-update.bin"), update)?;
        std::fs::write(directory.join("i01-revisions.txt"), revisions)?;
        std::fs::write(directory.join("i01-expected.txt"), expected)?;
        Ok(())
    })();
    if let Err(error) = result {
        evidence(&format!("I01_CLIENT_CAPTURE_WRITE_ERROR error={error}"));
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_world(clients, 0xc1).await?;
    let backpack = client
        .inventory()
        .and_then(|inventory| inventory.main_backpack)
        .ok_or("I01 client capture starter backpack absent")?;
    let snapshot = client
        .session_mut()
        .gated_snapshot(wire::STATE_DOMAIN_CONTAINER_VIEWS)
        .ok_or("I01 client capture container snapshot absent")?
        .clone();
    let payload = wire::encode_container_view_intent(&wire::ContainerViewIntent::Open {
        handle: backpack.handle,
        replace_view: None,
    })
    .map_err(|error| format!("I01 container intent encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_CONTAINER_TREE_V1,
            wire::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || wire::decode_container_view_result(&reply.payload)
            .map_err(|error| format!("I01 container result decode: {error:?}"))?
            != wire::ContainerViewOutcome::Opened
    {
        return Err("I01 starter backpack open refused".into());
    }
    let update = client
        .session_mut()
        .read_gated_delta(
            wire::STATE_DOMAIN_CONTAINER_VIEWS,
            wire::DELTA_TYPE_CONTAINER_VIEWS_V1,
        )
        .await?;
    let views = selected_container_views(client.selected_capabilities(), &update.payload)
        .map_err(|error| format!("I01 container update decode: {error:?}"))?;
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/items/definitions/items-16000-16499.json"
    )))?;
    let backpack_capacity = definitions["records"]
        .as_array()
        .and_then(|records| {
            records.iter().find(|record| {
                record["definition"]["identity"]["key"] == "oteryn:item.tibia.i2854"
            })
        })
        .and_then(|record| {
            record["definition"]["semantics"]["container"]["value"]["capacity"]["value"].as_u64()
        })
        .ok_or("I01 starter backpack definition has no authored capacity")?;
    let root = views
        .views
        .iter()
        .find(|view| view.container_handle == backpack.handle)
        .ok_or("I01 opened starter backpack missing from the visible container update")?;
    if root.parent_handle.is_some() || u64::from(root.capacity) != backpack_capacity {
        return Err(format!(
            "I01 starter backpack should be a root view with capacity {backpack_capacity}: {root:?}"
        )
        .into());
    }
    let expected = visible(&views);
    capture(
        &snapshot.payload,
        &update.payload,
        &format!(
            "{} {} {} {}",
            snapshot.revision, update.base_revision, update.new_revision, update.server_sequence
        ),
        &expected,
    );
    evidence(&format!(
        "e2e_all scenario=I01.client status=PASS evidence=domain-14-real-payload;{}",
        expected.replace([' ', '\n'], "_")
    ));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::indexed_timeout(Duration::from_secs(30), verdict::observe(journey(clients))).await;
    if let Err(error) = result.unwrap_or_else(|_| Err("I01 client capture timeout".into())) {
        evidence(&format!(
            "e2e_all scenario=I01.client status=FAIL evidence={}",
            error.to_string().replace([' ', '\n'], "_")
        ));
    }
}
