//! E12's scoped hireling projection, Banker service, and lamp transitions.
use super::super::*;
use super::hireling_food_readback::{MEAL, OwnedHouse};
use super::{management_command, talk};
use crate::foundation::GameSessionId;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef};
use oteryn_protocol_oteryn::appearance::Look;
use oteryn_protocol_oteryn::hireling::{self, management as wire};
use sqlx::{PgConnection, Row};

pub(super) async fn summon_and_outfit(
    db: &mut PgConnection,
    client: &mut DevClientSession,
    world: &BundleWorld,
    house: &OwnedHouse,
    listed: &wire::Entry,
) -> TestResult<(wire::Entry, EntityRef)> {
    let inactive = owned_inactive_entry(db, client).await?;
    if listed != &inactive {
        return Err("initial List contradicted the durable inactive hireling".into());
    }
    let initial_lamp = inbox_lamp(db, client, &inactive.hireling).await?;
    let position = house.summon_tile(db, client, world).await?;
    require_projection_empty(client).await?;
    let (x, y, floor) = position;
    let response = client
        .session_mut()
        .settled_reply(
            hireling::CAPABILITY_HIRELING_V1,
            hireling::COMMAND_TYPE_HIRELING,
            &hireling::Request::Summon { x, y, floor }.encode(),
        )
        .await?;
    if response.status != CommandStatus::Accepted
        || hireling::decode_reply(&response.payload) != Some(true)
    {
        return Err(format!("summon failed: {response:?}").into());
    }
    let mut active = wire::Entry {
        position: Some(position),
        ..inactive
    };
    require_entry(client, &active).await?;
    let npc = projected_npc(client, &active).await?;
    let used_lamp = placed_lamp(
        db,
        client.join_snapshot().game_session_id,
        response.command_id,
        &house.row.house,
        &active,
    )
    .await?;
    if used_lamp != initial_lamp {
        return Err("summon did not burn the exact owned Inbox lamp at the planned tile".into());
    }
    evidence("E12_CHECK owned-lamp-burn-and-exact-summon-placement PASS");

    // Citizen is always entitled. Both look tables follow Crystal 201189f8
    // data/libs/systems/hireling.lua and the server's allows_outfit.
    let look_type = if active.sex == 2 { 1107 } else { 1108 };
    let colors = if active.colors == [1, 2, 3, 4] {
        [5, 6, 7, 8]
    } else {
        [1, 2, 3, 4]
    };
    let request = wire::Request::Outfit {
        hireling: active.hireling,
        look_type,
        colors,
    };
    require_management(client, request, wire::Reply::Committed).await?;
    active.look_type = look_type;
    active.colors = colors;
    require_entry(client, &active).await?;
    if projected_npc(client, &active).await? != npc {
        return Err("changing the outfit replaced the live hireling actor".into());
    }

    let unowned =
        unowned_look(&active).ok_or("no valid unowned dress to test the outfit refusal")?;
    require_management(
        client,
        wire::Request::Outfit {
            hireling: active.hireling,
            look_type: unowned,
            colors,
        },
        wire::Reply::Refused(wire::Refusal::OutfitNotOwned),
    )
    .await?;
    require_entry(client, &active).await?;
    if projected_npc(client, &active).await? != npc {
        return Err("refusing an unowned outfit changed the live hireling actor".into());
    }
    evidence("E12_CHECK entitled-outfit-and-unowned-refusal PASS");
    Ok((active, npc))
}

