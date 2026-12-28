//! A10: house access, transfer offers, furniture, mailbox delivery, and the unopened reward wall.
use super::*;
use full_row_g01::HOUSE;
use house::{HouseAclSelector, HouseDisposition};
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::house::{self as client_house, Action};
use oteryn_dev_client::client_runtime::house_transfer as transfer;
use oteryn_protocol_oteryn::{
    daily_reward as daily, house, house_move_out as notice, house_sale as sale,
};

const ROW: &str = "A10.full";
const PRICE: u64 = 200;
// HOUSE-OWNERSHIP-DISPOSITION active offer states.
const OFFERED: u8 = 1;
const ACCEPTED_OFFER: u8 = 2;
const CHECKS: &[&str] = &[
    "claim-before-opening-shrine",
    "drag-letter-to-mailbox",
    "second-post-exhausted",
    "read-delivered-letter",
    "move-out-invalid-window",
    "seller-offer-pending",
    "buyer-sees-incoming-terms",
    "buyer-accepts-and-escrows",
    "buyer-rejects-and-recovers-escrow",
    "unfunded-bid-refused",
    "uninvited-entry-refused",
    "door-list-readback",
    "subowner-list-readback",
    "move-after-house-access-revoked",
    "unwrap-kit-into-visible-furniture",
    "wrap-visible-furniture-back-into-kit",
];

#[derive(Default)]
struct Results {
    failures: Vec<String>,
    observed: std::collections::BTreeSet<String>,
}

impl Results {
    async fn step(&mut self, name: &'static str, run: impl Future<Output = TestResult>) {
        self.observed.insert(name.to_owned());
        // A step may hold a logout, a new login and the walk into the house.
        match verdict::indexed_timeout(Duration::from_secs(60), verdict::observe(run)).await {
            Ok(Ok(())) => evidence(&format!("A10_CHECK step={name} status=PASS")),
            Ok(Err(error)) => self.fail(name, &error.to_string()),
            Err(_) => self.fail(name, "timed-out"),
        }
    }

