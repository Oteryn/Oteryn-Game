//! Dark Trails from Ezebeth's first mission to the Glooth Engineer outfit, through
//! real NPC dispatch and the fenced quest writer. Steps the donor reaches through a
//! map selector or kill this harness does not drive are seeded and named below.
use super::classic_quests_fixtures::{install, progress, talk};
use super::fixture::{Harness, debug, id, run};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_quests::quest::{dark_trails as quest, world_callbacks::Position};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

const ORAMOND: &str = "oteryn:quest.oramond_quest";
const ORAMOND_PREFIX: &str = "oteryn:quest-progress/quest/u10_50/oramond_quest/";

#[test]
fn dark_trails_journey_reaches_the_glooth_engineer_outfit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dark-trails-journey", scenario)
}

fn dark(track: &str) -> String {
    format!("{}{track}", quest::TRACK_PREFIX)
}

fn oramond(track: &str) -> String {
    format!("{ORAMOND_PREFIX}{track}")
}

async fn seed(h: &Harness, tracks: &[(&str, String, i64)]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"
    ))
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    for (quest_key, track, value) in tracks {
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision")
            .bind(id(41).as_slice())
            .bind(track)
            .bind(*quest_key)
            .bind(value)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn carried(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$3")
        .bind(id(41).as_slice())
        .bind(id(42).as_slice())
        .bind(format!("oteryn:item.tibia.i{item}"))
        .fetch_one(&h.pool)
        .await?)
}

async fn receipts(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}

fn reply(
    callbacks: &[oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback],
    name: &str,
) -> TestResult<Vec<String>> {
    Ok(callbacks
        .iter()
        .find(|c| c.key == format!("oteryn:quest-reward/dark-trails-{name}"))
        .ok_or(name.to_owned())?
        .reply
        .clone())
}

async fn say(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    command: &mut u64,
    npc: EntityRef,
    words: &[&str],
) -> TestResult<Vec<String>> {
    let mut last = Vec::new();
    for word in words {
        *command += 1;
        last = talk(owner, admitted, npc, *command, word).await?;
    }
    Ok(last)
}

