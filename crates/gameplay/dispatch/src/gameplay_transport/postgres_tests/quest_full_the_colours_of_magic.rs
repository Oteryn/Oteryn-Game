//! The authored green route. Prepare one looted envelope and two adjacent
//! fresh characters with starter bags. Neither character has a quest save.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, bind_admitted_lease,
    boss_rewards_fixtures::privacy,
    classic_quests_fixtures::install_positions,
    fixture::{Harness, debug, id},
    grizzly_npc_fixtures::wire::{talk, talk_refused, talk_with_final_reply},
    house_transfer_fixtures::RecoverySource,
    qengine_voucher_stories_fixtures::use_native,
    quest_world_callbacks_fixtures::{input_item, local, npc_scenario},
};
use crate::durability::{fresh_admission::FreshAdmissionStore, starter_grant::StarterTemplate};
use crate::gameplay_transport::connection::{
    ControllerBinding, FreshAdmissionAuthority, SessionContinuity,
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial_entities::EntityRef,
};

const NAME: &str = "the-colours-of-magic-green";

struct Contact {
    quest: String,
    npc: String,
    at: Position,
}

fn contact() -> TestResult<&'static Contact> {
    static CONTACT: std::sync::LazyLock<Result<Contact, String>> =
        std::sync::LazyLock::new(|| load_contact().map_err(|e| e.to_string()));
    CONTACT.as_ref().map_err(|e| e.clone().into())
}

fn load_contact() -> TestResult<Contact> {
    let claim = reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/chosen/colours/claim-green")
        .ok_or("green claim")?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/world/npc-placements/index.json"),
    )?)?;
    for path in index["shards"].as_array().ok_or("placements")? {
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(path.as_str().ok_or("shard")?))?)?;
        for record in data["records"].as_array().ok_or("records")? {
            let row = &record["declaration"];
            if row["npc"] == claim.npc {
                let mut at: Position = serde_json::from_value(row["cell"].clone())?;
                at.floor = -at.floor;
                return Ok(Contact {
                    quest: claim.quest,
                    npc: claim.npc,
                    at,
                });
            }
        }
    }
    Err("green representative placement".into())
}

#[test]
fn green_pair_and_chess_box_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            npc_scenario(contact()?.at, |owner, a, h| Box::pin(play(owner, a, h)))
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn participant(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    at: Position,
) -> TestResult<AdmittedSession> {
    let template = StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    let source = RecoverySource::start(h).await?;
    let (session, operation) =
        privacy::admit_peer_with_operation(h, &source.evidence, 1, false).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("guest transport")?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("guest fence")?;
    assert_ne!(
        fence.character_id,
        admitted.item_fence.ok_or("first fence")?.character_id
    );
    let generation = owner.active_generation.ok_or("generation")?;
    h.root
        .initialize_admission_equipment(
            owner.character,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            &operation,
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            owner.character,
            &h.node,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(
                generation.native_gameplay().ok_or("native")?,
            ),
            &template,
        )
        .await
        .map_err(debug)?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(actor, local(at))
            .map_err(debug)?;
        actor
    };
    bind_admitted_lease(&owner.runtime, actor, fence).await?;
    let mut guest = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(fence),
        controller: Some(ControllerBinding {
            transport,
            account_id: id(121),
        }),
        continuity: SessionContinuity::FRESH,
        ..*admitted
    };
    owner.admit_progression_session(&mut guest).await;
    {
        // The peer lives on the owner's runtime, not on one of new dependencies.
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Monk,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (3, 7_000_000),
                    owner.owner_now(),
                )
                .is_some()
        );
    }
    owner.admit_quest_session(&guest).await;
    guest.continuity.selected_capabilities = admitted.continuity.selected_capabilities;
    owner
        .states
        .chat
        .admit(session, "Yellow participant", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    Ok(guest)
}

async fn progress(
    h: &Harness,
    a: &AdmittedSession,
    stage: i64,
    colour: i64,
    complete: bool,
) -> TestResult {
    let actual: (i64, i64, bool) = sqlx::query_as(
        "SELECT max(t.value) FILTER (WHERE t.track_key='oteryn:quest-progress/chosen/colours/stage'),
                coalesce(max(t.value) FILTER (WHERE t.track_key='oteryn:quest-progress/chosen/colours/colour'),0),
                s.completed_character_revision IS NOT NULL
         FROM game_character_quest_states s JOIN game_character_quest_tracks t USING(character_id,quest_key)
         WHERE s.character_id=encode($1,'hex')::uuid AND s.quest_key=$2 GROUP BY s.completed_character_revision")
        .bind(a.item_fence.ok_or("character")?.character_id.as_bytes().as_slice())
        .bind(&contact()?.quest)
        .fetch_one(&h.pool).await?;
    assert_eq!(actual, (stage, colour, complete));
    Ok(())
}

async fn carried(h: &Harness, a: &AdmittedSession, item: u16) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i
        JOIN game_item_container_entries e USING(item_instance_id)
        WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2")
        .bind(a.item_fence.ok_or("character")?.character_id.as_bytes().as_slice()).bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?)
}