    fn fail(&mut self, name: &str, detail: &str) {
        self.observed.insert(name.to_owned());
        verdict::record_assertion(name);
        let detail = detail.split_whitespace().collect::<Vec<_>>().join("-");
        evidence(&format!(
            "A10_CHECK step={name} status=FAIL observed={detail}"
        ));
        self.failures.push(format!("{name}:{detail}"));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut results = Results::default();
    match verdict::indexed_timeout(
        Duration::from_secs(470),
        verdict::observe(journey(clients, &mut results)),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => results.fail("setup-or-release", &error.to_string()),
        Err(_) => results.fail("journey-budget", "timed-out"),
    }
    for name in CHECKS {
        if !results.observed.contains(*name) {
            results.fail(name, "prerequisite did not complete");
        }
    }
    let (status, detail) = if results.failures.is_empty() {
        ("PASS", "house-and-reward-visible-results".to_owned())
    } else {
        ("FAIL", results.failures.join("|"))
    };
    evidence(&format!(
        "e2e_all scenario={ROW} status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

pub(super) async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let reply = character_prep::command_unless_busy(client, capability, kind, payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("expected accepted command {kind}, got {reply:?}").into());
    }
    Ok(reply.payload)
}

async fn logout(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, results: &mut Results) -> TestResult {
    // Separate budgets keep a blocked house prerequisite from hiding the reward wall.
    results
        .step("claim-before-opening-shrine", async {
            let fixture =
                character_prep::dedicated_character(clients, "NODE_BOOT_G17_ACCOUNT").await?;
            let scoped = fixture.clients(clients);
            let mut client = connect_character(&scoped, 0xa0, 0).await?;
            let checked = unopened_reward(&mut client).await;
            let released = logout(&mut client, clients).await;
            checked.and(released)
        })
        .await;

    mail_steps(clients, results).await;

    let buyer = character_prep::dedicated_character(clients, "NODE_BOOT_E05_BUYER_ACCOUNT").await?;
    let (buyer_accounts, buyer_characters) = buyer.replace_slot(clients, 1)?;
    let accounts = [
        required("NODE_BOOT_G01_ACCOUNT")?,
        buyer_accounts[1].clone(),
    ];
    let characters = [
        full_row_g01::fixture_character(clients, &accounts[0]).await?,
        buyer_characters[1],
    ];
    let scoped = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let house = full_row_g01::authored_house()?;
    let rent = house["rent_gold"].as_u64().ok_or("missing authored rent")?;
    character_prep::declare_seeded(
        ROW,
        "settled G01 house, level 100 knight, Premium and buyer bank gold",
        "start at ownership and exercise the transfer, not auction settlement",
    );
    let entrance = TilePos {
        x: u16::try_from(
            house["entrance"]["x"]
                .as_u64()
                .ok_or("missing entrance x")?,
        )?,
        y: u16::try_from(
            house["entrance"]["y"]
                .as_u64()
                .ok_or("missing entrance y")?,
        )?,
        floor: -i8::try_from(
            house["entrance"]["z"]
                .as_u64()
                .ok_or("missing entrance z")?,
        )?,
    };
    let world = full_e2ef7::qualification_world(clients)?;
    full_row_g01::prepare_owned_house(&scoped).await?;
    full_row_g07::assign_fixture_scope(&scoped).await?;
    results
        .step("buyer-financing-fixture", async {
            character_prep::prepare_build(&scoped, 1, 100, "knight").await?;
            let deposit = rent + PRICE;
            full_row_e06::deposit_bank_gold(&scoped, 1, ROW, i64::try_from(deposit)?).await
        })
        .await;
    let start = character_prep::placement_start(world, entrance, |at| at == entrance)
        .ok_or("no authored walkable start near this house")?;
    for index in [0, 1] {
        character_prep::place_released_character(
            &scoped,
            index,
            ROW,
            start,
            "walk to the house entrance",
        )
        .await?;
    }
    let buyer_name = full_row_g26::character_name(&scoped, 1).await?;
    let mut owner = connect_character(&scoped, 0xa1, 0).await?;
    let mut peer = connect_character(&scoped, 0xa2, 1).await?;

    results
        .step("move-out-invalid-window", invalid_window(&mut owner))
        .await;
    sale_steps(results, &mut owner, &mut peer, &buyer_name, rent).await;
    results
        .step(
            "unfunded-bid-refused",
            unfunded_bid(&mut peer, clients.world),
        )
        .await;

    let town = house["town"]["key"]
        .as_str()
        .ok_or("missing authored town")?;
    results
        .step(
            "uninvited-entry-refused",
            full_e2ef4::keep_alive(&mut owner, uninvited_entry(&mut peer, world, entrance)),
        )
        .await;
    let door: [u16; 3] = serde_json::from_value(house["doors"][0].clone())?;
    let floor = i8::try_from(door[2])?;
    let door_list = HouseAclSelector::Door {
        x: door[0],
        y: door[1],
        floor,
    };
    results
        .step(
            "door-list-readback",
            replace_list(
                &mut owner,
                clients.world,
                town,
                door_list,
                vec![characters[1]],
            ),
        )
        .await;

    results
        .step(
            "subowner-list-readback",
            replace_list(
                &mut owner,
                clients.world,
                town,
                HouseAclSelector::Subowner,
                vec![characters[1]],
            ),
        )
        .await;
    results.step("move-after-house-access-revoked", async {
        use oteryn_protocol_oteryn::item_view::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WorldTilePosition};
        use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_item_move_refusal_detail};
        const ROPE: u32 = 3003;
        character_prep::declare_seeded(ROW, "one rope", "prove a denied house drop retains the carried item");
        character_prep::grant_item(&peer, ROPE, 1).await?;
        // A fixture item shows in the next admission, not in the open session.
        full_e2ef4::keep_alive(&mut owner, async {
            harness_support::seed_logout(&mut peer).await?;
            peer = connect_character(&scoped, 0xa2, 1).await?;
            enter_house(&mut peer, world, entrance).await
        })
        .await?;
        let rope = provisioning::item_reference(&provisioning::item_index()?, ROPE)?;
        let held = full_row_e09::item(&peer, rope)?;
        let position = peer.world_spatial().actor_position;
        full_e2ef4::keep_alive(&mut peer, async {
            replace_list(&mut owner, clients.world, town, door_list, Vec::new()).await?;
            replace_list(&mut owner, clients.world, town, HouseAclSelector::Subowner, Vec::new()).await
        })
        .await?;
        // The guest who is off the lists is put out of the house, and may not throw into it.
        character_prep::await_state(&mut peer, "revoked guest put out of the house", |client, _| {
            let scope = client.session_mut().activity_scope()?;
            matches!(scope.scope, oteryn_protocol_oteryn::activity_scope::ActivityScope::Channel { .. }).then_some(())
        }).await.map_err(|error| format!("{error}: stood at {position:?}"))?;
        let (moved, payload, _) = character_prep::move_item_unless_busy(&mut peer, &ItemMoveIntent {
            source: held.handle,
            destination: ItemMoveDestination::Ground(WorldTilePosition { x: position.x, y: position.y, floor: position.floor }),
        }).await?;
        let detail = split_item_move_refusal_detail(&payload).ok().and_then(|(_, detail)| detail);
        if moved.status != CommandStatus::Accepted || moved.outcome != ItemMoveOutcome::Rejected || !matches!(detail, Some(RefusalDetail::HouseItemMoveDenied | RefusalDetail::NotPossible))
            || full_row_e09::item(&peer, rope)? != held {
            return Err(format!("revoked guest drop must be refused with the original rope retained: {moved:?}, {detail:?}").into());
        }
        Ok(())
    }).await;
    results
        .step("peer-logout", logout(&mut peer, &scoped))
        .await;
    furniture_steps(results, &mut owner, &scoped, world, entrance).await;
    results
        .step("owner-logout", logout(&mut owner, &scoped))
        .await;
    Ok(())
}

