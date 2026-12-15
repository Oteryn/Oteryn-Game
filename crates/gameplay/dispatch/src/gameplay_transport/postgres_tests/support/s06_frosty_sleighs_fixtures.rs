use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

const ITEM: &str = "oteryn:item.tibia.i30192";
const NPC: &str = "oteryn:npc.frosty";
pub(super) const UPGRADES: &str = "qengine-rewards-frosty-upgrades";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    legacy_dialogue: bool,
) -> TestResult {
    use super::qengine_rewards_fixtures::talk;
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [NPC]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let item_fence = fence.item_fence();
    for nonce in 8200..8203 {
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            item_fence,
            &Offering {
                position: Position { x: 33294, y: 31677, floor: -15 },
                item: ITEM.into(),
                count: 1,
            },
            nonce,
            true,
        )
        .await?;
    }
    epoch(h, owner.world_id, "2001", "2026-12-22 05:30:00 Europe/Berlin", "2026-12").await?;
    assert_eq!(talk(owner, admitted, npc, 120, "hi").await?, NpcIntentDisposition::Ok);
    assert_eq!(talk(owner, admitted, npc, 121, "bright percht sleigh").await?, NpcIntentDisposition::Ok);
    assert_eq!(talk(owner, admitted, npc, 122, "yes").await?, NpcIntentDisposition::Rejected);
    assert_eq!(super::questpc7_outfit_items_fixtures::quantity(h, 30192).await?, 3);

    epoch(
        h,
        owner.world_id,
        "2002",
        "2026-12-22 06:00:00 Europe/Berlin",
        "2026-12",
    )
    .await?;
    let selections = if legacy_dialogue {
        [("bright percht sleigh", "yes"), ("cold percht sleigh", "yes")]
    } else {
        [("percht skull", "bright"), ("percht skull", "cold")]
    };
    for ((topic, reply), (opening, selection)) in [(123, 124), (125, 126)].into_iter().zip(selections) {
        assert_eq!(
            talk(owner, admitted, npc, topic, opening).await?,
            NpcIntentDisposition::Ok
        );
        assert_eq!(
            talk(owner, admitted, npc, reply, selection).await?,
            NpcIntentDisposition::Ok
        );
    }

    epoch(
        h,
        owner.world_id,
        "2003",
        "2027-01-10 05:30:00 Europe/Berlin",
        "2027-01",
    )
    .await?;
    let skull_keyword = if legacy_dialogue { "skull" } else { "percht skull" };
    assert_eq!(
        talk(owner, admitted, npc, 127, skull_keyword).await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        talk(owner, admitted, npc, 128, "dark").await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(super::questpc7_outfit_items_fixtures::quantity(h, 30192).await?, 0);
    let appearance = owner
        .appearance_observation(admitted.runtime_actor.ok_or("actor")?, admitted.game_session_id, vec![])
        .await
        .ok_or("appearance after Frosty hand-ins")?;
    for color in ["bright", "cold", "dark"] {
        let mount = format!("oteryn:content.mount.{color}_percht_sleigh");
        assert!(appearance.catalogue.mounts.contains(&mount));
    }
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_reward_sources WHERE transition_key LIKE 'oteryn:quest-reward/frosty-%'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 3);
    Ok(())
}

pub(super) async fn upgrades(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::qengine_rewards_fixtures::talk;
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [NPC]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?
        .item_fence();
    for nonce in 8200..8210 {
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence,
            &Offering {
                position: Position {
                    x: 33294,
                    y: 31677,
                    floor: -15,
                },
                item: ITEM.into(),
                count: 1,
            },
            nonce,
            true,
        )
        .await?;
    }

    let mut command = 120;
    epoch(
        h,
        owner.world_id,
        "2001",
        "2026-12-22 06:00:00 Europe/Berlin",
        "2026-12",
    )
    .await?;
    assert_eq!(
        talk(owner, admitted, npc, command, "hi").await?,
        NpcIntentDisposition::Ok
    );
    let colours = ["bright", "cold", "dark"];
    for colour in colours {
        command += 1;
        assert_eq!(
            talk(owner, admitted, npc, command, "skull").await?,
            NpcIntentDisposition::Ok
        );
        command += 1;
        assert_eq!(
            talk(owner, admitted, npc, command, colour).await?,
            NpcIntentDisposition::Ok
        );
    }
    eprintln!("POSTGRES_DATABASE_READY frosty_upgrades base_sleighs=3");

    for (epoch_id, date, month, menu, eligible_colours, remaining) in [
        (
            "2002",
            "2027-01-09 06:00:00 Europe/Berlin",
            "2027-01",
            "variant",
            false,
            7,
        ),
        (
            "2003",
            "2027-12-22 06:00:00 Europe/Berlin",
            "2027-12",
            "variant",
            true,
            4,
        ),
        (
            "2003",
            "2027-12-22 06:00:00 Europe/Berlin",
            "2027-12",
            "finish",
            false,
            4,
        ),
        (
            "2004",
            "2028-01-10 06:00:00 Europe/Berlin",
            "2028-01",
            "finish",
            false,
            4,
        ),
        (
            "2005",
            "2028-12-22 06:00:00 Europe/Berlin",
            "2028-12",
            "finish",
            true,
            1,
        ),
        (
            "2005",
            "2028-12-22 06:00:00 Europe/Berlin",
            "2028-12",
            "finish",
            false,
            1,
        ),
    ] {
        if matches!(epoch_id, "2002" | "2004")
            || (matches!(epoch_id, "2003" | "2005") && eligible_colours)
        {
            epoch(h, owner.world_id, epoch_id, date, month).await?;
        }
        for colour in colours {
            command += 1;
            assert_eq!(
                talk(owner, admitted, npc, command, "skull").await?,
                NpcIntentDisposition::Ok
            );
            command += 1;
            let opened = talk(owner, admitted, npc, command, menu).await?;
            if eligible_colours {
                assert_eq!(opened, NpcIntentDisposition::Ok);
            }
            command += 1;
            let disposition = talk(owner, admitted, npc, command, colour).await?;
            if eligible_colours {
                assert_eq!(disposition, NpcIntentDisposition::Ok);
            }
        }
        assert_eq!(
            super::questpc7_outfit_items_fixtures::quantity(h, 30192).await?,
            remaining,
            "Frosty {menu} with eligibility {eligible_colours} on {date}"
        );
    }

    let appearance = owner
        .appearance_observation(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            vec![],
        )
        .await
        .ok_or("appearance after Frosty upgrades")?;
    for colour in colours {
        for suffix in ["", "_variant", "_final"] {
            let mount = format!("oteryn:content.mount.{colour}_percht_sleigh{suffix}");
            assert!(appearance.catalogue.mounts.contains(&mount), "{mount}");
        }
    }
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_reward_sources WHERE transition_key LIKE 'oteryn:quest-reward/frosty-%'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 9);
    Ok(())
}

async fn epoch(
    h: &Harness,
    world: crate::foundation::WorldId,
    epoch: &str,
    date: &str,
    month: &str,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(
            world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,
            calendar,calendar_revision,activated_at,reset_month)
         VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,
            'TIBIA_SERVER_SAVE_BERLIN_06',1,$4::text::timestamptz,$5)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch)
    .bind([7u8; 32].as_slice())
    .bind(date)
    .bind(month)
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_reset_active(world_id,reset_epoch)
         VALUES(encode($1,'hex')::uuid,$2::text::numeric)
         ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch)
    .execute(&h.pool)
    .await?;
    Ok(())
}
