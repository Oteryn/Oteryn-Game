//! Tutorial Island up to the missing dead-tree and cart interaction.
use super::TestResult;
use super::fixture::debug;
use super::the_way_of_the_monk_journey_fixtures::{self, Journey};
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::UseDisposition::{Committed, Rejected},
    world_spatial::StepDirection::East,
};

const SANTIAGO: &str = "oteryn:npc.santiago";
const ZIRELLA: &str = "oteryn:npc.zirella";

fn placement(npc: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(npc)?.ok_or("tutorial NPC")?;
    cell_position(&row["cell"])
}

fn cell_position(cell: &serde_json::Value) -> TestResult<Position> {
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

#[test]
fn the_beginning_quest_to_firewood() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let s = placement(SANTIAGO)?;
    let z = placement(ZIRELLA)?;
    let callbacks = world_callbacks::load()?;
    let find = |key: &str| {
        callbacks
            .iter()
            .find(|row| row.key == key)
            .ok_or("tutorial callback")
    };
    let chest = find("oteryn:quest-callback/beginning-santiago-coat")?;
    let cellar = find("oteryn:quest-callback/beginning-santiago-cellar")?;
    let torch = find("oteryn:quest-callback/beginning-santiago-torch")?
        .selector
        .native
        .as_ref()
        .ok_or("torch selector")?;
    let torch_at = torch.position;
    let torch_ordinal = torch.ordinal;
    let coat = chest.selector.native.as_ref().ok_or("coat selector")?;
    let at = coat.position;
    let ordinal = coat.ordinal;
    let ladder = cellar.selector.position.ok_or("cellar ladder")?;
    let landing = cellar.teleport.ok_or("cellar landing")?;
    let program = oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(&chest.quest)
        .ok_or("tutorial programme")?;
    assert_eq!(cellar.quest, program.document.quest);
    let spawns: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/spawns/spawns-26000-27999.json"
    )))?;
    let spawn = spawns["records"]
        .as_array()
        .ok_or("spawn records")?
        .iter()
        .filter_map(|row| row["declaration"]["points"].as_array())
        .flatten()
        .find(|point| point["creature"] == "oteryn:creature.cockroach")
        .ok_or("cellar spawn")?;
    let hunt = cell_position(&spawn["cell"])?;
    the_way_of_the_monk_journey_fixtures::run(
        "the_beginning_quest_to_firewood",
        &program.document.quest,
        vec![
            (s.x, s.y),
            (z.x, z.y),
            (at.x, at.y),
            (ladder.x, ladder.y),
            (torch_at.x, torch_at.y),
            (hunt.x, hunt.y),
        ],
        async move |j| {
            let [santiago, zirella] = super::questl2_fixture::install_at(
                &j.owner,
                &j.admitted,
                [SANTIAGO, ZIRELLA],
                [s, z],
            )
            .await?;
            let contact = Position { x: s.x - 1, ..s };
            j.seat(contact).await?;
            assert_eq!(j.talk(santiago, &["hi"]).await?, NpcIntentDisposition::Ok);
            stage(j, "santiago", 1, 1).await?;
            assert_eq!(
                j.talk(santiago, &["hi", "yes", "yes"]).await?,
                NpcIntentDisposition::Ok
            );
            stage(j, "santiago", 2, 2).await?;

            j.seat(Position { x: at.x + 1, ..at }).await?;
            j.use_at(at, ordinal, Committed).await?;
            stage(j, "santiago", 3, 3).await?;
            let bag = vec![("oteryn:item.tibia.i2853".into(), 1)];
            assert_kit(j, &bag).await?;
            j.use_at(at, ordinal, Rejected).await?;
            assert_kit(j, &bag).await?;
            stage(j, "santiago", 3, 3).await?;

            j.seat(contact).await?;
            assert_eq!(
                j.talk(santiago, &["hi", "yes"]).await?,
                NpcIntentDisposition::Ok
            );
            stage(j, "santiago", 4, 3).await?;
            assert_eq!(
                j.talk(santiago, &["hi", "yes", "action"]).await?,
                NpcIntentDisposition::Ok
            );
            stage(j, "santiago", 5, 4).await?;
            let mut kit = bag;
            kit.insert(1, ("oteryn:item.tibia.i3270".into(), 1));
            assert_kit(j, &kit).await?;
            j.seat(Position {
                x: ladder.x - 1,
                ..ladder
            })
            .await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, landing);
            stage(j, "santiago", 6, 4).await?;

            j.seat(Position {
                x: torch_at.x + 1,
                ..torch_at
            })
            .await?;
            j.use_at(torch_at, torch_ordinal, Committed).await?;
            kit.insert(1, ("oteryn:item.tibia.i2920".into(), 1));
            assert_kit(j, &kit).await?;
            j.use_at(torch_at, torch_ordinal, Rejected).await?;
            assert_kit(j, &kit).await?;
            stage(j, "santiago", 6, 4).await?;
            j.seat(hunt).await?;
            super::l6_tomb_native_fixtures::hunt_loot(
                &j.owner,
                &j.admitted,
                j.h,
                "cockroach",
                "oteryn:item.tibia.i7882",
                3,
                25000,
            )
            .await?;
            assert_eq!(
                j.inventory()
                    .await?
                    .iter()
                    .filter(|(key, _)| key == "oteryn:item.tibia.i7882")
                    .map(|(_, n)| n)
                    .sum::<i64>(),
                3
            );
            j.seat(contact).await?;
            let before = xp(j).await?;
            assert_eq!(j.talk(santiago, &["hi"]).await?, NpcIntentDisposition::Ok);
            stage(j, "santiago", 7, 5).await?;
            assert_eq!(xp(j).await?, before + 100);
            assert_kit(j, &kit).await?;
            for (word, greet, log) in [
                ("yes", 8, 6),
                ("hurt", 9, 7),
                ("okay", 10, 8),
                ("okay", 11, 9),
                ("right", 12, 10),
                ("zirella", 13, 11),
            ] {
                assert_eq!(
                    j.talk(santiago, &["hi", word]).await?,
                    NpcIntentDisposition::Ok
                );
                stage(j, "santiago", greet, log).await?;
                if greet == 11 {
                    kit.push(("oteryn:item.tibia.i3578".into(), 1));
                }
                assert_kit(j, &kit).await?;
            }
            j.seat(Position { x: z.x - 1, ..z }).await?;
            // Each talk opens a new conversation, so each one starts with the greeting.
            for (idx, words) in [
                &["hi", "quest", "yes"][..],
                &["hi", "help"],
                &["hi", "yes"],
                &["hi", "yes"],
                &["hi", "yes"],
                &["hi", "yes"],
            ]
            .iter()
            .enumerate()
            {
                assert_eq!(j.talk(zirella, words).await?, NpcIntentDisposition::Ok);
                let value = i64::try_from(idx)? + 1;
                stage(j, "zirella", value, value).await?;
            }
            // No cart delivery yet. Asking for the reward must leave both tracks unchanged.
            assert_eq!(
                j.talk(zirella, &["hi", "yes"]).await?,
                NpcIntentDisposition::Ok
            );
            stage(j, "zirella", 6, 6).await?;
            assert_eq!(xp(j).await?, before + 100);
            assert_kit(j, &kit).await?;
            Ok(())
        },
    )
}