async fn unopened_reward(client: &mut DevClientSession) -> TestResult {
    let before = accepted(
        client,
        daily::CAPABILITY_DAILY_REWARD_V2,
        daily::COMMAND_TYPE_DAILY_REWARD_QUERY,
        &[],
    )
    .await?;
    let wall = daily::DailyRewardWall::decode(&before)
        .map_err(|error| format!("wall decode: {error:?}"))?;
    if wall.claim_enabled || wall.claimed {
        return Err(format!("need a fresh unopened wall, got {wall:?}").into());
    }
    // Disposition 4 is Shrine Required for the physical route.
    let reply = character_prep::command_unless_busy(
        client,
        daily::CAPABILITY_DAILY_REWARD_V2,
        daily::COMMAND_TYPE_DAILY_REWARD_CLAIM,
        &[],
    )
    .await?;
    let after = accepted(
        client,
        daily::CAPABILITY_DAILY_REWARD_V2,
        daily::COMMAND_TYPE_DAILY_REWARD_QUERY,
        &[],
    )
    .await?;
    let expected = daily::DailyRewardResult {
        disposition: 4,
        transaction_id: None,
    }
    .encode()
    .map_err(|error| format!("claim encode: {error:?}"))?;
    if reply.status != CommandStatus::Rejected || reply.payload != expected || after != before {
        return Err(format!(
            "claim changed the unopened wall or returned the wrong refusal: {reply:?}"
        )
        .into());
    }
    Ok(())
}

