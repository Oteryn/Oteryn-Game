//! Pure source Item classification from the qualified Content policy.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/barrier-collision.json"),
    barriers: [u32; 4],
    blocks_movement: [u32; 2],
    blocks_projectile: [u32; 2],
);

#[test]
fn loads_barrier_collision() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/items/barrier-collision.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "barriers": PROFILE.barriers,
            "blocks_movement": PROFILE.blocks_movement,
            "blocks_projectile": PROFILE.blocks_projectile,
        })
    );
    Ok(())
}

/// WORLD-INTERACTION-0 §8.3: the source's normal/safe barrier distinction
/// overrides the generic Item profile in every collision consumer.
pub fn source_barrier_collision(
    policy: oteryn_gameplay_content::content::native_gameplay::QualifiedItemPolicy<'_>,
) -> Option<(bool, bool)> {
    let id = policy
        .record()
        .production_binding
        .external_id
        .parse::<u32>()
        .ok()?;
    PROFILE.barriers.contains(&id).then(|| {
        (
            PROFILE.blocks_movement.contains(&id),
            PROFILE.blocks_projectile.contains(&id),
        )
    })
}

pub fn source_magic_field(
    policy: oteryn_gameplay_content::content::native_gameplay::QualifiedItemPolicy<'_>,
) -> Result<bool, &'static str> {
    match &policy.record().semantics.classification {
        oteryn_gameplay_content::content::ReferenceItemField::Known(c) => match c.item_type {
            oteryn_gameplay_content::content::ReferenceItemField::Known(t) => {
                Ok(t == oteryn_gameplay_content::content::ReferenceItemType::MagicField)
            }
            oteryn_gameplay_content::content::ReferenceItemField::NotApplicable => Ok(false),
            _ => Err("unknown source Item classification"),
        },
        _ => Err("unknown source Item classification"),
    }
}
