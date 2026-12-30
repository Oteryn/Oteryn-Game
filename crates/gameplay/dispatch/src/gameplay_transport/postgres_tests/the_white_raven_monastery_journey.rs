//! Earn the Isle of Kings passage and finish Costello's investigation.
use super::TestResult;
use super::fixture::debug;
use super::the_way_of_the_monk_journey_fixtures::{self, Journey};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected},
    world_object::UseDisposition,
    world_spatial::StepDirection::East,
};

const QUEST: &str = "oteryn:quest.the_white_raven_monastery_quest";
const DIARY: &str = "oteryn:quest-callback/white-raven-monks-diary";
const HAND_IN: &str = "oteryn:quest-npc/the_white_raven_monastery_quest/costello/diary-complete";
const CLAIM: &str = "oteryn:reward-claim.quest.u7_24.family_brooch.brooch";
const DALBRECT: Position = at(32206, 31756, -6);
const COSTELLO: Position = at(32177, 31936, -7);
const LANDING: Position = at(32190, 31957, -6);
const CHEST: Position = at(32248, 31866, -8);
const DOOR: Position = at(32171, 31936, -7);

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

#[test]
fn the_white_raven_monastery_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    the_way_of_the_monk_journey_fixtures::run(
        "the_white_raven_monastery_full_journey",
        QUEST,
        [
            DALBRECT,
            COSTELLO,
            LANDING,
            CHEST,
            DOOR,
            diary_source()?.position,
        ]
        .map(|p| (p.x, p.y))
        .to_vec(),
        play,
    )
}

fn diary_source() -> TestResult<oteryn_gameplay_quests::quest::world_callbacks::NativeSelector> {
    super::quest_world_callbacks_fixtures::callback("white-raven-monks-diary")?
        .selector
        .native
        .ok_or_else(|| "Ghostlands diary selector".into())
}

async fn play(j: &mut Journey<'_, '_, '_>) -> TestResult {
    let [dalbrect, costello] = super::questl2_fixture::install_at(
        &j.owner,
        &j.admitted,
        ["oteryn:npc.dalbrect", "oteryn:npc.costello"],
        [DALBRECT, COSTELLO],
    )
    .await?;
    let blank = j.inventory().await?;
    assert!(blank.is_empty());
    assert!(j.journal().await?.is_none());
    assert!(j.claim_keys().await?.is_empty());

    let dalbrect_contact = at(DALBRECT.x, DALBRECT.y + 1, DALBRECT.floor);
    j.seat(at(
        dalbrect_contact.x - 1,
        dalbrect_contact.y,
        dalbrect_contact.floor,
    ))
    .await?;
    j.step(East).await?;
    assert_eq!(
        j.talk(dalbrect, &["hi", "brooch", "yes", "yes"]).await?,
        Rejected
    );
    j.talk(dalbrect, &["hi", "passage", "yes"]).await?;
    assert_eq!(passage_count(j).await?, 0);
    assert_eq!(j.position().await?, dalbrect_contact);
    assert!(j.journal().await?.is_none());

    let claims = crate::content::world_reward_claims::bind_embedded_reward_claims(
        j.owner
            .bundle_map()
            .ok_or("monastery map")?
            .overlay
            .base()
            .as_ref(),
        &|_| true,
    )?;
    let chest = claims
        .served
        .iter()
        .find(|row| row.key.as_str() == CLAIM)
        .ok_or("bound Family Brooch chest")?;
    let [placement] = chest.placements.as_slice() else {
        return Err("one Family Brooch placement".into());
    };
    assert_eq!(
        (placement.cell.x, placement.cell.y, placement.cell.floor),
        (CHEST.x, CHEST.y, CHEST.floor)
    );
    let chest_ordinal = u8::try_from(placement.bundle_placement_key & 0xff)?;
    let chest_contact = at(CHEST.x - 1, CHEST.y, CHEST.floor);
    j.seat(chest_contact).await?;
    j.use_at(CHEST, chest_ordinal, UseDisposition::Committed)
        .await?;
    assert_eq!(
        j.inventory().await?,
        [("oteryn:item.tibia.i3205".to_owned(), 1)]
    );
    assert_eq!(j.claim_keys().await?, [CLAIM]);
    assert!(j.journal().await?.is_none());

    j.seat(dalbrect_contact).await?;
    assert_eq!(
        j.talk(dalbrect, &["hi", "brooch", "yes", "yes"]).await?,
        Accepted
    );
    assert_eq!(j.inventory().await?, blank);
    assert_journal(j, false, &[("Access to the Isle of Kings", true)]).await?;
    let fence = j
        .owner
        .current_quest_fence(j.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("monastery fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        &j.owner,
        fence.item_fence(),
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: dalbrect_contact,
            item: "oteryn:item.tibia.i3031".into(),
            count: 10,
        },
        19001,
        true,
    )
    .await?;
    assert_eq!(j.talk(dalbrect, &["hi", "passage", "yes"]).await?, Accepted);
    assert_eq!(j.position().await?, LANDING);
    assert_journal(j, false, &[("Access to the Isle of Kings", true)]).await?;
    assert_eq!(j.inventory().await?, blank);

    j.seat(at(DOOR.x + 1, DOOR.y, DOOR.floor)).await?;
    j.use_at(DOOR, 1, UseDisposition::Locked).await?;
    let costello_contact = at(COSTELLO.x, COSTELLO.y + 1, COSTELLO.floor);
    j.seat(costello_contact).await?;
    assert_eq!(j.talk(costello, &["hi", "fugio", "yes"]).await?, Accepted);
    assert_journal(
        j,
        false,
        &[
            ("Access to the Isle of Kings", true),
            ("The Investigation", false),
        ],
    )
    .await?;
    // Without the diary the abbot answers "Uhm, as you wish." and nothing changes.
    assert_eq!(j.talk(costello, &["hi", "diary", "yes"]).await?, Accepted);
    assert_eq!(j.inventory().await?, blank);
    assert_journal(
        j,
        false,
        &[
            ("Access to the Isle of Kings", true),
            ("The Investigation", false),
        ],
    )
    .await?;

    j.seat(at(DOOR.x + 1, DOOR.y, DOOR.floor)).await?;
    j.use_at(DOOR, 1, UseDisposition::Committed).await?;
    let diary = diary_source()?;
    j.seat(at(
        diary.position.x - 1,
        diary.position.y,
        diary.position.floor,
    ))
    .await?;
    j.use_at(diary.position, diary.ordinal, UseDisposition::Committed)
        .await?;
    assert_eq!(
        j.inventory().await?,
        [("oteryn:item.tibia.i2854".to_owned(), 1)]
    );
    assert_journal(
        j,
        false,
        &[
            ("Access to the Isle of Kings", true),
            ("The Investigation", false),
        ],
    )
    .await?;

    j.seat(costello_contact).await?;
    j.check_monks_pack(false).await?;
    assert_eq!(j.talk(costello, &["hi", "diary", "yes"]).await?, Accepted);
    j.check_monks_pack(true).await?;
    assert_journal(
        j,
        false,
        &[
            ("Access to the Isle of Kings", true),
            ("The Investigation", true),
        ],
    )
    .await?;
    let claims = j.claim_keys().await?;
    j.reconnect().await?;
    assert_eq!(j.talk(costello, &["hi", "diary"]).await?, Accepted);
    assert_eq!(j.claim_keys().await?, claims);
    assert_completed(j).await?;
    j.reconnect().await?;
    assert_eq!(j.position().await?, costello_contact);
    assert_completed(j).await?;

    assert_eq!(j.talk(costello, &["hi", "diary", "yes"]).await?, Rejected);
    j.seat(chest_contact).await?;
    j.use_at(CHEST, chest_ordinal, UseDisposition::NothingToUse)
        .await?;
    assert_completed(j).await?;
    j.assert_completed_log_on_wire().await
}

