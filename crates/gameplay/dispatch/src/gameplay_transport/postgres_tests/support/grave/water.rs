//! Vial use is a carried item command against the physical grave.
use super::super::{m39_bone_journey_fixtures::carried, questpc8_trader::prepare_item};
use super::*;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    rows: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
) -> TestResult {
    let grave = callback(rows, "survey-1")?;
    let at = grave.selector.position.ok_or("cathedral")?;
    let appearance = grave.selector.appearance.ok_or("sarcophagus")?;
    let track = "oteryn:quest-progress/quest/u12_20/grave_danger/graves/dark_cathedral";
    let mut near = at;
    near.x += 1;
    move_ritual_player(
        owner,
        a,
        super::super::quest_world_callbacks_fixtures::local(near),
    )
    .await?;
    prepare_item(owner, a, 31612, 1, 610).await?;
    assert_ne!(
        use_site_tool(owner, a, at, appearance, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 31612).await?, 1);
    report(owner, a, "late").await?;
    assert_eq!(value(owner, a, track).await?, 1);
    assert_eq!(
        use_site_tool(owner, a, at, appearance, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, track).await?, 2);
    assert_at(owner, a, near).await?;
    assert_eq!(carried(h, 31612).await?, 1);
    assert_ne!(
        use_site_tool(owner, a, at, appearance, 31612).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, track).await?, 2);
    assert_eq!(value(owner, a, QUESTLINE).await?, 1);
    Ok(())
}

async fn use_site_tool(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    site: Position,
    appearance: u16,
    tool: u32,
) -> TestResult<(
    oteryn_protocol_oteryn::world_object::UseDisposition,
    Vec<u8>,
)> {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, decode_use_intent, encode_item_use_intent,
    };
    super::super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, admitted).await?;
    let target = decode_use_intent(&super::super::questpc7_hoist_story_fixtures::target(
        owner, site, appearance,
    )?)
    .map_err(debug)?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{tool}"),
                "definition-r1",
            )
        })
        .ok_or("site tool definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, actual) = super::super::rust_lottery_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        None,
    )
    .await?;
    *admitted = next;
    Ok((disposition, actual))
}