async fn owned_inactive_entry(
    db: &mut PgConnection,
    client: &DevClientSession,
) -> TestResult<wire::Entry> {
    let rows = sqlx::query(
        "SELECT uuid_send(h.hireling_id) AS id, h.name, h.sex, h.look_type, h.colors,
                ARRAY(SELECT entitlement_id FROM game_hireling_entitlements
                      WHERE character_id=h.owner_character_id) AS entitlements
         FROM game_durability_reconnect_sessions s
         JOIN game_house_hirelings h ON h.owner_character_id=s.character_id AND h.world_id=s.world_id
         WHERE s.game_session_id=encode($1,'hex')::uuid AND NOT h.active LIMIT 2",
    )
    .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
    .fetch_all(db)
    .await?;
    let [row] = rows.as_slice() else {
        return Err("expected one durably owned inactive hireling".into());
    };
    let (mut skills, mut outfits) = (0, 0);
    for entitlement in row.try_get::<Vec<i16>, _>("entitlements")? {
        match entitlement {
            1001..=1004 => skills |= 1 << (entitlement - 1001),
            2001..=2009 => outfits |= 1 << (entitlement - 2001),
            _ => return Err(format!("unknown hireling entitlement {entitlement}").into()),
        }
    }
    Ok(wire::Entry {
        hireling: row
            .try_get::<Vec<u8>, _>("id")?
            .try_into()
            .map_err(|_| "hireling ID length")?,
        name: row.try_get("name")?,
        sex: u8::try_from(row.try_get::<i16, _>("sex")?)?,
        look_type: u16::try_from(row.try_get::<i32, _>("look_type")?)?,
        colors: row
            .try_get::<Vec<u8>, _>("colors")?
            .try_into()
            .map_err(|_| "hireling colors length")?,
        skills,
        outfits,
        position: None,
    })
}

fn unowned_look(entry: &wire::Entry) -> Option<u16> {
    // house_hireling/model.rs::allows_outfit, in 2001..=2009 entitlement bit order.
    let options = [
        (1109, 1110),
        (1113, 1114),
        (1115, 1116),
        (1111, 1112),
        (1117, 1118),
        (1129, 1130),
        (1131, 1132),
        (1123, 1124),
        (1125, 1126),
    ];
    options
        .into_iter()
        .enumerate()
        .find(|(bit, _)| entry.outfits & (1 << bit) == 0)
        .map(|(_, (female, male))| if entry.sex == 2 { female } else { male })
}

async fn require_management(
    client: &mut DevClientSession,
    request: wire::Request,
    expected: wire::Reply,
) -> TestResult<u64> {
    let (command, status, reply) = management_command(client, request)
        .await
        .map_err(Box::new)?;
    if status != CommandStatus::Accepted || reply.as_ref() != Some(&expected) {
        return Err(
            format!("{request:?} did not return {expected:?}: {status:?}/{reply:?}").into(),
        );
    }
    Ok(command)
}

pub(super) async fn require_entry(
    client: &mut DevClientSession,
    expected: &wire::Entry,
) -> TestResult {
    let (_, status, reply) = management_command(client, wire::Request::List)
        .await
        .map_err(Box::new)?;
    if !same_hireling(status, reply.as_ref(), expected) {
        return Err(format!(
            "List did not return the expected hireling: {status:?}/{reply:?}, expected {expected:?}"
        )
        .into());
    }
    Ok(())
}

fn same_hireling(
    status: CommandStatus,
    reply: Option<&wire::Reply>,
    expected: &wire::Entry,
) -> bool {
    status == CommandStatus::Accepted
        && matches!(reply, Some(wire::Reply::State(entries)) if entries.as_slice() == std::slice::from_ref(expected))
}

pub(in super::super) async fn projected_npc(
    client: &mut DevClientSession,
    expected: &wire::Entry,
) -> TestResult<EntityRef> {
    let (_, status, reply) = management_command(client, wire::Request::Projection)
        .await
        .map_err(Box::new)?;
    let Some(wire::Reply::Projection(bindings)) = reply else {
        return Err("missing management projection".into());
    };
    let [binding] = bindings.as_slice() else {
        return Err("expected one live hireling binding".into());
    };
    if status != CommandStatus::Accepted || binding.hireling != expected.hireling {
        return Err("management projection returned the wrong hireling".into());
    }
    let (x, y, floor) = expected
        .position
        .ok_or("expected an active hireling position")?;
    let position = ActorPosition {
        x: x.into(),
        y: y.into(),
        floor: floor.into(),
    };
    let look = Look::Outfit {
        look_type: expected.look_type.into(),
        colours: expected.colors.map(u16::from),
        addons: 0,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        if client
            .session_mut()
            .visible_appearances()
            .iter()
            .any(|visible| {
                visible.entity.entity == binding.entity
                    && visible.entity.kind == EntityKind::Npc
                    && visible.entity.position == position
                    && visible
                        .entity
                        .display_name
                        .as_ref()
                        .and_then(|name| name.as_str().ok())
                        == Some(expected.name.as_str())
                    && visible.look.as_ref() == Some(&look)
            })
        {
            return Ok(binding.entity);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "NPC projection lacked the expected placement {position:?} and outfit {look:?}"
            )
            .into());
        }
        client.wait_for_events(remaining).await?;
    }
}

