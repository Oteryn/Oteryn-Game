use sqlx::{Postgres, Transaction};

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/items/first-move-decay.json"),
    mimar_crystal_key: Key,
);

pub(in crate::durability) const MIMAR_CRYSTAL_KEY: &str = PROFILE.mimar_crystal_key;

pub(in crate::durability) enum PickupReceipt {
    Loop,
    Transfer,
}

/// Bind arming to the exact pickup receipt and carried placement in this transaction.
pub(in crate::durability) async fn arm_pickup(
    tx: &mut Transaction<'_, Postgres>,
    transaction_id: [u8; 16],
    item: [u8; 16],
    receipt: PickupReceipt,
) -> Result<(), sqlx::Error> {
    let owner = match receipt {
        PickupReceipt::Loop => "move",
        PickupReceipt::Transfer => "transfer",
    };
    sqlx::query(
        "SELECT game_mimar_arm_first_move_decay(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3)",
    )
    .bind(transaction_id.as_slice())
    .bind(item.as_slice())
    .bind(owner)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