async fn assert_journal(
    j: &Journey<'_, '_, '_>,
    completed: bool,
    expected: &[(&str, bool)],
) -> TestResult {
    let line = j
        .journal()
        .await?
        .ok_or("visible Monastery quest log line")?;
    assert_eq!(line.completed, completed);
    let missions: Vec<_> = line
        .missions
        .iter()
        .map(|m| (m.name.as_str(), m.done))
        .collect();
    assert_eq!(missions, expected);
    Ok(())
}

async fn assert_completed(j: &Journey<'_, '_, '_>) -> TestResult {
    j.check_monks_pack(true).await?;
    assert_journal(
        j,
        true,
        &[
            ("Access to the Isle of Kings", true),
            ("The Investigation", true),
        ],
    )
    .await?;
    assert_eq!(
        j.inventory().await?,
        [
            ("oteryn:item.tibia.i2854".to_owned(), 1),
            ("oteryn:item.tibia.i3214".to_owned(), 1)
        ]
    );
    use sha2::{Digest, Sha256};
    let hash: [u8; 32] = Sha256::digest(HAND_IN).into();
    let ankh_claim = format!(
        "oteryn:reward-claim.npc-program.{}",
        oteryn_world_bundle::npc::hex(&hash)
    );
    assert_eq!(j.claim_keys().await?, [DIARY, ankh_claim.as_str(), CLAIM]);
    let complete: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(QUEST)
    .fetch_one(&j.h.pool)
    .await?;
    assert_eq!(complete, 1);
    assert_eq!(passage_count(j).await?, 1);
    let tracks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT split_part(track_key, '/', 5),value FROM game_character_quest_tracks WHERE track_key LIKE 'oteryn:quest-progress/quest/u7_24/the_white_raven_monastery/%' ORDER BY track_key",
    ).fetch_all(&j.h.pool).await?;
    assert_eq!(
        tracks,
        [
            ("diary".into(), 2),
            ("diary_acknowledged".into(), 1),
            ("diary_retrieved".into(), 1),
            ("door".into(), 1),
            ("passage".into(), 2),
            ("quest_log".into(), 1)
        ]
    );
    Ok(())
}

async fn passage_count(j: &Journey<'_, '_, '_>) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_newhaven_travel_receipts WHERE arrived_at IS NOT NULL",
    )
    .fetch_one(&j.h.pool)
    .await?)
}