async fn require_projection_empty(client: &mut DevClientSession) -> TestResult {
    require_management(
        client,
        wire::Request::Projection,
        wire::Reply::Projection(Vec::new()),
    )
    .await?;
    Ok(())
}

pub(super) async fn bank_and_cook(
    db: &mut PgConnection,
    client: &mut DevClientSession,
    house: &str,
    hireling: [u8; 16],
    npc: EntityRef,
) -> TestResult<u64> {
    const DEPOSIT: i64 = 10;
    let session = client.join_snapshot().game_session_id;
    let before: i64 = sqlx::query_scalar(
        "SELECT COALESCE(b.balance,0) FROM game_durability_reconnect_sessions s
         LEFT JOIN game_account_bank_balances b USING(account_id,world_id)
         WHERE s.game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&mut *db)
    .await?;
    talk(client, npc, "hi").await?;
    require_line(
        client,
        npc,
        "bank",
        "What can I do for you and your bank business?",
    )
    .await?;
    require_line(
        client,
        npc,
        "balance",
        &format!("Your account balance is {before} gold."),
    )
    .await?;
    require_line(
        client,
        npc,
        &format!("deposit {DEPOSIT} gold"),
        &format!("Do you want to deposit {DEPOSIT} gold?"),
    )
    .await?;
    let command = require_line(
        client,
        npc,
        "yes",
        &format!("You have deposited {DEPOSIT} gold."),
    )
    .await?;
    let after = before.checked_add(DEPOSIT).ok_or("bank balance overflow")?;
    let deposited: bool = sqlx::query_scalar(
        "SELECT EXISTS(
           SELECT 1 FROM game_npc_bank_confirmations c
           JOIN game_account_bank_operations o USING(operation_occurrence_id)
           JOIN game_account_bank_entries e USING(transaction_id)
           JOIN game_account_bank_balances b ON b.account_id=e.account_id AND b.world_id=e.world_id
           WHERE c.game_session_id=encode($1,'hex')::uuid AND c.command_id=$2::text::numeric
             AND c.completed AND o.source_house_key=$3 AND o.source_hireling_id=encode($4,'hex')::uuid
             AND o.kind=1 AND o.outcome=0 AND o.amount=$5 AND e.kind=1
             AND e.balance_before=$6 AND e.balance_after=$7 AND b.balance=$7
         )",
    ).bind(session.as_bytes().as_slice()).bind(command.to_string()).bind(house)
      .bind(hireling.as_slice()).bind(DEPOSIT).bind(before).bind(after).fetch_one(db).await?;
    if !deposited {
        return Err("hireling Banker did not commit the exact confirmed deposit".into());
    }
    require_line(
        client,
        npc,
        "balance",
        &format!("Your account balance is {after} gold."),
    )
    .await?;
    evidence("E12_CHECK scoped-hireling-bank-deposit PASS");

    talk(client, npc, "hi").await?;
    require_line(
        client,
        npc,
        "food",
        "A surprise costs 15000 gold; a specific meal costs 90000 gold. Which would you like?",
    )
    .await?;
    require_line(client, npc, "specific", "Choose chilli con carniphila, svargrond salmon filet, carrion casserole, consecrated beef, roasted wyvern wings, carrot pie, tropical marinated tiger, or delicatessen salad.").await?;
    require_line(
        client,
        npc,
        MEAL,
        "Your meal has been delivered to your Inbox.",
    )
    .await
}

