use super::*;

pub(crate) fn configured_operation(config: &Config, policy: &Policy) -> Option<String> {
    let operation = Operation::BazaarCustodyStatusGet.name();
    let rule = policy.operations.get(operation)?;
    config
        .worlds
        .iter()
        .any(|world| rule.worlds.contains(world))
        .then(|| operation.into())
}

pub(super) async fn status(
    conn: &mut sqlx::PgConnection,
    target: &Target,
    params: BazaarCustodyParams,
) -> Result<BazaarCustodyStatus, E> {
    let world = uuid(required(&target.world_id)?)?;
    let seller = uuid(required(&target.account_ref)?)?;
    let (kind, asset) = match (&target.character_id, &params.item_instance_id) {
        (Some(character), None) => ("CHARACTER", uuid(character)?),
        (None, Some(item)) => ("ITEM", uuid(item.as_str())?),
        _ => return Err(E::AdmInvalidParams),
    };
    let funding = params.funding.as_ref();
    let hold = funding.map(|funding| &funding.hold_id);
    let buyer = funding.map(|funding| &funding.buyer_account_id);
    let payout = funding.and_then(|funding| funding.payout_operation_id.as_ref());
    let mut matches =
        sqlx::query_scalar::<_, Json<BazaarCustodyStatus>>(include_str!("bazaar_custody.sql"))
            .bind(uuid(params.listing_id.as_str())?)
            .bind(world)
            .bind(seller)
            .bind(kind)
            .bind(asset)
            .bind(optional_uuid(hold.map(BazaarId::as_str))?)
            .bind(optional_uuid(buyer.map(BazaarId::as_str))?)
            .bind(optional_uuid(
                params.sale_id.as_ref().map(BazaarId::as_str),
            )?)
            .bind(optional_uuid(payout.map(BazaarId::as_str))?)
            .fetch_all(conn)
            .await
            .map_err(db_error)?;
    if matches.len() > 1 {
        return Err(E::AdmInternal);
    }
    matches
        .pop()
        .map(|Json(status)| status)
        .ok_or(E::AdmTargetNotFound)
}
