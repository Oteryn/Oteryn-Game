use super::classic_quests_fixtures::{install, progress, talk};

use super::fixture::Harness;

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

pub(super) const PREFIX: &str = "oteryn:quest-progress/quest/u11_50/dangerous_depths/";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult<oteryn_protocol_oteryn::world_spatial_entities::EntityRef> {
    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("QUESTPC2_GNOMUS_POSTGRES_SERVER_VERSION={version}");
    let [npc] = install(owner, admitted, ["oteryn:npc.gnomus"]).await?;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
        .fetch_one(&h.pool)
        .await?;
    talk(owner, admitted, npc, 34000, "hi").await?;
    super::questpc2_oldrak_fixtures::unoffered_yes(owner, admitted, npc, 34001).await?;
    // Unlike Albinius's independent ifs, this source elseif only offers here.
    let combined = talk(owner, admitted, npc, 34002, "ordnance yes").await?;
    assert_eq!(
        combined.len(),
        5,
        "source ordnance briefing missing: {combined:?}"
    );
    assert_eq!(
        progress(owner, admitted, authority, &format!("{PREFIX}questline")).await?,
        0
    );
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            &format!("{PREFIX}gnomes/ordnance")
        )
        .await?,
        0
    );
    // An unimplemented task must never leave the previous ordnance offer usable.
    talk(owner, admitted, npc, 34003, "measurements").await?;
    talk(owner, admitted, npc, 34004, "yes").await?;
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            &format!("{PREFIX}gnomes/ordnance")
        )
        .await?,
        0,
        "unsupported measurements must invalidate the old ordnance confirmation"
    );
    talk(owner, admitted, npc, 34005, "bye").await?;
    talk(owner, admitted, npc, 34006, "hi").await?;
    super::questpc2_oldrak_fixtures::unoffered_yes(owner, admitted, npc, 34007).await?;
    assert_eq!(
        progress(owner, admitted, authority, &format!("{PREFIX}questline")).await?,
        0
    );
    let offer = talk(owner, admitted, npc, 34008, "ordnance").await?;
    assert_eq!(offer.len(), 5);
    assert!(offer[2].contains("reinforcements arrive at the crystal teleporter"));
    let accepted = talk(owner, admitted, npc, 34009, "yes").await?;
    assert_eq!(accepted.len(), 2);
    assert!(accepted[0].starts_with("Excellent, just follow the path"));
    assert_eq!(
        progress(owner, admitted, authority, &format!("{PREFIX}questline")).await?,
        1
    );
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            &format!("{PREFIX}gnomes/ordnance")
        )
        .await?,
        1
    );
    for field in [
        "gnomes/gnomes_count",
        "gnomes/crawlers_count",
        "gnomes/time_task_ordnance",
        "gnomes/points",
    ] {
        assert_eq!(
            progress(owner, admitted, authority, &format!("{PREFIX}{field}")).await?,
            0,
            "an admission is not an earned escort or reward"
        );
    }
    super::questpc2_oldrak_fixtures::unoffered_yes(owner, admitted, npc, 34010).await?;
    let pending = talk(owner, admitted, npc, 34011, "ordnance").await?;
    assert!(
        pending
            .iter()
            .any(|s| s == "Come back when you have finished your job.")
    );
    super::questpc2_oldrak_fixtures::unoffered_yes(owner, admitted, npc, 34012).await?;
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        after - before,
        1,
        "only the accepted admission creates a receipt"
    );
    Ok(npc)
}