async fn pair(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    peer: &AdmittedSession,
) -> TestResult {
    let actor = peer.runtime_actor.ok_or("yellow actor")?;
    let source = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i12228", "definition-r1"))
        .ok_or("remaining blue powder")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: Some(EntityRef {
            identity: actor.placement_identity(),
            generation: actor.actor_local_generation(),
        }),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (end, result, _) = super::rust_lottery_fixtures::exchange(
        owner,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(source),
        None,
    )
    .await?;
    *a = end;
    assert_eq!(result, UseDisposition::Committed, "blue on yellow");
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    eprintln!("POSTGRES_CASE_STARTED {NAME} after database admission");
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3, 4, 6, 11, 15, 18],
        )
        .ok_or("NPC and item capabilities")?;
    let at = contact()?.at;
    let [npc] = install_positions(owner, a, [&contact()?.npc], [at]).await?;
    let start = Position { x: at.x - 1, ..at };
    let mut peer = participant(
        owner,
        a,
        h,
        Position {
            y: start.y - 1,
            ..start
        },
    )
    .await?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: start,
            item: "oteryn:item.tibia.i12204".into(),
            count: 1,
        },
        875,
        true,
    )
    .await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    use_native(owner, a, 12204, UseDisposition::Committed).await?;
    progress(h, a, 1, 0, false).await?;
    assert_eq!(carried(h, a, 12204).await?, 0);
    assert_eq!(carried(h, a, 12205).await?, 1);
    assert_eq!(carried(h, a, 12208).await?, 1);
    use_native(owner, a, 12208, UseDisposition::Committed).await?;
    progress(h, a, 2, 1, false).await?;
    assert_eq!(carried(h, a, 12208).await?, 0);
    assert_eq!(carried(h, a, 12228).await?, 1);
    let first = a.continuity.next_command_id;
    talk_refused(owner, a, npc, &[(first, "hi"), (first + 1, "chess")]).await?;
    progress(h, a, 2, 1, false).await?;
    assert_eq!(carried(h, a, 18339).await?, 0);

    talk_with_final_reply(
        owner,
        &mut peer,
        npc,
        &[(1, "hi"), (2, "colours yellow")],
        "Here is yellow powder and a letter. Use the powder on yourself, then use the rest on a player marked red.",
    )
    .await?;
    progress(h, &peer, 1, 0, false).await?;
    assert_eq!(carried(h, &peer, 12205).await?, 1);
    assert_eq!(carried(h, &peer, 12207).await?, 1);
    use_native(owner, &mut peer, 12207, UseDisposition::Committed).await?;
    progress(h, &peer, 2, 2, false).await?;
    assert_eq!(carried(h, &peer, 12207).await?, 0);
    assert_eq!(carried(h, &peer, 12227).await?, 1);
    assert_eq!(achievement_count(h).await?, 0);
    pair(owner, a, &peer).await?;
    assert_eq!(
        achievement_count(h).await?,
        1,
        "joining Fern earns I Did My Part"
    );
    assert_eq!(carried(h, a, 18339).await?, 0);
    progress(h, a, 3, 3, false).await?;
    progress(h, &peer, 2, 2, false).await?;
    assert_eq!(carried(h, &peer, 12227).await?, 1);
    assert_eq!(carried(h, a, 12228).await?, 0);

    let first = a.continuity.next_command_id;
    talk(owner, a, npc, &[(first, "hi"), (first + 1, "chess")]).await?;
    progress(h, a, 5, 3, true).await?;
    assert_eq!(carried(h, a, 18339).await?, 1);
    let first = a.continuity.next_command_id;
    talk_refused(owner, a, npc, &[(first, "hi"), (first + 1, "chess")]).await?;
    progress(h, a, 5, 3, true).await?;
    assert_eq!(carried(h, a, 18339).await?, 1);
    assert_eq!(achievement_count(h).await?, 1);
    Ok(())
}

async fn achievement_count(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements
         WHERE achievement_key='oteryn:achievement/i_did_my_part'
         AND account_id=encode($1,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?)
}
