use super::classic_quests_fixtures::{progress, talk};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

use super::fixture::{Harness, debug, id};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};

use crate::foundation::{CommandId, CommandRef};

use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};

use crate::map::overlay::TilePos;

use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition,
};

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use std::sync::Arc;

const QUEST: &str = "oteryn:quest.wrath_of_the_emperor_quest";

const STAGE: &str = "oteryn:quest-progress/chosen/wrath/stage";

const MAG: &str = "oteryn:quest-progress/chosen/wrath/magistrati";

const NOBLE: &str = "oteryn:quest-progress/chosen/wrath/nobles";

pub(super) fn require_bindings() -> TestResult {
    eprintln!(
        "POSTGRES_CASE_STARTED questpc8_wrath_imperial_hunt after PostgreSQL fixture initialization"
    );
    assert!(
        oteryn_gameplay_quests::quest::death_objectives::load()?
            .iter()
            .any(|o| o.key == "oteryn:quest-death/wrath-magistratus"),
        "WRATH_IMPERIAL_HUNT_RED: missing native imperial objectives"
    );
    Ok(())
}

pub(super) fn world() -> TestResult<crate::map::boot::BundleWorld> {
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, _) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let native = controller
        .active()
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    super::questpc8_native_slice::world(
        native,
        &[
            (33077, 31215, 33087, 31225, -7),
            (33055, 31140, 33090, 31200, -3),
            (33101, 31116, 33109, 31124, -12),
            (33237, 31208, 33247, 31220, -10),
        ],
        &[],
        TilePos {
            x: 33081,
            y: 31220,
            floor: -7,
        },
    )
}

async fn refused(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    npc: EntityRef,
    command: u64,
    text: &str,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let result = owner
        .npc_talk(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command,
                item_fence: Some(fence.item_fence()),
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            },
        )
        .await;
    assert_eq!(result.disposition, NpcIntentDisposition::Rejected);
    assert!(!result.unknown);
    Ok(())
}

