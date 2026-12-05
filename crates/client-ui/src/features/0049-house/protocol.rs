use super::Panel;
use oteryn_client_runtime::{
    house::{self, Action},
    raw_feature::FeatureCommand,
};
pub fn request(
    panel: &mut Panel,
    action: Option<&Action>,
    next: bool,
) -> Result<FeatureCommand, &'static str> {
    let Some(action) = action else {
        let auction_order = panel.auction_order;
        return browse(panel, next, auction_order);
    };
    mutate(panel, action, None)
}

pub fn replace_door_acl_with_guild(
    panel: &mut Panel,
    action: &Action,
    rules: &[&str],
) -> Result<FeatureCommand, &'static str> {
    if !panel.guild_acl_selected {
        return Err(tr!("Unavailable in this session"));
    }
    mutate(panel, action, Some(rules))
}

fn mutate(
    panel: &mut Panel,
    action: &Action,
    rules: Option<&[&str]>,
) -> Result<FeatureCommand, &'static str> {
    ready(panel)?;
    let command = {
        let row = panel
            .page
            .rows
            .get(panel.index)
            .ok_or(tr!("Select a house"))?;
        house::mutation_with_door_guild(panel.world, &row.house, row.acl_revision, action, rules)?
    };
    panel.pending_acl_read = false;
    panel.pending_acl = matches!(
        action,
        Action::Guests(_) | Action::Subowners(_) | Action::Door { .. }
    );
    panel.pending_index = panel.index;
    panel.pending = Some(command.clone());
    Ok(command)
}

pub fn query(panel: &mut Panel, auction_order: bool) -> Result<FeatureCommand, &'static str> {
    browse(panel, false, auction_order)
}

fn browse(
    panel: &mut Panel,
    next: bool,
    auction_order: bool,
) -> Result<FeatureCommand, &'static str> {
    ready(panel)?;
    if auction_order && !panel.auction_order_selected {
        return Err(tr!("Unavailable in this session"));
    }
    let cursor = if next {
        Some(panel.page.cursor.as_deref().ok_or(tr!("No next page"))?)
    } else {
        None
    };
    let command = if auction_order {
        house::auction_query(panel.world, &panel.town, cursor)?
    } else {
        house::query(panel.world, &panel.town, cursor)?
    };
    panel.pending_after = cursor.map(str::to_owned);
    panel.pending = Some(command.clone());
    Ok(command)
}

pub fn replace_guild_acl(
    panel: &mut Panel,
    subowners: bool,
    rules: &[&str],
) -> Result<FeatureCommand, &'static str> {
    ready(panel)?;
    if !panel.guild_acl_selected {
        return Err(tr!("Unavailable in this session"));
    }
    let row = panel
        .page
        .rows
        .get(panel.index)
        .ok_or(tr!("Select a house"))?;
    let command = house::guild_acl(panel.world, &row.house, row.acl_revision, subowners, rules)?;
    panel.pending_acl = true;
    panel.pending_index = panel.index;
    panel.pending = Some(command.clone());
    Ok(command)
}

fn ready(panel: &Panel) -> Result<(), &'static str> {
    if !panel.selected {
        return Err(tr!("Unavailable in this session"));
    }
    if panel.pending.is_some() {
        return Err(tr!("Waiting for the server"));
    }
    Ok(())
}

pub fn read_acl(
    panel: &mut Panel,
    selector: house::HouseAclSelector,
) -> Result<FeatureCommand, &'static str> {
    ready(panel)?;
    let row = panel.page.rows.get(panel.index).ok_or("Select a house")?;
    let command = house::acl_query(
        panel.world,
        &panel.town,
        &house::HouseAclRead {
            house: row.house.clone(),
            selector,
        },
    )?;
    panel.pending_acl_read = true;
    panel.acl_snapshot = None;
    panel.pending_index = panel.index;
    panel.pending = Some(command.clone());
    Ok(command)
}

/// Typed ownership route; mutations still require the model's exact confirmation.
pub fn ownership_request(
    panel: &mut super::sale::OwnershipPanel,
    request: &oteryn_client_runtime::house::house_sale::HouseSaleRequest,
) -> Result<FeatureCommand, &'static str> {
    super::sale::request(panel, request)
}