fn scenario() -> TestResult {
    let trigger = Position {
        x: 33294,
        y: 31677,
        floor: -15,
    };
    let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("behemoth"))
        .ok_or("terrain fixture")?;
    let world = super::quest_world_callbacks_fixtures::world(&callback, trigger)?;
    let local = super::quest_world_callbacks_fixtures::local;
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "quest_world_callbacks", false, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            world.map_revision_digest(),
            (
                i32::from(trigger.x) - 1,
                i32::from(trigger.y),
                -i16::from(trigger.floor),
            ),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let origin = local(Position {
            x: trigger.x - 1,
            ..trigger
        });
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        // Harsin's notebook (Ravager drop) and the pollen the player harvests.
        super::item_look_fixtures::seed_main_backpack(
            &h,
            &[
                ("oteryn:item.tibia.i11450", 1),
                ("oteryn:item.tibia.i21089", 15),
            ],
        )
        .await?;
        // The seed advances the root, which needs the progression state bound here.
        owner.admit_progression_session(&mut admitted).await;
        // Oramond's own questline, the placed glooth probe and both kills are
        // separate systems: their donor results are seeded, not built here.
        // Doubleday's probe report itself is driven below.
        seed(
            &h,
            &[
                (ORAMOND, oramond("to_take_roots/door"), 1),
                (ORAMOND, oramond("the_ancient_sewers/mission"), 22),
                (ORAMOND, oramond("voting_points"), 51),
                (ORAMOND, oramond("the_powder_of_the_stars/mission"), 1),
                (ORAMOND, oramond("probing/mission"), 2),
                (quest::QUEST, dark("mission11"), 1),
                (quest::QUEST, dark("mission18"), 1),
            ],
        )
        .await?;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;

        let [
            ezebeth,
            beggar,
            king,
            jacob,
            barazbaz,
            marvin,
            jondrin,
            sholley,
            roswitha,
            barnabas,
            ghost,
            terrence,
            doubleday,
        ] = install(
            &owner,
            &admitted,
            [
                "oteryn:npc.ezebeth",
                "oteryn:npc.a_beggar",
                "oteryn:npc.the_beggar_king",
                "oteryn:npc.jacob",
                "oteryn:npc.barazbaz",
                "oteryn:npc.marvin",
                "oteryn:npc.jondrin",
                "oteryn:npc.sholley",
                "oteryn:npc.roswitha",
                "oteryn:npc.barnabas_dee",
                "oteryn:npc.quandons_ghost",
                "oteryn:npc.terrence",
                "oteryn:npc.doubleday",
            ],
        )
        .await?;
        owner.states.chat.admit(
            admitted.game_session_id,
            "[|PLAYERNAME|] ${name} %s",
            owner.owner_now(),
        );
        owner.states.chat.set_npc_service(admitted.game_session_id);
        let mut command = 4000;
        let a = &admitted;
        let au = &authority;
        let o = &mut owner;

        // Missions 1 and 2: Ezebeth, the beggar, then the Beggar King.
        say(
            o,
            a,
            &mut command,
            ezebeth,
            &["hi", "mission", "assistance", "strange"],
        )
        .await?;
        say(o, a, &mut command, beggar, &["hi", "want", "yes"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission02")).await?, 1);
        let sewers = say(
            o,
            a,
            &mut command,
            king,
            &[
                "hi",
                "mission",
                "yes",
                "something",
                "traces",
                "abandoned sewers",
            ],
        )
        .await?;
        assert_eq!(sewers, reply(&callbacks, "beggar-king-sewers")?);
        assert_eq!(progress(o, a, au, &dark("mission02")).await?, 2);

        // Mission 4: the finished sewer repairs buy the permission.
        say(o, a, &mut command, jacob, &["hi", "abandoned sewers"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission04")).await?, 1);
        assert_eq!(
            progress(o, a, au, &oramond("the_ancient_sewers/mission")).await?,
            -1
        );
        // The task track is reset, so no Jacob rule answers the keyword again.
        command += 1;
        super::classic_quests_fixtures::talk_expecting(
            o,
            a,
            jacob,
            command,
            "abandoned sewers",
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
        )
        .await?;
        assert_eq!(
            receipts(
                &h,
                "oteryn:quest-reward/dark-trails-jacob-sewers-permission"
            )
            .await?,
            1,
            "the reset sewer task cannot buy the permission twice"
        );

        // Mission 5 is the aid 25001 ritual step-in. This harness world does not
        // carry that placement; `dark_trails_world_bindings` proves the real one.
        seed(&h, &[(quest::QUEST, dark("mission05"), 1)]).await?;
        // The seed bypasses the owner, so the session reads its quest tracks again.
        o.refresh_quest_session(a.game_session_id, true).await;
        say(o, a, &mut command, jacob, &["abandoned sewers", "report"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission06")).await?, 1);
        say(o, a, &mut command, barazbaz, &["hi", "ritual"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission07")).await?, 1);

        // Mission 8: one vote on the archives.
        say(
            o,
            a,
            &mut command,
            marvin,
            &["hi", "funding", "archives", "1", "yes"],
        )
        .await?;
        assert_eq!(progress(o, a, au, &dark("mission08")).await?, 1);
        assert_eq!(progress(o, a, au, &oramond("voting_points")).await?, 50);
        // Marvin holds the conversation now, so Barazbaz needs a new greeting.
        say(o, a, &mut command, barazbaz, &["hi", "abandoned sewers"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission09")).await?, 1);

        // Mission 10: Doubleday's probe report marks the probing task, then the
        // necrometer.
        say(o, a, &mut command, doubleday, &["hi", "probe"]).await?;
        assert_eq!(progress(o, a, au, &dark("oramond_task_probing")).await?, 1);
        assert_eq!(progress(o, a, au, &oramond("probing/mission")).await?, 3);
        say(o, a, &mut command, jondrin, &["hi", "necrometer", "yes"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission10")).await?, 1);
        assert_eq!(carried(&h, 21124).await?, 1);

        // Mission 12: the notebook is handed over.
        let notebook = say(o, a, &mut command, barazbaz, &["hi", "notebook"]).await?;
        assert_eq!(notebook, reply(&callbacks, "barazbaz-notebook")?);
        assert_eq!(progress(o, a, au, &dark("mission12")).await?, 1);
        assert_eq!(carried(&h, 11450).await?, 0);

        // Mission 13 needs fifty votes; Mission 14 is Roswitha.
        say(o, a, &mut command, sholley, &["hi", "friend"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission13")).await?, 1);
        say(o, a, &mut command, roswitha, &["hi", "harsin"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission14")).await?, 1);

        // Mission 14 step 2 is the uid 20001 corpse. This harness world does not
        // carry that placement; `dark_trails_world_bindings` proves the real one.
        seed(&h, &[(quest::QUEST, dark("mission14"), 2)]).await?;
        o.refresh_quest_session(a.game_session_id, true).await;
        say(o, a, &mut command, sholley, &["hi", "quandon"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission15")).await?, 1);

        // Mission 15: the pollen and the seance.
        say(o, a, &mut command, barnabas, &["hi", "seance", "yes"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission15")).await?, 2);
        assert_eq!(
            progress(o, a, au, &oramond("the_powder_of_the_stars/mission")).await?,
            -1
        );
        assert_eq!(carried(&h, 21089).await?, 0);
        // Leaving before the seance loses the talk topic; the paid state resumes
        // it without taking the pollen a second time.
        say(o, a, &mut command, sholley, &["hi"]).await?;
        let resumed = say(o, a, &mut command, barnabas, &["hi", "seance"]).await?;
        assert_eq!(
            resumed,
            ["Ah! Well done! Now we shall proceed with the seance, yes?"]
        );
        assert_eq!(
            receipts(&h, "oteryn:quest-reward/dark-trails-barnabas-pollen").await?,
            1
        );
        let seance = say(o, a, &mut command, barnabas, &["yes", "yes", "yes", "yes"]).await?;
        assert_eq!(seance, reply(&callbacks, "barnabas-seance")?);
        assert_eq!(progress(o, a, au, &dark("mission15")).await?, 3);

        // Missions 16 and 17: the ghost and Terrence.
        say(o, a, &mut command, ghost, &["hi"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission16")).await?, 1);
        say(o, a, &mut command, terrence, &["hi", "manway", "effort"]).await?;
        assert_eq!(progress(o, a, au, &dark("mission17")).await?, 1);

        // Mission 18 (Shargon) was seeded; Ezebeth grants the outfit once.
        say(o, a, &mut command, ezebeth, &["hi", "outfit"]).await?;
        assert_eq!(progress(o, a, au, &dark("outfit")).await?, 1);
        assert_eq!(
            receipts(&h, "oteryn:quest-reward/l3-glooth-engineer-base").await?,
            1
        );
        // The mission track moved on, so no Ezebeth rule answers the keyword again.
        command += 1;
        super::classic_quests_fixtures::talk_expecting(
            o,
            a,
            ezebeth,
            command,
            "outfit",
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
        )
        .await?;
        assert_eq!(
            receipts(&h, "oteryn:quest-reward/l3-glooth-engineer-base").await?,
            1
        );
        Ok(())
    })
}