async fn assert_kit(j: &Journey<'_, '_, '_>, expected: &[(String, i64)]) -> TestResult {
    assert_eq!(j.inventory().await?, expected);
    // Crystal 201189f8 container_quest.lua:108-119 places Santiago's coat inside the bag.
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT child.definition_production_key, child.quantity::bigint
         FROM game_item_container_entries e
         JOIN game_item_instances bag USING (item_instance_id)
         JOIN game_item_nested_entries n ON n.parent_item_instance_id = bag.item_instance_id
         JOIN game_item_instances child ON child.item_instance_id = n.item_instance_id
         WHERE e.character_id = encode($1,'hex')::uuid AND bag.lifecycle = 1
           AND bag.definition_production_key = 'oteryn:item.tibia.i2853' AND child.lifecycle = 1",
    )
    .bind(super::fixture::id(41).as_slice())
    .fetch_all(&j.h.pool)
    .await?;
    assert_eq!(contents, [("oteryn:item.tibia.i3562".into(), 1)]);
    Ok(())
}

async fn stage(j: &Journey<'_, '_, '_>, npc: &str, greet: i64, log: i64) -> TestResult {
    for (suffix, expected) in [("npc_greet_storage", greet), ("quest_log", log)] {
        let track = format!("oteryn:quest-progress/quest/u8_2/the_beginning_quest/{npc}_{suffix}");
        let value: i64 =
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(&track)
                .fetch_one(&j.h.pool)
                .await?;
        assert_eq!(value, expected, "{track}");
    }
    Ok(())
}

async fn xp(j: &Journey<'_, '_, '_>) -> TestResult<i64> {
    let fence = j
        .owner
        .current_quest_fence(j.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("XP fence")?;
    Ok(j.h
        .root
        .read_character_progression(j.owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("tutorial progression")?
        .total_experience
        .get())
}

// The firewood delivery still prevents a continuous walk to Carlos. Check the
// production handoff separately without seeding a character's quest progress.
#[test]
fn carlos_trade_leaves_completion_to_the_rookgaard_bridge() -> TestResult {
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffectKind,
        npc_rules::{NpcRuleCatalog, NpcRuleEffect},
    };
    let bridge = world_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/beginning-carlos-bridge")
        .ok_or("Rookgaard bridge")?;
    assert_eq!(bridge.trigger, world_callbacks::Trigger::StepIn);
    let transition = world_callbacks::primary_transition(bridge)?;
    assert!(transition.completes);
    let [journal] = transition.effects.as_slice() else {
        return Err("expected one bridge journal update".into());
    };
    assert!(journal.track.ends_with("/carlos_quest_log"));
    assert_eq!(journal.from, QuestComparison::Between(7, 7));
    assert!(matches!(
        journal.effect,
        QuestEffectKind::Set(8) | QuestEffectKind::SetWithBinding { value: 8, .. }
    ));
    let program = NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(&bridge.quest)
        .ok_or("tutorial programme")?;
    for name in ["greet-7", "finish-carlos"] {
        let key = format!("oteryn:quest-npc/beginning/carlos/{name}");
        let rule = program
            .document
            .rules
            .iter()
            .find(|row| row.key == key)
            .ok_or("Carlos trade report")?;
        assert!(!rule.completes, "{key}");
        assert!(rule.effects.iter().any(|effect| matches!(effect, NpcRuleEffect::Set {track,value:7} if track == &journal.track)), "{key}");
    }
    Ok(())
}