async fn require_line(
    client: &mut DevClientSession,
    npc: EntityRef,
    text: &str,
    expected: &str,
) -> TestResult<u64> {
    let (command, reply) = talk(client, npc, text).await?;
    if !matches!(reply.lines.as_slice(), [line] if line == expected) {
        return Err(format!("talk {text} expected {expected:?}, got {:?}", reply.lines).into());
    }
    Ok(command)
}

pub(super) async fn dismiss(
    db: &mut PgConnection,
    client: &mut DevClientSession,
    house: &str,
    active: wire::Entry,
    npc: EntityRef,
) -> TestResult<(wire::Entry, Vec<u8>)> {
    let request = wire::Request::ReturnToLamp {
        hireling: active.hireling,
    };
    let command = require_management(client, request, wire::Reply::Committed).await?;
    let (x, y, floor) = active.position.ok_or("missing planned return position")?;
    let returned: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(lamp_item_instance_id) FROM game_hireling_lamp_transitions
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND kind=2
           AND house_key=$3 AND hireling_id=encode($4,'hex')::uuid AND (x,y,floor)=($5,$6,$7)",
    )
    .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
    .bind(command.to_string())
    .bind(house)
    .bind(active.hireling.as_slice())
    .bind(i32::from(x))
    .bind(i32::from(y))
    .bind(-i16::from(floor))
    .fetch_optional(&mut *db)
    .await?
    .ok_or("missing native lamp return receipt")?;
    let inactive = wire::Entry {
        position: None,
        ..active
    };
    require_dismissed(db, client, &inactive, &returned).await?;
    if client
        .world_entities()
        .ok_or("missing world entities after return")?
        .iter()
        .any(|entity| entity.entity == npc)
    {
        return Err("the summoned NPC was still visible after returning its lamp".into());
    }
    let refused = require_management(
        client,
        request,
        wire::Reply::Refused(wire::Refusal::NotActive),
    )
    .await?;
    let minted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_hireling_lamp_transitions
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND kind=2)",
    )
    .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
    .bind(refused.to_string())
    .fetch_one(&mut *db)
    .await?;
    if minted {
        return Err("repeated return minted another lamp".into());
    }
    require_dismissed(db, client, &inactive, &returned).await?;
    evidence("E12_CHECK returned-lamp-and-repeated-return-refusal PASS");
    Ok((inactive, returned))
}

pub(super) async fn require_dismissed(
    db: &mut PgConnection,
    client: &mut DevClientSession,
    entry: &wire::Entry,
    lamp: &[u8],
) -> TestResult {
    require_entry(client, entry).await?;
    require_projection_empty(client).await?;
    if owned_inactive_entry(db, client).await? != *entry {
        return Err("inactive hireling did not durably retain its exact outfit".into());
    }
    if client
        .world_entities()
        .ok_or("missing world entities for inactive hireling readback")?
        .iter()
        .any(|entity| {
            entity.kind == EntityKind::Npc
                && entity
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    == Some(entry.name.as_str())
        })
    {
        return Err("inactive hireling still has a visible NPC".into());
    }
    if inbox_lamp(db, client, &entry.hireling).await? != lamp {
        return Err("inactive hireling did not retain its returned Inbox lamp".into());
    }
    Ok(())
}

