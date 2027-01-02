//! Sources for npc-offers/r4_friends_and_traders.json and the player order:
//! https://tibia.fandom.com/wiki/The_Sweaty_Cyclops_Quest/Spoiler
//! https://tibia.fandom.com/wiki/The_Mermaid_Marina_Quest/Spoiler
//! https://tibia.fandom.com/wiki/The_Blessed_Stake_Quest/Spoiler
//! https://github.com/zimbadev/crystalserver/tree/201189f8/data-global/npc
//! The chosen recipe (quests-00100-00199.json record 47) returns to Quentin.
use super::classic_quests_fixtures::{install, talk};
use super::fixture::{Harness, id};
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::npc_scenario;
use super::questpc7_friends_fixtures::{mint, select_npc_capabilities};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::time::Instant;

#[test]
fn friends_and_traders_source_dialogue_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "friends_and_traders";
    // Same NPC staging cell as questpc7_friends. Only outside purchases are supplied.
    let at = Position {
        x: 33294,
        y: 31677,
        floor: -15,
    };
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            npc_scenario(at, |owner, admitted, h| {
                Box::pin(journey(owner, admitted, h))
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn stage(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(id(41).as_slice()).bind(track).fetch_one(&h.pool).await?)
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let blessing = callbacks
        .iter()
        .find(|c| c.key.ends_with("questpc7-friends-blessing"))
        .ok_or("stake blessing")?;
    let track = &blessing.storage.first().ok_or("prayer track")?.track;
    select_npc_capabilities(owner, admitted)?;
    let actors = install(
        owner,
        admitted,
        [
            "oteryn:npc.a_sweaty_cyclops",
            "oteryn:npc.marina",
            "oteryn:npc.gamon",
            "oteryn:npc.quentin",
            "oteryn:npc.tibra",
            "oteryn:npc.maealil",
            "oteryn:npc.yberius",
            "oteryn:npc.isimov",
            "oteryn:npc.amanda",
            "oteryn:npc.kasmir",
            "oteryn:npc.rahkem",
            "oteryn:npc.brewster",
            "oteryn:npc.tyrias",
        ],
    )
    .await?;
    let [smith, marina, gamon, quentin, tibra, ..] = actors;
    let mut nonce = 1000;
    let mut next = || {
        nonce += 1;
        nonce
    };
    for word in ["hi", "uth'lokr", "yes", "yes"] {
        talk(owner, admitted, smith, next(), word).await?;
    }
    assert_eq!(stage(h, track).await?, 0);
    for n in 2000..2003 {
        mint(owner, admitted, 3560, 1, n).await?;
    }
    talk(owner, admitted, smith, next(), "bast skirt").await?;
    assert_eq!(carried(h, 3560).await?, 3);
    talk(owner, admitted, smith, next(), "yes").await?;
    assert_eq!(carried(h, 3560).await?, 0);
    assert_eq!(stage(h, track).await?, 1);
    for (word, input, output) in [
        ("uth'kean", 3381, 5887),
        ("uth'lokr", 3416, 5889),
        ("za'ralator", 3356, 5888),
        ("uth'prta", 3281, 5892),
        ("gear whell", 5880, 8775),
        ("melt", 9058, 12804),
    ] {
        mint(owner, admitted, input, 1, 3000 + u64::from(input)).await?;
        talk(owner, admitted, smith, next(), word).await?;
        assert_eq!(carried(h, input).await?, 1);
        talk(owner, admitted, smith, next(), "yes").await?;
        assert_eq!(carried(h, input).await?, 0, "{word}");
        assert_eq!(carried(h, output).await?, 1, "{word}");
        assert_eq!(stage(h, track).await?, 1);
    }

    talk(owner, admitted, smith, next(), "soul orb").await?;
    super::classic_quests_fixtures::talk_expecting(
        owner,
        admitted,
        smith,
        next(),
        "yes",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(carried(h, 6528).await?, 0);
    mint(owner, admitted, 5944, 2, 24001).await?;
    talk(owner, admitted, smith, next(), "soul orb").await?;
    talk(owner, admitted, smith, next(), "yes").await?;
    assert_eq!(carried(h, 5944).await?, 0);
    assert_eq!(carried(h, 6528).await?, 6);
    assert_eq!(stage(h, track).await?, 1);

    talk(owner, admitted, marina, next(), "hi").await?;
    for (word, fragment) in [
        ("silk yarn", "pretty"),
        ("yes", "stunning"),
        ("yes", "50 honeycombs"),
    ] {
        let reply = talk(owner, admitted, marina, next(), word).await?;
        assert!(reply.join(" ").contains(fragment), "{reply:?}");
    }
    mint(owner, admitted, 5902, 50, 2020).await?;
    talk(owner, admitted, marina, next(), "50 honeycombs").await?;
    assert_eq!(carried(h, 5902).await?, 50);
    talk(owner, admitted, marina, next(), "yes").await?;
    assert_eq!(carried(h, 5902).await?, 0);
    assert_eq!(stage(h, track).await?, 2);
    mint(owner, admitted, 5879, 20, 2021).await?;
    for made in 1..=2 {
        talk(owner, admitted, marina, next(), "silk yarn").await?;
        talk(owner, admitted, marina, next(), "yes").await?;
        assert_eq!(carried(h, 5879).await?, 20 - 10 * made);
        assert_eq!(carried(h, 5886).await?, made);
    }
    talk(owner, admitted, quentin, next(), "hi").await?;
    talk(owner, admitted, quentin, next(), "wooden stake").await?;
    assert!(
        talk(owner, admitted, quentin, next(), "yes")
            .await?
            .join(" ")
            .contains("Gamon")
    );
    assert_eq!(stage(h, track).await?, 2);
    mint(owner, admitted, 3043, 1, 2030).await?;
    talk(owner, admitted, gamon, next(), "hi").await?;
    let quote = talk(owner, admitted, gamon, next(), "wooden stake").await?;
    assert!(quote.join(" ").contains("5000"));
    assert_eq!(carried(h, 5941).await?, 0);
    talk(owner, admitted, gamon, next(), "yes").await?;
    assert_eq!(carried(h, 5941).await?, 1);
    let fees:Vec<i64>=sqlx::query_scalar("SELECT fee_gold_units FROM game_quest_reward_fees WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(fees, [5000]);
    talk(owner, admitted, tibra, next(), "hi").await?;
    talk(owner, admitted, tibra, next(), "stake prayer").await?;
    assert_eq!(stage(h, track).await?, 3);
    for (index, actor) in actors[3..].iter().enumerate() {
        talk(owner, admitted, *actor, next(), "hi").await?;
        talk(owner, admitted, *actor, next(), "wooden stake").await?;
        let reply = talk(owner, admitted, *actor, next(), "yes").await?;
        assert!(
            reply.join(" ").contains("So receive my prayer"),
            "{index}: {reply:?}"
        );
        assert_eq!(stage(h, track).await?, 4 + i64::try_from(index)?);
        assert_eq!(carried(h, 5941).await?, 1);
        assert_eq!(carried(h, 5942).await?, 0);
    }
    talk(owner, admitted, quentin, next(), "hi").await?;
    talk(owner, admitted, quentin, next(), "finish prayer").await?;
    assert_eq!(stage(h, track).await?, 14);
    assert_eq!(carried(h, 5941).await?, 0);
    assert_eq!(carried(h, 5942).await?, 1);
    // A second stake rules out a refusal caused only by the missing ingredient.
    mint(owner, admitted, 5941, 1, 2040).await?;
    let replay = talk(owner, admitted, quentin, next(), "finish prayer").await?;
    assert!(replay.join(" ").contains("only once"));
    assert_eq!(stage(h, track).await?, 14);
    assert_eq!(carried(h, 5941).await?, 1);
    assert_eq!(carried(h, 5942).await?, 1);
    let blessed:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/blessed'").fetch_one(&h.pool).await?;
    assert_eq!(blessed, 1);
    talk(owner, admitted, quentin, next(), "complete friendships").await?;
    assert_eq!(stage(h, track).await?, 15);
    let completed:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2").bind(id(41).as_slice()).bind(&blessing.quest).fetch_one(&h.pool).await?;
    assert!(completed);
    for (actor, word, item, count, output, total) in [
        (smith, "uth'kean", 3381, 1, 5887, 2),
        (marina, "silk yarn", 5879, 10, 5886, 3),
    ] {
        mint(owner, admitted, item, count, 15000 + u64::from(item)).await?;
        for text in ["hi", word, "yes"] {
            talk(owner, admitted, actor, next(), text).await?;
        }
        assert_eq!(carried(h, item).await?, 0);
        assert_eq!(carried(h, output).await?, total);
        assert_eq!(stage(h, track).await?, 15);
    }
    eprintln!("FRIENDS_AND_TRADERS PostgreSQL confirmed completion and both unlocked services");
    Ok(())
}