async fn invalid_window(owner: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_command_refusal_detail};
    let payload = notice::encode_house_move_out_request(&notice::HouseMoveOutRequest {
        house: HOUSE.to_owned(),
        action: 1,
        due_at_unix_ms: 1,
    })
    .map_err(|error| format!("notice encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        owner,
        notice::CAPABILITY_HOUSE_MOVE_OUT_V1,
        notice::COMMAND_TYPE_HOUSE_MOVE_OUT,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Rejected
        || split_command_refusal_detail(&reply.payload).ok()
            != Some((&[][..], Some(RefusalDetail::InvalidNoticeWindow)))
    {
        return Err(
            format!("past move-out date must return InvalidNoticeWindow: {reply:?}").into(),
        );
    }
    Ok(())
}

pub(super) async fn sale_request(
    client: &mut DevClientSession,
    request: sale::HouseSaleRequest,
) -> TestResult<sale::HouseSaleReply> {
    let payload =
        sale::encode_request(&request).map_err(|error| format!("sale encode: {error:?}"))?;
    let payload = accepted(client, sale::CAPABILITY, sale::COMMAND, &payload).await?;
    sale::decode_reply(&payload).map_err(|error| format!("sale readback: {error:?}").into())
}

pub(super) fn sale_row(reply: &sale::HouseSaleReply) -> TestResult<&sale::HouseSaleRow> {
    reply
        .rows
        .iter()
        .find(|row| row.house == HOUSE)
        .ok_or_else(|| "house missing from transfer catalogue".into())
}

pub(super) async fn sale_catalogue(
    client: &mut DevClientSession,
) -> TestResult<sale::HouseSaleReply> {
    sale_request(client, sale::HouseSaleRequest::catalogue(String::new())).await
}

pub(super) fn sale_action(action: u8, revision: u64) -> sale::HouseSaleRequest {
    sale::HouseSaleRequest {
        action,
        house: HOUSE.to_owned(),
        expected_revision: revision,
        ..sale::HouseSaleRequest::catalogue(String::new())
    }
}

async fn sale_steps(
    results: &mut Results,
    owner: &mut DevClientSession,
    buyer: &mut DevClientSession,
    recipient: &str,
    rent: u64,
) {
    let mut due = None;
    let mut initial_balance = None;
    results
        .step("seller-offer-pending", async {
            let page = sale_catalogue(owner).await?;
            let mut offer = sale_action(3, sale_row(&page)?.revision);
            // A transfer is scheduled 1–30 days ahead. Use a two-day offset from world time.
            offer.due_at_unix_ms = page.now_unix_ms + 2 * 86_400_000;
            offer.price = PRICE;
            offer.recipient = recipient.to_owned();
            due = Some(offer.due_at_unix_ms);
            let reply = sale_request(owner, offer).await?;
            let row = sale_row(&reply)?;
            if row.transfer_state != OFFERED || row.recipient != recipient {
                return Err(format!("seller has no pending offer for {recipient}: {row:?}").into());
            }
            Ok(())
        })
        .await;
    results
        .step("buyer-sees-incoming-terms", async {
            let page = sale_catalogue(buyer).await?;
            let row = sale_row(&page)?;
            if row.transfer_state != OFFERED
                || row.price != PRICE
                || row.rent != rent
                || Some(row.due_at_unix_ms) != due
            {
                return Err(format!("incorrect incoming offer: {row:?}").into());
            }
            Ok(())
        })
        .await;
    results
        .step("buyer-accepts-and-escrows", async {
            let page = sale_catalogue(buyer).await?;
            let before = bank_gold(buyer).await?;
            initial_balance = Some(before);
            let accepted = sale_request(buyer, sale_action(5, sale_row(&page)?.revision)).await?;
            let after = bank_gold(buyer).await?;
            if sale_row(&accepted)?.transfer_state != ACCEPTED_OFFER
                || before.checked_sub(PRICE + rent) != Some(after)
            {
                return Err(format!(
                    "accepted offer did not hold price plus rent: {before}->{after}, {accepted:?}"
                )
                .into());
            }
            Ok(())
        })
        .await;
    results.step("buyer-rejects-and-recovers-escrow", async {
        let page = sale_catalogue(buyer).await?;
        let row = sale_row(&page)?;
        if row.transfer_state != ACCEPTED_OFFER {
            return Err("missing accepted offer prerequisite".into());
        }
        let buyer_page = sale_request(buyer, sale_action(6, row.revision)).await?;
        let seller_page = sale_catalogue(owner).await?;
        let refunded = bank_gold(buyer).await?;
        if sale_row(&buyer_page).is_ok() || sale_row(&seller_page)?.transfer_state != 0 || initial_balance != Some(refunded) {
            return Err(format!("offer still visible or escrow was not refunded: {buyer_page:?}, {seller_page:?}, balance={refunded}").into());
        }
        Ok(())
    }).await;
    if let Some(due) = due {
        results
            .step("close-test-transfer", async {
                let page = sale_catalogue(owner).await?;
                let row = sale_row(&page)?;
                if row.transfer_state == 0 {
                    return Ok(());
                }
                if row.recipient != recipient || row.due_at_unix_ms != due {
                    return Err("active transfer does not belong to this journey".into());
                }
                let released = sale_request(owner, sale_action(4, row.revision)).await?;
                if sale_row(&released)?.transfer_state != 0 {
                    return Err("test transfer remains active after cancellation".into());
                }
                Ok(())
            })
            .await;
    }
}

async fn read_list(
    client: &mut DevClientSession,
    world: [u8; 16],
    town: &str,
    selector: HouseAclSelector,
) -> TestResult<house::HouseAclSnapshot> {
    let request = house::encode_house_acl_read_query(
        world,
        town,
        &house::HouseAclRead {
            house: HOUSE.to_owned(),
            selector,
        },
    )
    .map_err(|error| format!("ACL read encode: {error:?}"))?;
    let payload = accepted(
        client,
        house::CAPABILITY_HOUSE_V1,
        house::COMMAND_TYPE_HOUSE_QUERY,
        &request,
    )
    .await?;
    house::decode_house_acl_snapshot(&payload)
        .map_err(|error| format!("ACL snapshot: {error:?}").into())
}

async fn house_action(
    client: &mut DevClientSession,
    world: [u8; 16],
    revision: u64,
    action: Action,
) -> TestResult<u64> {
    let request = client_house::mutation(world, HOUSE, revision, &action)?;
    let payload = accepted(client, request.capability, request.kind, &request.payload).await?;
    let (disposition, revision) = client_house::result(&payload)?;
    if disposition != HouseDisposition::Ok as u64 {
        return Err(format!("house action {action:?} returned disposition {disposition}").into());
    }
    Ok(revision)
}

async fn replace_list(
    client: &mut DevClientSession,
    world: [u8; 16],
    town: &str,
    list: HouseAclSelector,
    members: Vec<[u8; 16]>,
) -> TestResult {
    let before = read_list(client, world, town, list).await?;
    let action = match list {
        HouseAclSelector::Door { x, y, floor } => Action::Door {
            x,
            y,
            floor,
            revision: before.revision,
            members: members.clone(),
        },
        HouseAclSelector::Subowner => Action::Subowners(members.clone()),
        HouseAclSelector::Guest => Action::Guests(members.clone()),
    };
    let revision = house_action(client, world, before.revision, action).await?;
    let after = read_list(client, world, town, list).await?;
    if after.members != members || revision != after.revision || revision <= before.revision {
        return Err(format!("wrong saved list: {after:?}").into());
    }
    Ok(())
}

async fn approach(
    client: &mut DevClientSession,
    world: &BundleWorld,
    entrance: TilePos,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| at == entrance).ok_or("no path to authored entrance")?;
    walk(client, world, &path).await
}

async fn enter_house(
    client: &mut DevClientSession,
    world: &BundleWorld,
    entrance: TilePos,
) -> TestResult {
    if client
        .session_mut()
        .gated_snapshot(transfer::STATE_DOMAIN_HOUSE_SCOPE)
        .is_some()
    {
        return Ok(());
    }
    approach(client, world, entrance).await?;
    let request = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: HOUSE.to_owned(),
    })
    .map_err(|error| format!("house entry encode: {error:?}"))?;
    let reply = accepted(
        client,
        transfer::CAPABILITY_HOUSE_TRANSFER_V1,
        transfer::COMMAND_TYPE_HOUSE_TRANSFER,
        &request,
    )
    .await?;
    if transfer::decode_house_transfer_ack(&reply)
        .ok()
        .and_then(|ack| ack.house)
        .as_deref()
        != Some(HOUSE)
    {
        return Err("handoff did not reach the authored house".into());
    }
    Ok(())
}

