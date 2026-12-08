use super::classic_quests_fixtures::{install_published, talk, travel};
use super::fixture::{Harness, debug};
use super::nihaka_fixtures::{prerequisites, track};
use super::quest_world_callbacks_fixtures::{local, native_journal_description_and_resume};
use super::shards_research_fixtures::{interact_from, quantity};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{world_object::*, world_spatial_entities::EntityRef};

pub(super) const VARIANT: &str = "mountainous";
pub(super) const START: Position = at(33722, 32765, 4);
const KAUMUDI: Position = at(33705, 32765, 7);
const VRISAKI: Position = at(33779, 32733, 2);
const SHRINE: Position = at(33776, 32733, 2);
const SHRINE_APPROACH: Position = at(33777, 32733, 2);
const CAGE: Position = at(33727, 32822, 4);
const CAGE_APPROACH: Position = at(33727, 32823, 4);
const WALL: Position = at(33627, 32775, 9);
const WALL_APPROACH: Position = at(33627, 32776, 9);
const HIDDEN_ROOM: Position = at(33627, 32773, 9);
const EGG_STONE: Position = at(33627, 32769, 9);
const EGG_APPROACH: Position = at(33627, 32770, 9);

const fn at(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[KAUMUDI, VRISAKI, SHRINE, CAGE, WALL, EGG_STONE],
    )
}

async fn dialogue(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    keyword: &str,
) -> TestResult {
    for phrase in ["hi", keyword] {
        let command = admitted.continuity.next_command_id;
        talk(owner, admitted, npc, command, phrase).await?;
    }
    Ok(())
}

async fn carve(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("Ice Chisel item index")?;
    let chisel = index
        .definition_ref("Item", "oteryn:item.tibia.i39578", "definition-r1")
        .ok_or("Icicle Chisel definition")?;
    let cube = index
        .definition_ref("Item", "oteryn:item.tibia.i7441", "definition-r1")
        .ok_or("Ice Cube definition")?;
    let frame = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("chisel handle")?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            std::num::NonZeroU64::new(2).ok_or("cube handle")?,
        )),
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (continued, outcome, _) = super::item_craft_fixtures::exchange_carried(
        owner,
        admitted,
        command,
        &frame,
        Some(chisel),
        Some(cube),
    )
    .await?;
    assert_eq!(outcome, UseDisposition::Committed);
    Ok(continued)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prerequisites(
        h,
        owner,
        admitted,
        &[
            ("story", 10),
            ("observatory", 8),
            ("lovers-married", 2),
            ("timira-defeated", 1),
        ],
    )
    .await?;
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[
            ("oteryn:item.tibia.i39418", 1),
            ("oteryn:item.tibia.i39573", 1),
            ("oteryn:item.tibia.i7441", 1),
        ],
    )
    .await?;
    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?.npcs;
    let [saraki, kaumudi, vrisaki] = install_published(
        owner,
        admitted,
        [
            "oteryn:npc.saraki",
            "oteryn:npc.kaumudi",
            "oteryn:npc.vrisaki",
        ],
        &npcs,
    )
    .await?;
    for (contact, approach, keyword) in [
        (saraki, START, "mission"),
        (kaumudi, KAUMUDI, "mission"),
        (vrisaki, VRISAKI, "naga eggs"),
    ] {
        travel(owner, admitted, approach).await?;
        dialogue(owner, admitted, contact, keyword).await?;
    }
    assert_eq!(track(h, "mountains-eggs").await?, 3);
    assert_eq!(quantity(h, owner, 39578).await?, 1);
    travel(owner, admitted, CAGE_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, CAGE, 2).await?,
        UseDisposition::Committed
    );
    *admitted = carve(owner, *admitted).await?;
    assert_eq!(quantity(h, owner, 39578).await?, 1);
    assert_eq!(quantity(h, owner, 39580).await?, 1);
    assert_eq!(quantity(h, owner, 7441).await?, 0);
    for tool in [39580, 39571, 39418] {
        assert_eq!(
            interact_from(owner, admitted, tool, SHRINE_APPROACH, SHRINE, 2).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, tool).await?, 0);
    }
    travel(owner, admitted, VRISAKI).await?;
    dialogue(owner, admitted, vrisaki, "naga eggs").await?;
    assert_eq!(track(h, "mountains-eggs").await?, 4);
    travel(owner, admitted, WALL_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, WALL, 1).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        interact_from(owner, admitted, 39573, WALL_APPROACH, WALL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39573).await?, 1);
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, WALL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("temple visitor")?)
            .map_err(debug)?
            .position(),
        local(HIDDEN_ROOM)
    );
    travel(owner, admitted, EGG_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, EGG_STONE, 1).await?,
        UseDisposition::Committed
    );
    travel(owner, admitted, KAUMUDI).await?;
    dialogue(owner, admitted, kaumudi, "mission").await?;
    assert_eq!(quantity(h, owner, 39577).await?, 0);
    assert_eq!(quantity(h, owner, 39568).await?, 1);
    travel(owner, admitted, START).await?;
    dialogue(owner, admitted, saraki, "mission").await?;
    assert_eq!(track(h, "mountains-eggs").await?, 9);
    dialogue(owner, admitted, saraki, "mission").await?;
    assert_eq!(track(h, "mountains-eggs").await?, 10);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Mountainous Matters",
        true,
    )
    .await?;
    assert!(journal.contains("redeeming Timira"), "{journal}");
    Ok(())
}