async fn inbox_lamp(
    db: &mut PgConnection,
    client: &DevClientSession,
    hireling: &[u8; 16],
) -> TestResult<Vec<u8>> {
    let lamps: Vec<(Vec<u8>, bool)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), h.lamp_item_instance_id IS NOT DISTINCT FROM i.item_instance_id AND item.quantity=1
         FROM game_durability_reconnect_sessions s
         JOIN game_house_hirelings h ON h.owner_character_id=s.character_id AND h.world_id=s.world_id
         JOIN game_item_character_inbox_locations i ON i.character_id=s.character_id AND i.world_id=s.world_id
         JOIN game_item_instances item ON item.item_instance_id=i.item_instance_id AND item.world_id=i.world_id
         WHERE s.game_session_id=encode($1,'hex')::uuid AND h.hireling_id=encode($2,'hex')::uuid
           AND NOT h.active AND item.definition_production_key=$3 AND item.lifecycle=1
         LIMIT 2",
    ).bind(client.join_snapshot().game_session_id.as_bytes().as_slice()).bind(hireling.as_slice())
      .bind(crate::durability::house_hireling::HIRELING_LAMP_KEY).fetch_all(db).await?;
    let [(lamp, true)] = lamps.as_slice() else {
        return Err("expected exactly one live Inbox lamp bound to the inactive hireling".into());
    };
    Ok(lamp.clone())
}

async fn placed_lamp(
    db: &mut PgConnection,
    session: GameSessionId,
    command: u64,
    house: &str,
    active: &wire::Entry,
) -> TestResult<Vec<u8>> {
    let (x, y, floor) = active.position.ok_or("missing planned summon position")?;
    Ok(sqlx::query_scalar(
        "SELECT uuid_send(t.lamp_item_instance_id) FROM game_hireling_lamp_transitions t
         JOIN game_item_use_records u ON u.transaction_id=t.transaction_id
           AND u.source_item_instance_id=t.lamp_item_instance_id
         WHERE t.game_session_id=encode($1,'hex')::uuid AND t.command_id=$2::text::numeric
           AND t.house_key=$3 AND t.hireling_id=encode($4,'hex')::uuid AND t.kind=1
           AND (t.x,t.y,t.floor)=($5,$6,$7) AND u.source_quantity_after=0",
    )
    .bind(session.as_bytes().as_slice())
    .bind(command.to_string())
    .bind(house)
    .bind(active.hireling.as_slice())
    .bind(i32::from(x))
    .bind(i32::from(y))
    .bind(-i16::from(floor))
    .fetch_optional(db)
    .await?
    .ok_or("summon lacks a committed lamp burn at the planned tile")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e12_fresh_readback_requires_exact_hireling_outfit_and_placement() {
        let expected = wire::Entry {
            hireling: [1; 16],
            name: "Cook".into(),
            sex: 1,
            look_type: 1108,
            colors: [2, 3, 4, 5],
            skills: 2,
            outfits: 0,
            position: Some((100, 200, 7)),
        };
        let check = |entry| {
            same_hireling(
                CommandStatus::Accepted,
                Some(&wire::Reply::State(vec![entry])),
                &expected,
            )
        };
        assert!(check(expected.clone()));
        assert!(!check(wire::Entry {
            colors: [1, 3, 4, 5],
            ..expected.clone()
        }));
        assert!(!check(wire::Entry {
            hireling: [2; 16],
            ..expected.clone()
        }));
        assert!(!check(wire::Entry {
            position: None,
            ..expected.clone()
        }));
        assert!(!check(wire::Entry {
            position: Some((101, 200, 7)),
            ..expected.clone()
        }));
        assert!(!same_hireling(
            CommandStatus::Rejected,
            Some(&wire::Reply::State(vec![expected.clone()])),
            &expected
        ));
        assert!(!same_hireling(
            CommandStatus::DuplicateReplay,
            Some(&wire::Reply::State(vec![expected.clone()])),
            &expected
        ));
        let dismissed = wire::Entry {
            position: None,
            ..expected.clone()
        };
        assert!(same_hireling(
            CommandStatus::Accepted,
            Some(&wire::Reply::State(vec![dismissed.clone()])),
            &dismissed
        ));
        assert!(!same_hireling(
            CommandStatus::Accepted,
            Some(&wire::Reply::State(vec![expected.clone()])),
            &dismissed
        ));
        assert_eq!(unowned_look(&expected), Some(1110));
        assert_eq!(
            unowned_look(&wire::Entry {
                outfits: 1,
                ..expected
            }),
            Some(1114)
        );
    }
}