async fn uninvited_entry(
    client: &mut DevClientSession,
    world: &BundleWorld,
    entrance: TilePos,
) -> TestResult {
    approach(client, world, entrance).await?;
    let position = client.world_spatial().actor_position;
    let session = client.join_snapshot().game_session_id;
    let payload = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: HOUSE.to_owned(),
    })
    .map_err(|error| format!("house entry encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        transfer::CAPABILITY_HOUSE_TRANSFER_V1,
        transfer::COMMAND_TYPE_HOUSE_TRANSFER,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Rejected
        || transfer::decode_house_transfer_refusal(&reply.payload)
            != Some(transfer::HouseTransferRefusal::NoAccess)
        || client.world_spatial().actor_position != position
        || client.join_snapshot().game_session_id != session
    {
        return Err(format!("uninvited visitor was not refused at the entrance: {reply:?}").into());
    }
    Ok(())
}

pub(super) async fn bank_gold(client: &mut DevClientSession) -> TestResult<u64> {
    use oteryn_protocol_oteryn::atelier::resources;
    let payload = accepted(
        client,
        resources::CAPABILITY_ATELIER_RESOURCES_V1,
        resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
        &resources::encode_query(),
    )
    .await?;
    Ok(resources::decode_reply(&payload)
        .map_err(|error| format!("bank balance decode: {error:?}"))?
        .bank_gold)
}

/// Where the walk from the town to the nearest `goal` tile ends.
fn walk_end(world: &BundleWorld, goal: impl Fn(TilePos) -> bool) -> Option<TilePos> {
    route(world, TOWN, goal)?
        .into_iter()
        .try_fold(TOWN, |at, direction| destination(world, at, direction))
}

async fn mail_steps(clients: &SeamClients<'_>, results: &mut Results) {
    use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
    let setup = verdict::indexed_timeout(Duration::from_secs(75), async {
        let recipient_name = full_row_g26::character_name(clients, 0).await?;
        let world = full_e2ef7::qualification_world(clients)?;
        let index = provisioning::item_index()?;
        let letter = provisioning::item_reference(&index, 3505)?;
        character_prep::declare_seeded(
            ROW,
            "two blank letters",
            "exercise mailbox drag and an immediate second posting",
        );
        // Both walks end where a player stands; the characters start a few steps before that.
        let (posting_box, _) = full_row_e09::mailbox(world, &index, TOWN)?;
        let beside_box = |at: TilePos| {
            at.floor == posting_box.floor
                && at
                    .x
                    .abs_diff(posting_box.x)
                    .max(at.y.abs_diff(posting_box.y))
                    <= 1
        };
        for (slot, purpose, end) in [
            (
                0,
                "walk to the depot locker",
                walk_end(world, |at| near_locker(world, at)),
            ),
            (1, "walk to the mailbox", walk_end(world, beside_box)),
        ] {
            let end = end.ok_or("no way from the town to the depot and the mailbox")?;
            let start = character_prep::placement_start(world, end, |at| at == end)
                .ok_or("no walkable start for the mail step")?;
            character_prep::place_released_character(clients, slot, ROW, start, purpose).await?;
        }
        let mut sender =
            character_prep::connect_world_with_items(clients, 0xa3, &[(3505, 2)]).await?;
        let mut recipient =
            full_e2ef4::keep_alive(&mut sender, connect_character(clients, 0xa4, 0)).await?;
        let locker = route(
            world,
            tile(recipient.world_spatial().actor_position)?,
            |at| near_locker(world, at),
        )
        .ok_or("mail recipient has no route to an authored depot locker")?;
        full_e2ef4::keep_alive(&mut sender, walk(&mut recipient, world, &locker)).await?;
        let initial = inbox_letters(&mut recipient).await?;
        let mut handles = sender
            .inventory()
            .ok_or("sender inventory absent")?
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == letter)
            .map(|entry| entry.handle);
        let first = handles.next().ok_or("first letter missing")?;
        let second = handles.next().ok_or("second letter missing")?;
        let session = uuid_text(sender.join_snapshot().game_session_id.as_bytes());
        let text = format!("{recipient_name}\nThais\nA10 delivery {session}.");
        full_row_e09::write(&mut sender, first.get(), text.clone()).await?;
        full_row_e09::write(
            &mut sender,
            second.get(),
            format!("{recipient_name}\nThais\nA10 second post {session}."),
        )
        .await?;
        let from = tile(sender.world_spatial().actor_position)?;
        let (mailbox, _) = full_row_e09::mailbox(world, &index, from)?;
        let path = route(world, from, |at| {
            at.floor == mailbox.floor && at.x.abs_diff(mailbox.x).max(at.y.abs_diff(mailbox.y)) <= 1
        })
        .ok_or("no route to the authored mailbox")?;
        full_e2ef4::keep_alive(&mut recipient, walk(&mut sender, world, &path)).await?;
        let balance = full_row_e09::units(&sender, letter);
        Ok::<_, Box<dyn std::error::Error>>((
            sender, recipient, mailbox, initial, first, second, text, letter, balance,
        ))
    })
    .await;
    let (mut sender, mut recipient, mailbox, initial, handle, second, text, letter, balance) =
        match setup {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                results.fail("drag-letter-to-mailbox", &error.to_string());
                results.fail("read-delivered-letter", "mail-setup-failed");
                results.fail("second-post-exhausted", "mail-setup-failed");
                return;
            }
            Err(_) => {
                results.fail("drag-letter-to-mailbox", "mail-setup-timed-out");
                results.fail("read-delivered-letter", "mail-setup-timed-out");
                results.fail("second-post-exhausted", "mail-setup-timed-out");
                return;
            }
        };
    let mut second_post = None;
    results
        .step("drag-letter-to-mailbox", async {
            let posted = full_row_e09::post(&mut sender, handle, mailbox).await?;
            if posted != ItemMoveOutcome::Moved {
                return Err(format!("mailbox drag: {posted:?}").into());
            }
            // Send immediately, before waiting for either client's publication. The
            // mailbox throttle is one second per sender, including a drag-to-post.
            second_post = Some(full_row_e09::post(&mut sender, second, mailbox).await);
            character_prep::await_state(&mut sender, "sender letter removed", |client, _| {
                (full_row_e09::units(client, letter).checked_add(1) == Some(balance)).then_some(())
            })
            .await?;
            let delivered = inbox_letters(&mut recipient).await?;
            if initial.checked_add(1) != Some(delivered) {
                return Err(format!(
                    "recipient stamped letters: {initial}->{delivered}, expected exactly one"
                )
                .into());
            }
            Ok(())
        })
        .await;
    results
        .step("second-post-exhausted", async {
            let outcome = second_post.ok_or("first post did not complete")??;
            if outcome != ItemMoveOutcome::Rejected
                || !sender.inventory().is_some_and(|inventory| {
                    inventory.entries.iter().any(|entry| entry.handle == second)
                })
            {
                return Err(format!(
                    "immediate second post must be refused and retain its letter: {outcome:?}"
                )
                .into());
            }
            Ok(())
        })
        .await;
    results
        .step("read-delivered-letter", read_letter(&mut recipient, &text))
        .await;
    results
        .step("mail-sender-logout", logout(&mut sender, clients))
        .await;
    results
        .step("mail-recipient-logout", logout(&mut recipient, clients))
        .await;
}