pub(super) async fn escort_turn_in(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    npc: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    bonus: bool,
) -> TestResult {
    use super::fixture::debug;
    use crate::durability::quest_state::escort::EscortStep;
    use crate::foundation::MovementLocalPosition;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_gameplay_quests::quest::{QuestComparison, world_callbacks::escort::rules};

    let rule = rules()?.iter().find(|rule| {
        rule.creature.ends_with(if bonus { ".gnome_pack_crawler" } else { ".lost_gnome" })
    }).ok_or("escort rule")?;
    let catalogue = owner.quest_catalogue.as_deref().ok_or("quest catalogue")?;
    let transition = rule.transition(catalogue).ok_or("escort transition")?;
    let effect = transition.effects.first().ok_or("counter")?;
    let QuestComparison::Lt(cap) = effect.from else { return Err("counter cap".into()) };
    let session = admitted.game_session_id;
    let fence = owner.current_quest_fence(session).await.map_err(|()| "fence")?.ok_or("fence")?;
    let character = fence.character_id;
    // Fixture prior rescues. The last credit comes from the movement occurrence
    // below, and the jar, points, deadline and stage use the actual NPC writer.
    let mut setup = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *setup).await?;
    let target = rule.positions.first().ok_or("escort target")?;
    let at = super::quest_world_callbacks_fixtures::local(*target);
    let gnomes = rules()?.iter().find(|r| r.creature.ends_with(".lost_gnome")).ok_or("gnome rule")?;
    let gnome_credit = &gnomes.transition(catalogue).ok_or("gnome transition")?.effects[0];
    let QuestComparison::Lt(gnome_cap) = gnome_credit.from else { return Err("gnome cap".into()) };
    for (track, value) in [
        (rule.stage_track.as_str(), rule.stage),
        (gnome_credit.track.as_str(), if bonus { gnome_cap } else { gnome_cap - 1 }),
        (effect.track.as_str(), cap - 1),
    ] {
        let updated = sqlx::query("UPDATE game_character_quest_tracks SET value=$3 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
            .bind(character.as_bytes().as_slice()).bind(track).bind(value).execute(&mut *setup).await?;
        assert_eq!(updated.rows_affected(), 1);
    }
    setup.commit().await?;
    let event = {
        let mut runtime = owner.runtime.lock().await;
        let native = owner.active_generation.and_then(|active| active.native_gameplay()).ok_or("native gameplay")?;
        native.install_companion_policies(&mut runtime).map_err(debug)?;
        let health = runtime.companion_policy(&rule.creature).map_err(debug)?.maximum_health;
        let from = MovementLocalPosition { x: at.x + 1, ..at };
        let monster = runtime.admit_encounter_actor(&rule.creature, health, from).map_err(debug)?;
        runtime.install_creature_policy(monster, &rule.creature).map_err(debug)?;
        let before = runtime.read_actor_position(monster).map_err(debug)?;
        let mut event = EscortStep::prepare(&runtime, monster, before, at, rule.appearance).ok_or("escort preflight")?;
        assert!(event.recipients().iter().any(|r| r.session == session));
        runtime.note_rotten_movement_time(owner.owner_now().get()).map_err(debug)?;
        runtime.borrow_movement_position().commit_cardinal(before, at).map_err(debug)?;
        let occurrence = runtime.committed_movement_occurrence(monster).map_err(debug)?.ok_or("committed monster movement")?;
        event.bind_movement(occurrence).ok_or("escort occurrence")?;
        event
    };
    let permit = owner.spell_lane_permit().await.map_err(debug)?;
    let mut slot = owner.revision_sequencer.acquire(character).await;
    for _ in 0..2 {
        let credited = owner.root.commit_escort_step(&permit, authority, owner.holder, &event, &[fence], catalogue)
            .await.map_err(debug)?;
        assert_eq!(credited, vec![session]);
    }
    slot.observe_endgame_progression();
    drop(slot);
    drop(permit);
    // The live escort drain refreshes every credited session (spite_step/creature.rs).
    owner.refresh_quest_session(session, false).await;
    assert_eq!(progress(owner, admitted, authority, &effect.track).await?, cap);
    talk(owner, admitted, npc, 34013, "hi").await?;
    let reply = talk(owner, admitted, npc, 34014, "ordnance").await?;
    assert!(reply.iter().any(|line| line.contains("Please return to me later")));
    // One task point, and one more for the extra objective (TibiaWiki, Dangerous Depths Quest).
    // The donor adds them to its unset value -1, so its first report counts one less.
    let points = format!("{PREFIX}gnomes/points");
    assert_eq!(progress(owner, admitted, authority, &points).await?, if bonus { 2 } else { 1 });
    assert_eq!(progress(owner, admitted, authority, &rule.stage_track).await?, 3);
    let cooldown = talk(owner, admitted, npc, 34015, "ordnance").await?;
    assert!(cooldown.iter().any(|line| line == "I don't need your help for now. Come back later."));
    assert_eq!(progress(owner, admitted, authority, &points).await?, if bonus { 2 } else { 1 });
    Ok(())
}