async fn noble_counter(h: &Harness) -> TestResult<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(NOBLE)
    .fetch_optional(&h.pool)
    .await?)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    legacy: bool,
) -> TestResult {
    use super::qengine_voucher_stories_fixtures::{quantity, use_native};
    use oteryn_gameplay_quests::quest::wrath_sleeping_dragon as dream;

    let [npc, zizzle, dragon] = super::questpc8_wrath_hunt_npc::install(owner, admitted).await?;
    owner.admit_premium(id(40), admitted.game_session_id);
    // Zlak's read-only offer uses the admitted account's settled Premium view.
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    if legacy {
        let canonical = owner.quest_catalogue.clone().ok_or("catalogue")?;
        let setup = "oteryn:quest-transition/questpc8-fixture-imperial-hunt-ready";
        let catalogue = Arc::new(
            canonical
                .with_fixture_transition(QuestTransition {
                    world_change: None,
                    key: setup.into(),
                    quest: QUEST.into(),
                    effects: vec![QuestEffect {
                        track: "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission06"
                            .into(),
                        from: QuestComparison::Any,
                        effect: QuestEffectKind::Set(5),
                    }],
                    completes: false,
                    experience: None,
                })
                .map_err(debug)?,
        );
        owner.quest_catalogue = Some(catalogue.clone());
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        {
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let result = slot
                .commit_quest_transition(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    QuestTransitionRequest {
                        transition_key: setup.into(),
                        cause: QuestCause::Command(CommandRef::new(
                            admitted.game_session_id,
                            CommandId::new(8000).map_err(debug)?,
                        )),
                    },
                    catalogue,
                )
                .await
                .map_err(debug)?;
            assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
        }
        // Model an unfinished save from the train base, including its original receipt pin.
        let prior = "43fbc448d162ab6f6801c1de3b566669a10d2bee97b27b1fc10058a9ff7d99cd";
        let mut saved = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *saved)
            .await?;
        for statement in [
            "UPDATE game_character_quest_states SET definition_hash=decode($1,'hex') WHERE character_id=encode($2,'hex')::uuid AND quest_key=$3",
            "UPDATE game_character_quest_receipts SET definition_hash=decode($1,'hex') WHERE character_id=encode($2,'hex')::uuid AND quest_key=$3",
        ] {
            let updated = sqlx::query(statement)
                .bind(prior)
                .bind(id(41).as_slice())
                .bind(QUEST)
                .execute(&mut *saved)
                .await?;
            assert_eq!(updated.rows_affected(), 1);
        }
        saved.commit().await?;
        owner.quest_catalogue = Some(canonical);
    }
    let mut prerequisites = vec![(STAGE.to_owned(), 5)];
    if legacy {
        prerequisites.push((dream::QUESTLINE.to_owned(), 23));
    }
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &prerequisites,
        203,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    talk(owner, admitted, npc, 8001, "hi").await?;
    if legacy {
        assert_eq!(noble_counter(h).await?, None);
        let offer = talk(owner, admitted, npc, 8002, "imperial hunt").await?;
        assert!(
            offer
                .iter()
                .any(|line| line.contains("six imperial nobles?"))
        );
        talk(owner, admitted, npc, 8003, "yes").await?;
        assert_eq!(
            progress(owner, admitted, authority, dream::QUESTLINE).await?,
            24
        );
        assert_eq!(noble_counter(h).await?, Some(0));
    } else {
        refused(owner, admitted, npc, 8002, "imperial report").await?;
        talk(owner, admitted, npc, 8003, "imperial hunt").await?;
        assert_eq!(progress(owner, admitted, authority, MAG).await?, 0);
        assert_eq!(noble_counter(h).await?, None);
        super::questpc8_mystery_geometry_fixtures::arrive(
            owner,
            admitted,
            TilePos {
                x: 33083,
                y: 31217,
                floor: -7,
            },
        )
        .await?;
        super::grizzly_npc_fixtures::questpc8_campaign::hunt(
            owner,
            admitted,
            "oteryn:creature.lizard_magistratus",
            1,
            8100,
        )
        .await?;
        assert_eq!(
            progress(owner, admitted, authority, MAG).await?,
            1,
            "Crystal credits the hunt on every floor"
        );
        super::questpc8_mystery_geometry_fixtures::arrive(
            owner,
            admitted,
            TilePos {
                x: 33079,
                y: 31192,
                floor: -3,
            },
        )
        .await?;
        super::grizzly_npc_fixtures::questpc8_campaign::hunt(
            owner,
            admitted,
            "oteryn:creature.lizard_magistratus",
            2,
            8101,
        )
        .await?;
        super::grizzly_npc_fixtures::questpc8_campaign::hunt(
            owner,
            admitted,
            "oteryn:creature.lizard_noble",
            7,
            8102,
        )
        .await?;
        assert_eq!(progress(owner, admitted, authority, MAG).await?, 3);
        assert_eq!(
            progress(
                owner,
                admitted,
                authority,
                "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission06"
            )
            .await?,
            4
        );
        assert_eq!(
            noble_counter(h).await?,
            None,
            "noble kills before the Office Job report earn no credit"
        );
        super::questpc8_mystery_geometry_fixtures::arrive(
            owner,
            admitted,
            TilePos {
                x: 33081,
                y: 31220,
                floor: -7,
            },
        )
        .await?;
        talk(owner, admitted, npc, 8200, "hi").await?;
        refused(owner, admitted, npc, 8201, "imperial report").await?;
        assert_eq!(
            progress(owner, admitted, authority, STAGE).await?,
            5,
            "kills with wrong quotas cannot advance"
        );
        owner
            .states
            .quest_sessions
            .lock()
            .map_err(debug)?
            .remove(&admitted.game_session_id);
        owner.admit_quest_session(admitted).await;
        super::questpc8_mystery_geometry_fixtures::arrive(
            owner,
            admitted,
            TilePos {
                x: 33079,
                y: 31192,
                floor: -3,
            },
        )
        .await?;
        super::grizzly_npc_fixtures::questpc8_campaign::hunt(
            owner,
            admitted,
            "oteryn:creature.lizard_magistratus",
            1,
            8103,
        )
        .await?;
        assert_eq!(progress(owner, admitted, authority, MAG).await?, 4);
        assert_eq!(
            progress(
                owner,
                admitted,
                authority,
                "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission06"
            )
            .await?,
            5
        );
        super::questpc8_mystery_geometry_fixtures::arrive(
            owner,
            admitted,
            TilePos {
                x: 33081,
                y: 31220,
                floor: -7,
            },
        )
        .await?;
        talk(owner, admitted, npc, 8202, "hi").await?;
        talk(owner, admitted, npc, 8203, "tell me about the mission").await?;
        assert_eq!(noble_counter(h).await?, Some(0));
    }
    assert_eq!(progress(owner, admitted, authority, NOBLE).await?, 0);
    refused(owner, admitted, npc, 8205, "imperial report").await?;
    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        TilePos {
            x: 33079,
            y: 31192,
            floor: -3,
        },
    )
    .await?;
    super::grizzly_npc_fixtures::questpc8_campaign::hunt(
        owner,
        admitted,
        "oteryn:creature.lizard_noble",
        1,
        8110,
    )
    .await?;
    assert_eq!(progress(owner, admitted, authority, NOBLE).await?, 1);
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission07"
        )
        .await?,
        2
    );
    super::grizzly_npc_fixtures::questpc8_campaign::hunt(
        owner,
        admitted,
        "oteryn:creature.lizard_noble",
        6,
        8111,
    )
    .await?;
    assert_eq!(progress(owner, admitted, authority, NOBLE).await?, 6);
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission07"
        )
        .await?,
        6
    );
    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        TilePos {
            x: 33081,
            y: 31220,
            floor: -7,
        },
    )
    .await?;
    talk(owner, admitted, npc, 8210, "hi").await?;
    talk(owner, admitted, npc, 8211, "mission").await?;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 6);
    let questline = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/questline";
    assert_eq!(progress(owner, admitted, authority, questline).await?, 24);
    if legacy {
        return Ok(());
    }
    talk(owner, admitted, npc, 8214, "bye").await?;
    talk(owner, admitted, npc, 8215, "hi").await?;
    talk(owner, admitted, npc, 8216, "tell me about the mission").await?;
    assert_eq!(progress(owner, admitted, authority, questline).await?, 24);
    // The transport retains a successful command result after the topic advances.
    // Send the identical command twice on one connection and require DuplicateReplay.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3],
        )
        .ok_or("NPC dialogue capability")?;
    let next = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk(
        owner,
        admitted,
        npc,
        &[
            (next, "hi"),
            (next + 1, "tell me about the mission"),
            (next + 2, "mission"),
            (next + 2, "mission"),
        ],
    )
    .await?;
    for (track, value) in [
        ("questline", 25),
        ("mission08", 1),
        ("mission09", 0),
        ("interdimensional_potion", 0),
    ] {
        assert_eq!(
            progress(
                owner,
                admitted,
                authority,
                &format!("oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/{track}")
            )
            .await?,
            value
        );
    }
    let openings: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND transition_key='oteryn:quest-reward/chosen/wrath/uninvited-guests' AND cause_ordinal=$2")
        .bind(id(41).as_slice()).bind(i64::try_from(next + 2)?).fetch_one(&h.pool).await?;
    assert_eq!(openings, 1);
    refused(owner, admitted, npc, 8218, "imperial report").await?;
    let receipts:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND transition_key='oteryn:quest-reward/chosen/wrath/imperial-report'").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(receipts, 1);
    talk(owner, admitted, npc, 8219, "bye").await?;
    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        TilePos {
            x: 33103,
            y: 31119,
            floor: -12,
        },
    )
    .await?;
    talk(owner, admitted, zizzle, 8220, "hi").await?;
    talk(owner, admitted, zizzle, 8221, "mission").await?;
    assert_eq!(
        progress(owner, admitted, authority, dream::QUESTLINE).await?,
        26
    );
    let palace = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission08";
    assert_eq!(progress(owner, admitted, authority, palace).await?, 2);
    let question = talk(owner, admitted, zizzle, 8222, "mission").await?;
    assert_eq!(
        talk(owner, admitted, zizzle, 8223, "mission yes").await?,
        question
    );
    assert_eq!(
        progress(owner, admitted, authority, dream::QUESTLINE).await?,
        26
    );
    assert_eq!(quantity(h, 11372).await?, 0);
    assert_eq!(quantity(h, 11426).await?, 0);
    talk(owner, admitted, zizzle, 8224, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, dream::QUESTLINE).await?,
        27
    );
    assert_eq!(
        progress(owner, admitted, authority, dream::POTION).await?,
        0
    );
    assert_eq!(
        progress(owner, admitted, authority, dream::MISSION).await?,
        1
    );
    assert_eq!(quantity(h, 11372).await?, 1);
    assert_eq!(quantity(h, 11426).await?, 1);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("native item capabilities")?;
    use_native(
        owner,
        admitted,
        11372,
        oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
    )
    .await?;
    assert_eq!(quantity(h, 11372).await?, 0);
    assert_eq!(
        progress(owner, admitted, authority, dream::POTION).await?,
        1
    );
    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        TilePos {
            x: 33242,
            y: 31214,
            floor: -10,
        },
    )
    .await?;
    talk(owner, admitted, dragon, 8229, "hi").await?;
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../content/dialogues/quests-2/wrath-sleeping-dragon.json"
    ))?;
    let entry = talk(
        owner,
        admitted,
        dragon,
        8230,
        source["entry_keyword"].as_str().ok_or("dream word")?,
    )
    .await?;
    assert_eq!(serde_json::to_value(entry)?, source["entry_messages"]);
    for (index, step) in source["steps"]
        .as_array()
        .ok_or("dream steps")?
        .iter()
        .enumerate()
    {
        let lines = talk(
            owner,
            admitted,
            dragon,
            8231 + u64::try_from(index)?,
            step["keyword"].as_str().ok_or("dream step")?,
        )
        .await?;
        assert_eq!(serde_json::to_value(lines)?, step["messages"]);
    }
    assert_eq!(
        progress(owner, admitted, authority, dream::QUESTLINE).await?,
        28
    );
    let achievements = h
        .root
        .read_account_achievements(
            authority,
            admitted.controller.ok_or("controller")?.account_id,
            1000,
        )
        .await
        .map_err(debug)?;
    assert!(
        achievements
            .iter()
            .any(|a| a.achievement_key == "oteryn:achievement/wayfarer")
    );
    super::questpc8_wrath_dream::after(owner, admitted, dragon, h, authority).await?;
    eprintln!("POSTGRES_WRATH_IMPERIAL_NATIVE_EXACT_FOUR_SIX_COLD_REPLAY_PASS");
    Ok(())
}