pub(super) async fn inbox_letters(client: &mut DevClientSession) -> TestResult<u32> {
    use oteryn_protocol_oteryn::depot_search as wire;
    const STAMPED_LETTER: u32 = 3506;
    let payload = wire::encode_request(wire::Request::Search {
        client_id: STAMPED_LETTER,
    })
    .map_err(|error| format!("Inbox letter search encode: {error:?}"))?;
    let bytes = accepted(
        client,
        wire::CAPABILITY_DEPOT_SEARCH_V1,
        wire::COMMAND_TYPE_DEPOT_SEARCH,
        &payload,
    )
    .await?;
    let reply = wire::decode_reply(&bytes)
        .map_err(|error| format!("Inbox letter search decode: {error:?}"))?;
    Ok(full_row_e09::inbox(&full_row_e09::search_readback(
        reply,
        STAMPED_LETTER,
    )?))
}

async fn read_letter(client: &mut DevClientSession, expected: &str) -> TestResult {
    // Before opening the Inbox, the sender supplied this exact address and message.
    // Earlier qualification mail can share the Inbox, so identify this letter by its inscription.
    match letter_texts(client)
        .await?
        .into_iter()
        .find(|(text, _)| text == expected)
    {
        Some((_, false)) => Ok(()),
        Some((_, true)) => Err("delivered stamped letter is writable".into()),
        None => Err("no stamped letter retained the submitted text".into()),
    }
}

/// The text of every stamped letter in the Inbox, and whether it can still be written on.
pub(super) async fn letter_texts(client: &mut DevClientSession) -> TestResult<Vec<(String, bool)>> {
    use oteryn_protocol_oteryn::{container_tree as tree, item_inscription as text};
    let opened = accepted(
        client,
        tree::CAPABILITY_INBOX_CONTAINER_V1,
        tree::COMMAND_TYPE_INBOX_CONTAINER_OPEN,
        &[],
    )
    .await?;
    if tree::decode_container_view_result(&opened).ok() != Some(tree::ContainerViewOutcome::Opened)
    {
        return Err(format!("open Inbox: {opened:?}").into());
    }
    let handles = character_prep::await_state(client, "stamped letter Inbox view", |client, _| {
        let views = client.session_mut().container_views()?;
        let handles: Vec<_> = views
            .views
            .iter()
            .flat_map(|view| &view.entries)
            .filter(|entry| entry.appearance_id == 3506)
            .map(|entry| entry.handle.get())
            .collect();
        (!handles.is_empty()).then_some(handles)
    })
    .await?;
    let mut texts = Vec::new();
    for item_handle in handles {
        let payload = text::Request { item_handle }
            .encode()
            .ok_or("letter read encode")?;
        let read = accepted(
            client,
            text::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
            text::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION,
            &payload,
        )
        .await?;
        let letter = text::Reply::decode(&read).ok_or("decode letter inscription")?;
        texts.push((letter.text, letter.writable));
    }
    Ok(texts)
}

