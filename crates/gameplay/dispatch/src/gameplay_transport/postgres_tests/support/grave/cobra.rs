//! Optional after Jack. A refused lever must leave the party on its pad and
//! must not spend the admission before the miniboss deaths.
use super::*;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    rows: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
) -> TestResult {
    let lever = callback(rows, "scarlett-lever")?;
    let at = lever.selector.position.ok_or("lever")?;
    let art = lever.selector.appearance.ok_or("lever art")?;
    let pad = lever.effects.encounter.as_ref().ok_or("room")?.players[0].from;
    let go = super::super::quest_world_callbacks_fixtures::local;
    for (name, site, id) in [
        ("custodian", "custodian", 21300),
        ("guard_captain_quaid", "quaid", 21301),
    ] {
        move_ritual_player(owner, a, go(pad)).await?;
        owner.refresh_quest_session(a.game_session_id, true).await;
        assert_ne!(use_at(owner, a, at, art).await?, UseDisposition::Committed);
        assert_at(owner, a, pad).await?;
        let paid:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_boss_cooldowns WHERE boss_key='oteryn:boss.scarlett_etzel'").fetch_one(&h.pool).await?;
        assert_eq!(paid, 0);
        let objective = oteryn_gameplay_quests::quest::death_objectives::load()
            .map_err(debug)?
            .iter()
            .find(|o| o.key.ends_with(&format!("grave-cobra-{site}")))
            .ok_or("miniboss")?;
        let spawn = objective.guardian.as_ref().ok_or("spawn")?.position;
        move_ritual_player(
            owner,
            a,
            go(Position {
                x: spawn.x - 1,
                ..spawn
            }),
        )
        .await?;
        assert!(owner.refresh_quest_guardians(a.game_session_id).await);
        let boss = guardian(owner, spawn).await?.ok_or("miniboss")?;
        super::super::questpc7_native_deaths_fixtures::lethal_creature(
            owner,
            a,
            boss,
            id,
            &format!("oteryn:creature.{name}"),
        )
        .await?;
        owner.refresh_quest_session(a.game_session_id, true).await;
        assert_eq!(value(owner, a, &objective.counter).await?, 1);
        assert_eq!(value(owner, a, QUESTLINE).await?, 5);
    }
    move_ritual_player(owner, a, go(pad)).await?;
    assert_eq!(use_at(owner, a, at, art).await?, UseDisposition::Committed);
    ritual_actor(owner, "scarlett_etzel").await?;
    Ok(())
}
