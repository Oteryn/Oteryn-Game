//! Edron Academy sites from Crystal startup/tables/container_{misc,books_3}.lua.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
    quest_world_callbacks_fixtures as world,
    questpc7_ferumbras_fixtures::{use_at, value},
    questpc7_grimvale_story_fixtures::carried,
    questpc7_outfit_items_fixtures::talk,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial_entities::EntityRef};

const DANIEL: Position = Position {
    x: 33192,
    y: 31796,
    floor: -7,
};
const MILOS: Position = Position {
    x: 33258,
    y: 31823,
    floor: -3,
};
const NOTES: [(Position, u16, u32); 4] = [
    (
        Position {
            x: 33267,
            y: 31836,
            floor: -3,
        },
        2436,
        27372,
    ),
    (
        Position {
            x: 33268,
            y: 31830,
            floor: -4,
        },
        2436,
        27371,
    ),
    (
        Position {
            x: 33269,
            y: 31836,
            floor: -4,
        },
        2436,
        27443,
    ),
    (
        Position {
            x: 33268,
            y: 31850,
            floor: -8,
        },
        2469,
        27370,
    ),
];
pub(super) const CONTACTS: [Position; 2] = [DANIEL, MILOS];
fn beside(p: Position) -> Position {
    Position { y: p.y + 1, ..p }
}
pub(super) fn cells() -> impl Iterator<Item = (Position, u16)> {
    CONTACTS
        .into_iter()
        .map(|p| (p, 100))
        .chain(NOTES.map(|(p, id, _)| (p, id)))
        .flat_map(|(p, id)| [(p, id), (beside(p), 100)])
}
async fn visit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult {
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(
            a.runtime_actor.ok_or("actor")?,
            a.game_session_id,
            Some(world::local(p)),
            |_| true,
        )
        .map_err(debug)?;
    Ok(())
}
pub(super) async fn investigate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    daniel: EntityRef,
    milos: EntityRef,
    back: Position,
) -> TestResult {
    let track = "oteryn:quest-progress/questpc7/grimvale/edron";
    visit(owner, a, beside(DANIEL)).await?;
    let mut seq = a.continuity.next_command_id;
    talk(owner, a, daniel, &mut seq, "curse").await?;
    super::qengine_rewards_fixtures::talk(owner, a, daniel, seq, "yes").await?;
    assert_eq!(value(owner, a, track).await?, 1);
    visit(owner, a, beside(MILOS)).await?;
    let mut seq = a.continuity.next_command_id;
    talk(owner, a, milos, &mut seq, "curse").await?;
    assert_eq!(value(owner, a, track).await?, 2);
    for (index, (p, id, item)) in NOTES.into_iter().enumerate() {
        if index == 3 {
            visit(owner, a, beside(MILOS)).await?;
            let mut seq = a.continuity.next_command_id;
            talk(owner, a, milos, &mut seq, "notes").await?;
            assert_eq!(value(owner, a, track).await?, 2);
            assert_eq!(carried(h, 27464).await?, 0);
            assert_eq!(carried(h, 27465).await?, 0);
        }
        visit(owner, a, beside(p)).await?;
        assert_eq!(use_at(owner, a, p, id).await?, UseDisposition::Committed);
        assert_ne!(use_at(owner, a, p, id).await?, UseDisposition::Committed);
        assert_eq!(carried(h, item).await?, 1);
    }
    visit(owner, a, beside(MILOS)).await?;
    for _ in 0..2 {
        let mut seq = a.continuity.next_command_id;
        talk(owner, a, milos, &mut seq, "notes").await?;
        assert_eq!(value(owner, a, track).await?, 3);
        assert_eq!(carried(h, 27464).await?, 1);
        assert_eq!(carried(h, 27465).await?, 1);
    }
    visit(owner, a, back).await
}