const THAIS: &str = "oteryn:content.area.city.thais";

pub(super) async fn auction_row(
    client: &mut DevClientSession,
    world: [u8; 16],
    selected: impl Fn(&client_house::Row) -> bool,
) -> TestResult<client_house::Row> {
    let mut cursor = None;
    loop {
        let request = client_house::query(world, THAIS, cursor.as_deref())?;
        let bytes = accepted(client, request.capability, request.kind, &request.payload).await?;
        let page = client_house::page(&bytes)?;
        if let Some(row) = page.rows.into_iter().find(&selected) {
            return Ok(row);
        }
        cursor = page.cursor;
        if cursor.is_none() {
            return Err("house missing from the Thais catalogue".into());
        }
    }
}

async fn unfunded_bid(bidder: &mut DevClientSession, world: [u8; 16]) -> TestResult {
    let vacant = auction_row(bidder, world, |row| row.kind == 1 && row.state == 1).await?;
    let before = bank_gold(bidder).await?;
    // The bank balance ceiling also bounds the combined maximum bid and first rent.
    let maximum = sale::MAX_GOLD
        .checked_sub(vacant.rent)
        .ok_or("rent above gold ceiling")?;
    if maximum <= before {
        return Err("bidder fixture can fund the supposedly unfunded bid".into());
    }
    let command =
        client_house::mutation(world, &vacant.house, vacant.revision, &Action::Bid(maximum))?;
    let reply = character_prep::command_unless_busy(
        bidder,
        command.capability,
        command.kind,
        &command.payload,
    )
    .await?;
    let after = auction_row(bidder, world, |row| row.house == vacant.house).await?;
    if reply.status != CommandStatus::Accepted
        || client_house::result(&reply.payload)?.0 != HouseDisposition::InsufficientFunds as u64
        || after.state != 1
        || after.maximum.is_some()
        || bank_gold(bidder).await? != before
    {
        return Err(format!(
            "unfunded bid must leave house vacant and balance unchanged: {reply:?} / {after:?}"
        )
        .into());
    }
    Ok(())
}

// The shipped oven pair, HOUSE-ITEM-WIRE-1 (furniture 6355, reversible kit 6371).
pub(super) const KIT: u32 = 6371;
pub(super) const OVEN: u32 = 6355;

async fn furniture_steps(
    results: &mut Results,
    owner: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    entrance: TilePos,
) {
    use oteryn_protocol_oteryn::house_wrap as wrap;
    let mut installed = None;
    results
        .step("unwrap-kit-into-visible-furniture", async {
            character_prep::declare_seeded(
                ROW,
                "one oven construction kit",
                "exercise the reversible oven pair",
            );
            character_prep::grant_item(owner, KIT, 1).await?;
            // A fixture item shows in the next admission, not in the open session.
            harness_support::seed_logout(owner).await?;
            *owner = connect_character(clients, 0xa1, 0).await?;
            let kit = provisioning::item_reference(&provisioning::item_index()?, KIT)?;
            character_prep::await_state(owner, "carried oven kit", |owner, _| {
                full_row_e09::item(owner, kit).ok()
            })
            .await?;
            enter_house(owner, world, entrance).await?;
            installed = Some(install_oven(owner, world).await?);
            Ok(())
        })
        .await;
    results
        .step("wrap-visible-furniture-back-into-kit", async {
            let (item, position, oven, kit, before) =
                installed.ok_or("oven unwrap did not commit")?;
            let handle = furniture_at(owner, position, oven)
                .ok_or("placed oven is absent from the house map")?;
            let request = furniture_request(owner, wrap::Action::Wrap, None, Some(item)).await?;
            furniture_commit(owner, request, handle, position).await?;
            character_prep::await_state(
                owner,
                "oven removed and construction kit returned",
                |owner, _| {
                    let map = owner.session_mut().world_map_snapshot()?;
                    let tile = map.tiles.iter().find(|tile| tile.position == position)?;
                    (full_row_e09::units(owner, kit) == before
                        && tile.items.iter().all(|item| item.definition != oven))
                    .then_some(())
                },
            )
            .await
        })
        .await;
}

type Installed = (
    [u8; 16],
    ActorPosition,
    oteryn_protocol_oteryn::world_map::MapDefinition,
    std::num::NonZeroU32,
    u64,
);

