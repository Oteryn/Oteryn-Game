use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, classic_quests_fixtures, fixture::Harness,
    qengine_kill_stories_fixtures, qengine_outfit_stories_fixtures, qengine_rewards_fixtures,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

const BAT: &str = "qengine-rewards-quest-slice-bloody-tusks";
const DREAM: &str = "qengine-rewards-quest-slice-l11-dream-courts";
const FERAL: &str = "qengine-rewards-quest-slice-feral-trappers";
const INKWING: &str = "qengine-rewards-quest-slice-inkwing";
const MEAD: &str = "qengine-rewards-quest-slice-waterskin";

async fn track(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?,
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    name: &str,
) -> TestResult {
    if matches!(name, DREAM | INKWING | FERAL) {
        use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
        let native = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native creature policies")?;
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(super::fixture::debug)?;
    }
    let seed = qengine_outfit_stories_fixtures::seed_quest_prerequisites;
    let death = qengine_kill_stories_fixtures::death;
    match name {
        INKWING => {
            let prefix = "oteryn:quest-progress/quest/between_the_lines/";
            let kill = format!("{prefix}inkwing");
            death(owner, admitted, "oteryn:creature.inkwing", 88001).await?;
            assert_eq!(track(h, &kill).await?, None);
            seed(
                h,
                owner,
                admitted,
                &[
                    (format!("{prefix}phase"), 1),
                    (format!("{prefix}ink_trace"), 1),
                ],
                91,
            )
            .await?;
            death(owner, admitted, "oteryn:creature.inkwing", 88002).await?;
            death(owner, admitted, "oteryn:creature.inkwing", 88003).await?;
            assert_eq!(track(h, &kill).await?, Some(1));
        }
        DREAM => {
            owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
            qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, 250).await?;
            let [npc] =
                classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.vanys"]).await?;
            let prefix = "oteryn:quest-progress/quest/u12_00/the_dream_courts/";
            let ward = format!("{prefix}ward_stones/questline");
            for (id, text) in [(88001, "hi"), (88002, "talk"), (88003, "task")] {
                assert_eq!(
                    qengine_rewards_fixtures::talk(owner, admitted, npc, id, text).await?,
                    NpcIntentDisposition::Ok,
                    "first loop: talk {id} {text:?}"
                );
            }
            assert_eq!(
                track(h, &format!("{prefix}main/the_summer_court")).await?,
                Some(1)
            );
            assert_eq!(track(h, &ward).await?, Some(1));
            seed(
                h,
                owner,
                admitted,
                &[(format!("{prefix}ward_stones/count"), 8)],
                94,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            for (id, text) in [(88004, "talk"), (88005, "task")] {
                assert_eq!(
                    qengine_rewards_fixtures::talk(owner, admitted, npc, id, text).await?,
                    NpcIntentDisposition::Ok,
                    "second loop: talk {id} {text:?}"
                );
            }
            assert_eq!(track(h, &ward).await?, Some(2));
            death(
                owner,
                admitted,
                "oteryn:creature.the_nightmare_beast",
                88006,
            )
            .await?;
            assert_eq!(track(h, &ward).await?, Some(3));
        }
        FERAL => {
            let route = "oteryn:quest-progress/m01c-feral-trappers-route";
            let kills = "oteryn:quest-progress/m01c-feral-trappers-crocodiles";
            let goal = owner
                .quest_catalogue
                .as_ref()
                .and_then(|c| c.track(kills))
                .ok_or("Crocodile target")?
                .max;
            assert_eq!(goal, 25);
            death(owner, admitted, "oteryn:creature.crocodile", 88001).await?;
            assert_eq!(track(h, kills).await?, None);
            seed(h, owner, admitted, &[(route.into(), 1)], 92).await?;
            for count in 1..=goal {
                death(
                    owner,
                    admitted,
                    "oteryn:creature.crocodile",
                    88001 + u64::try_from(count)?,
                )
                .await?;
                assert_eq!(track(h, kills).await?, Some(count));
                assert_eq!(
                    track(h, route).await?,
                    Some(if count == goal { 2 } else { 1 })
                );
            }
        }
        BAT => {
            let [npc] =
                classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.an_ominous_bat"])
                    .await?;
            let start =
                "oteryn:quest-progress/crystalserver/quest/u15_10/bloody_tusks/into_the_grave";
            qengine_rewards_fixtures::talk(owner, admitted, npc, 88001, "hi").await?;
            assert_eq!(track(h, start).await?, None);
            qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, 250).await?;
            assert_eq!(
                qengine_rewards_fixtures::talk(owner, admitted, npc, 88002, "hi").await?,
                NpcIntentDisposition::Ok
            );
            assert_eq!(track(h, start).await?, Some(1));
        }
        MEAD => {
            let [npc] =
                classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.lurik"]).await?;
            let prefix = "oteryn:quest-progress/quest/u8_0/the_ice_islands/";
            let mission = format!("{prefix}mission09");
            seed(
                h,
                owner,
                admitted,
                &[
                    (format!("{prefix}questline"), 34),
                    (format!("{prefix}mission08"), 4),
                    (format!("{prefix}memory_crystal"), 1),
                ],
                93,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            qengine_rewards_fixtures::talk(owner, admitted, npc, 88001, "hi").await?;
            assert_eq!(
                qengine_rewards_fixtures::talk(owner, admitted, npc, 88002, "mission").await?,
                NpcIntentDisposition::Ok
            );
            assert_eq!(track(h, &mission).await?, Some(1));
            assert_eq!(
                track(h, &format!("{prefix}formorgar_mines_door")).await?,
                Some(1)
            );
            assert_eq!(track(h, &format!("{prefix}questline")).await?, Some(35));
        }
        _ => return Err("unknown quest completion scenario".into()),
    }
    Ok(())
}