/// Unwrap the carried oven kit on an empty house tile beside `owner`.
pub(super) async fn install_oven(
    owner: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<Installed> {
    use oteryn_protocol_oteryn::house_wrap as wrap;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let index = provisioning::item_index()?;
    let kit = provisioning::item_reference(&index, KIT)?;
    let oven = MapDefinition::Item(provisioning::item_reference(&index, OVEN)?);
    let before = full_row_e09::units(owner, kit);
    let at = owner.world_spatial().actor_position;
    let marker = world
        .facts()
        .house_id(tile(at)?)
        .ok_or("owner is not on an authored house cell")?;
    let map = owner
        .session_mut()
        .world_map_snapshot()
        .ok_or("missing house map")?;
    // The server places furniture only on a walkable cell.
    let here = tile(at)?;
    let walkable: Vec<_> = town_actions::CARDINAL_STEPS
        .into_iter()
        .filter_map(|step| destination(world, here, step))
        .collect();
    let position = map
        .tiles
        .iter()
        .filter(|cell| {
            cell.position != at
                && cell.position.floor == at.floor
                && cell.ground_speed != 0
                && cell
                    .position
                    .x
                    .abs_diff(at.x)
                    .max(cell.position.y.abs_diff(at.y))
                    == 1
                && cell.items.len() == 1
                && !cell.more
        })
        .find(|cell| {
            tile(cell.position).ok().is_some_and(|cell| {
                walkable.contains(&cell)
                    && world.facts().house_id(cell) == Some(marker)
                    && world.facts().house_door(cell, marker).is_none()
            })
        })
        .ok_or_else(|| {
            format!(
                "no empty neighbouring house tile for the oven at {here:?}; walkable={walkable:?}"
            )
        })?
        .position;
    // Handoff replaces session-local handles, so resolve the carried kit again.
    let handle = full_row_e09::item(owner, kit)?.handle;
    let request = furniture_request(owner, wrap::Action::Unwrap, Some(handle), None).await?;
    furniture_commit(owner, request, handle, position).await?;
    character_prep::await_state(owner, "unwrapped oven on selected tile", |owner, _| {
        let observed = full_row_e09::units(owner, kit).checked_add(1) == Some(before)
            && furniture_at(owner, position, oven).is_some();
        observed.then_some(())
    })
    .await?;
    Ok((request.item, position, oven, kit, before))
}

pub(super) fn furniture_at(
    client: &mut DevClientSession,
    position: ActorPosition,
    definition: oteryn_protocol_oteryn::world_map::MapDefinition,
) -> Option<oteryn_protocol_oteryn::item_view::ItemHandle> {
    use oteryn_protocol_oteryn::world_map::MapOrigin;
    let map = client.session_mut().world_map_snapshot()?;
    let cell = map.tiles.iter().find(|cell| cell.position == position)?;
    cell.items.iter().find_map(|item| match item.origin {
        MapOrigin::Handle(handle) if item.definition == definition => Some(handle),
        _ => None,
    })
}

pub(super) async fn furniture_request(
    client: &mut DevClientSession,
    action: oteryn_protocol_oteryn::house_wrap::Action,
    handle: Option<oteryn_protocol_oteryn::item_view::ItemHandle>,
    item: Option<[u8; 16]>,
) -> TestResult<oteryn_protocol_oteryn::house_wrap::Request> {
    use oteryn_protocol_oteryn::house_wrap as wrap;
    for page in 0..=252 {
        let query = wrap::encode_catalogue_query(page).ok_or("furniture catalogue page")?;
        let bytes = accepted(
            client,
            wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
            wrap::COMMAND_WRAP,
            &query,
        )
        .await?;
        let (catalogue, handles) = wrap::Catalogue::decode_with_handles(&bytes)
            .ok_or("furniture catalogue with handles")?;
        for (index, entry) in catalogue.entries.iter().enumerate() {
            if entry.action == action
                && item.is_none_or(|id| id == entry.item)
                && handle.is_none_or(|handle| handles.get(index) == Some(&Some(handle)))
            {
                return catalogue
                    .request(index)
                    .ok_or_else(|| "missing furniture request".into());
            }
        }
        if !catalogue.more {
            break;
        }
    }
    Err(format!("no {action:?} entry for the selected item").into())
}

pub(super) async fn furniture_commit(
    client: &mut DevClientSession,
    mut request: oteryn_protocol_oteryn::house_wrap::Request,
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
    position: ActorPosition,
) -> TestResult {
    use oteryn_protocol_oteryn::house_wrap as wrap;
    request.position = [position.x, position.y, i32::from(position.floor)];
    let bytes = accepted(
        client,
        wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
        wrap::COMMAND_WRAP,
        &request.encode_with_handle(handle),
    )
    .await?;
    if request
        .expected_revision
        .checked_add(1)
        .map(wrap::Reply::Committed)
        != wrap::Reply::decode(&bytes)
    {
        return Err(format!("unexpected furniture result: {bytes:?}").into());
    }
    Ok(())
}
