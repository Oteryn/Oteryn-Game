//! PKG5R2B: qualified inventory selection under the fenced equipment owner.
use super::super::item_loop_move::{ITEM_LOOP_DEPTH_MAX, ITEM_LOOP_TREE_ITEMS_MAX};
use super::super::item_transfer::BackpackEntry;
use super::super::item_use::ItemUseInventory;
use super::*;
use std::collections::BTreeSet;

/// Crystal 63b93e2c container.cpp:1045-1087 descends before the next sibling.
/// The fenced reader already validates the complete tree and its 500-item/depth bounds.
fn search_order(inventory: &ItemUseInventory) -> Vec<&BackpackEntry> {
    let mut stack: Vec<_> = inventory
        .backpack
        .iter()
        .flat_map(|bag| bag.entries.iter().rev())
        .collect();
    let mut ordered = Vec::new();
    while let Some(entry) = stack.pop() {
        ordered.push(entry);
        stack.extend(inventory.nested.iter().rev().filter_map(|(parent, child)| {
            (*parent == entry.item.item_instance_id).then_some(child)
        }));
    }
    ordered
}

pub(super) fn first_carried_item(
    inventory: &ItemUseInventory,
    definition: &super::super::item_mint::TypedDefinitionRef,
) -> Option<[u8; 16]> {
    choose(search_order(inventory), definition, &BTreeSet::new())
}

/// A press of a hotkey, as its route resolved it.
#[derive(Debug, Clone)]
pub struct HotkeyPress {
    pub definition: super::super::item_mint::TypedDefinitionRef,
    pub slot: u8,
    /// Capability 485: only a copy of this tier.
    pub upgrade_tier: Option<u8>,
    /// Whether carried containers are searched, and take what the press takes off.
    pub carried: bool,
}

impl HotkeyPress {
    /// The worn item that this press takes off. Owner D1 overrides Crystal's spare-first check.
    /// With capability 485 only a worn copy of the requested tier toggles off. Another tier is
    /// replaced instead.
    #[must_use]
    pub fn worn_match(&self, worn: &EquipmentSnapshot) -> Option<[u8; 16]> {
        worn_match(worn, (&self.definition, self.slot), self.upgrade_tier)
    }

    /// Every carried copy, the first choice first. Its tier is not asked.
    #[must_use]
    pub fn carried_matches(&self, carried: &ItemUseInventory) -> Vec<[u8; 16]> {
        search_order(carried)
            .into_iter()
            .filter(|entry| entry.item.definition == self.definition)
            .map(|entry| entry.item.item_instance_id)
            .collect()
    }

    /// Whether what this press takes off goes into the main backpack.
    #[must_use]
    pub fn returns_to(
        &self,
        settings: &super::super::character_quick_loot::DurableQuickLootSettings,
        backpack: [u8; 16],
    ) -> bool {
        !self.carried || managed_target(settings, backpack).is_none()
    }

    /// The command that `resolved` came from. Its receipt keeps the words of the press.
    pub(super) fn intent(&self, resolved: EquipmentMove) -> EquipmentIntent {
        if self.carried {
            EquipmentIntent::Hotkey {
                definition: self.definition.clone(),
                slot: self.slot,
                upgrade_tier: self.upgrade_tier,
            }
        } else {
            EquipmentIntent::HotkeyMove {
                item: resolved.item,
                from_slot: resolved.from_slot,
                to_slot: resolved.to_slot,
            }
        }
    }
}

fn worn_match(
    worn: &EquipmentSnapshot,
    (definition, slot): (&super::super::item_mint::TypedDefinitionRef, u8),
    upgrade_tier: Option<u8>,
) -> Option<[u8; 16]> {
    worn.items
        .iter()
        .find(|item| {
            item.slot == slot
                && item.definition == *definition
                && upgrade_tier.is_none_or(|tier| item.tier == tier)
        })
        .map(|item| item.item_instance_id)
}

/// The carried container that takes what a hotkey takes off. `None`: the main backpack.
fn managed_target(
    settings: &super::super::character_quick_loot::DurableQuickLootSettings,
    backpack: [u8; 16],
) -> Option<[u8; 16]> {
    use oteryn_gameplay_items::quick_loot::{LootCategory, Recipient};
    let target = settings
        .category_targets
        .get(&LootCategory::Equipment)
        .copied()
        .unwrap_or(settings.unassigned_target);
    match target {
        Recipient::Container(target) if target != backpack => Some(target),
        _ => None,
    }
}

fn choose<'a>(
    entries: impl IntoIterator<Item = &'a BackpackEntry>,
    wanted: &super::super::item_mint::TypedDefinitionRef,
    started: &BTreeSet<[u8; 16]>,
) -> Option<[u8; 16]> {
    let mut unused = None;
    for entry in entries {
        if entry.item.definition != *wanted {
            continue;
        }
        let id = entry.item.item_instance_id;
        if started.contains(&id) {
            return Some(id);
        }
        unused.get_or_insert(id);
    }
    unused
}

/// Capability 485: drop same-definition entries whose stored tier differs. `tiers` holds
/// the locked `game_item_tiers` rows of the candidates; an absent row is tier 0.
fn retain_tier(
    entries: &mut Vec<&BackpackEntry>,
    definition: &super::super::item_mint::TypedDefinitionRef,
    tiers: &std::collections::BTreeMap<[u8; 16], u8>,
    wanted: Option<u8>,
) {
    let Some(wanted) = wanted else {
        return;
    };
    entries.retain(|entry| {
        entry.item.definition != *definition
            || tiers
                .get(&entry.item.item_instance_id)
                .copied()
                .unwrap_or(0)
                == wanted
    });
}

/// Lock and read the stored classification tier of every same-definition candidate.
async fn candidate_tiers(
    tx: &mut Transaction<'_, Postgres>,
    entries: &[&BackpackEntry],
    definition: &super::super::item_mint::TypedDefinitionRef,
    wanted: Option<u8>,
) -> Result<std::collections::BTreeMap<[u8; 16], u8>> {
    let mut tiers = std::collections::BTreeMap::new();
    if wanted.is_none() {
        return Ok(tiers);
    }
    let ids: Vec<String> = entries
        .iter()
        .filter(|entry| entry.item.definition == *definition)
        .map(|entry| {
            entry
                .item
                .item_instance_id
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .collect();
    if ids.is_empty() {
        return Ok(tiers);
    }
    let rows = sqlx::query("SELECT item_instance_id::text,tier FROM game_item_tiers WHERE item_instance_id IN (SELECT value::uuid FROM jsonb_array_elements_text($1::jsonb)) ORDER BY game_item_tiers.item_instance_id FOR UPDATE")
        .bind(sqlx::types::Json(ids)).fetch_all(&mut **tx).await?;
    for row in rows {
        let tier = u8::try_from(row.try_get::<i16, _>("tier")?)
            .ok()
            .filter(|tier| *tier <= crate::domain::forge::ItemTier::MAX)
            .ok_or(rejected("equipment stored item tier"))?;
        tiers.insert(uuid(row.try_get("item_instance_id")?)?, tier);
    }
    Ok(tiers)
}

/// The copies of one definition, and tier if given, in the character's loot pouch. The pouch
/// is unlimited, so the bound counts only copies that the hotkey can take.
const POUCH_COPIES: &str = "SELECT n.placement_ordinal::text,i.item_instance_id::text,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity FROM game_item_character_inbox_locations l JOIN game_item_instances p ON p.item_instance_id=l.item_instance_id JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id WHERE l.character_id=encode($1,'hex')::uuid AND l.world_id=encode($2,'hex')::uuid AND p.definition_production_key=$3 AND i.lifecycle=1 AND i.definition_family=$4 AND i.definition_production_key=$5 AND i.definition_revision_ref=$6 AND ($7::smallint IS NULL OR COALESCE((SELECT t.tier FROM game_item_tiers t WHERE t.item_instance_id=i.item_instance_id),0)=$7) ORDER BY n.placement_ordinal DESC LIMIT 500 FOR UPDATE OF i";

pub(super) async fn resolve(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    snapshot: &EquipmentSnapshot,
    content: &impl EquipmentMoveContent,
    definition: &super::super::item_mint::TypedDefinitionRef,
    slot: u8,
    upgrade_tier: Option<u8>,
) -> Result<EquipmentIntent> {
    // Owner D1 comes before the D2 selection.
    if let Some(item) = worn_match(snapshot, (definition, slot), upgrade_tier) {
        return Ok(EquipmentIntent::Move {
            item,
            from_slot: Some(slot),
            to_slot: None,
        });
    }
    let root = sqlx::query("SELECT content_revision,ruleset_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(snapshot.character.as_slice()).fetch_one(&mut **tx).await?;
    let inventory = super::super::item_use::read_use_inventory(
        tx,
        &authority.fence,
        root.try_get("content_revision")?,
        root.try_get("ruleset_revision")?,
    )
    .await
    .map_err(|_| rejected("equipment carried inventory"))?;
    if inventory.backpack.is_none() {
        return Err(rejected("equipment requires actual backpack"));
    }
    let mut ordered = search_order(&inventory);
    let carried_tiers = candidate_tiers(tx, &ordered, definition, upgrade_tier).await?;
    retain_tier(&mut ordered, definition, &carried_tiers, upgrade_tier);
    // Crystal game.cpp:3743-3751 searches the carried tree first, then the Store Inbox loot
    // pouch. The pouch is an unlimited managed container, so its entries are ordered only to
    // make selection and started-copy preference deterministic.
    let pouch_rows = if ordered
        .iter()
        .any(|entry| entry.item.definition == *definition)
    {
        Vec::new()
    } else {
        sqlx::query(POUCH_COPIES)
            .bind(snapshot.character.as_slice())
            .bind(authority.world.as_slice())
            .bind(crate::durability::item_loop_move::CUSTODY_ITEMS.pouch)
            .bind(&definition.family)
            .bind(&definition.production_key)
            .bind(&definition.revision_ref)
            .bind(upgrade_tier.map(i16::from))
            .fetch_all(&mut **tx)
            .await?
    };
    let pouch_entries: Vec<_> = pouch_rows
        .into_iter()
        .map(|row| {
            Ok(BackpackEntry {
                placement_ordinal: number(row.try_get("placement_ordinal")?)?,
                item: super::super::item_transfer::InventoryItem {
                    item_instance_id: uuid(row.try_get("item_instance_id")?)?,
                    definition: super::super::item_mint::TypedDefinitionRef {
                        family: row.try_get("definition_family")?,
                        production_key: row.try_get("definition_production_key")?,
                        revision_ref: row.try_get("definition_revision_ref")?,
                    },
                    quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                        .map_err(|_| rejected("equipment pouch quantity"))?,
                },
            })
        })
        .collect::<Result<_>>()?;
    let mut pouch: Vec<&BackpackEntry> = pouch_entries.iter().collect();
    let pouch_tiers = candidate_tiers(tx, &pouch, definition, upgrade_tier).await?;
    retain_tier(&mut pouch, definition, &pouch_tiers, upgrade_tier);
    ordered.extend(pouch);
    let mut started = BTreeSet::new();
    if let Some(full) = content.full_timed_values(definition) {
        let ids: Vec<_> = ordered
            .iter()
            .filter(|e| e.item.definition == *definition)
            .map(|e| {
                e.item
                    .item_instance_id
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            })
            .collect();
        let rows = sqlx::query("SELECT item_instance_id::text,charges,remaining_ms FROM game_item_timed_states WHERE item_instance_id IN (SELECT value::uuid FROM jsonb_array_elements_text($1::jsonb)) ORDER BY game_item_timed_states.item_instance_id FOR UPDATE")
            .bind(sqlx::types::Json(ids)).fetch_all(&mut **tx).await?;
        for row in rows {
            let charges: Option<i32> = row.try_get("charges")?;
            let remaining: Option<i64> = row.try_get("remaining_ms")?;
            let values = crate::domain::timed_item::TimedValues::new(
                charges
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| rejected("equipment timed charges"))?,
                remaining
                    .map(u64::try_from)
                    .transpose()
                    .map_err(|_| rejected("equipment timed remaining"))?,
            )
            .map_err(|_| rejected("equipment timed values"))?;
            if is_started(values, full)? {
                started.insert(uuid(row.try_get("item_instance_id")?)?);
            }
        }
    }
    let item =
        choose(ordered, definition, &started).ok_or(rejected("equipment actual live item"))?;
    Ok(EquipmentIntent::Move {
        item,
        from_slot: None,
        to_slot: Some(slot),
    })
}

fn is_started(
    values: crate::domain::timed_item::TimedValues,
    full: crate::domain::timed_item::TimedValues,
) -> Result<bool> {
    let charges = match (values.charges(), full.charges()) {
        (None, None) => false,
        (Some(value), Some(full)) if value <= full => value < full,
        _ => return Err(rejected("equipment timed budget")),
    };
    let time = match (values.remaining_ms(), full.remaining_ms()) {
        (None, None) => false,
        (Some(value), Some(full)) if value > 0 && value <= full => value < full,
        _ => return Err(rejected("equipment timed budget")),
    };
    Ok(charges || time)
}

/// Reprove the entire source ancestry, locking members in UUID order under the held root.
pub(super) async fn lock_nested_source(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    item: [u8; 16],
    backpack: [u8; 16],
) -> Result<([u8; 16], u64)> {
    let rows=sqlx::query("WITH RECURSIVE path(item,depth) AS (SELECT encode($1,'hex')::uuid,0 UNION ALL SELECT e.parent_item_instance_id,p.depth+1 FROM path p JOIN (SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries UNION ALL SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries) e ON e.item_instance_id=p.item WHERE p.depth<9) SELECT i.item_instance_id::text,p.depth FROM path p JOIN game_item_instances i ON i.item_instance_id=p.item WHERE i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 ORDER BY i.item_instance_id LIMIT 10 FOR UPDATE OF i")
        .bind(item.as_slice()).bind(authority.world.as_slice()).fetch_all(&mut **tx).await?;
    let backpack_path = (3..=9).contains(&rows.len())
        && rows.iter().any(|row| {
            match (
                row.try_get::<String, _>("item_instance_id"),
                row.try_get::<i32, _>("depth"),
            ) {
                (Ok(id), Ok(depth)) => {
                    uuid(id).ok() == Some(backpack)
                        && usize::try_from(depth).ok() == Some(rows.len() - 1)
                }
                _ => false,
            }
        });
    let pouch_path = if rows.len() == 2 {
        let root = rows
            .iter()
            .find_map(|row| {
                (row.try_get::<i32, _>("depth").ok()? == 1)
                    .then(|| row.try_get::<String, _>("item_instance_id").ok())
                    .flatten()
            })
            .and_then(|id| uuid(id).ok());
        if let Some(root) = root {
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM game_item_character_inbox_locations l JOIN game_item_instances p ON p.item_instance_id=l.item_instance_id WHERE l.character_id=encode($1,'hex')::uuid AND l.world_id=encode($2,'hex')::uuid AND l.item_instance_id=encode($3,'hex')::uuid AND p.definition_production_key=$4)")
                .bind(authority.fence.character_id.as_bytes().as_slice()).bind(authority.world.as_slice()).bind(root.as_slice()).bind(crate::durability::item_loop_move::CUSTODY_ITEMS.pouch).fetch_one(&mut **tx).await?
        } else {
            false
        }
    } else {
        false
    };
    if !backpack_path && !pouch_path {
        return Err(rejected("equipment carried ancestry"));
    }
    let source=sqlx::query("SELECT e.parent_item_instance_id::text,e.placement_ordinal::text FROM game_item_nested_entries e CROSS JOIN LATERAL game_item_loop_owner(e.parent_item_instance_id) o WHERE e.item_instance_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid AND o.owner_character=encode($3,'hex')::uuid AND o.depth BETWEEN 1 AND 7 UNION ALL SELECT e.parent_item_instance_id::text,e.placement_ordinal::text FROM game_item_nested_entries e JOIN game_item_character_inbox_locations l ON l.item_instance_id=e.parent_item_instance_id JOIN game_item_instances p ON p.item_instance_id=l.item_instance_id WHERE e.item_instance_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid AND l.character_id=encode($3,'hex')::uuid AND p.definition_production_key=$4 LIMIT 1")
        .bind(item.as_slice()).bind(authority.world.as_slice()).bind(authority.fence.character_id.as_bytes().as_slice()).bind(crate::durability::item_loop_move::CUSTODY_ITEMS.pouch).fetch_optional(&mut **tx).await?.ok_or(rejected("equipment carried ancestry"))?;
    Ok((
        uuid(source.try_get("parent_item_instance_id")?)?,
        number(source.try_get("placement_ordinal")?)?,
    ))
}

/// Crystal game.cpp:3755 routes toggled equipment through managed containers.
/// Reuse the quick-loot equipment category, falling back to its unassigned target.
pub(super) async fn managed_destination(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    content: &impl EquipmentMoveContent,
    backpack: [u8; 16],
    moving: [u8; 16],
) -> Result<Option<([u8; 16], u64)>> {
    let character = authority.fence.character_id.as_bytes();
    let settings = super::super::character_quick_loot::load(tx, character).await?;
    let Some(target) = managed_target(&settings, backpack) else {
        return Ok(None);
    };
    let root = sqlx::query("SELECT content_revision,ruleset_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice()).fetch_one(&mut **tx).await?;
    let inventory = super::super::item_use::read_use_inventory(
        tx,
        &authority.fence,
        root.try_get("content_revision")?,
        root.try_get("ruleset_revision")?,
    )
    .await
    .map_err(|_| rejected("equipment carried inventory"))?;
    let Some(entry) = search_order(&inventory)
        .into_iter()
        .find(|entry| entry.item.item_instance_id == target)
    else {
        if settings.fallback_to_main {
            return Ok(None);
        }
        return Err(rejected("equipment managed container owner"));
    };
    let policy = content
        .equipment_policy(
            &entry.item.definition.production_key,
            &entry.item.definition.revision_ref,
        )
        .ok_or(rejected("equipment managed container policy"))?;
    if policy.source_digest() != authority.content_digest {
        return Err(rejected("equipment managed container pin"));
    }
    let capacity = policy
        .container_capacity()
        .ok_or(rejected("equipment managed container capacity"))?;
    let row = sqlx::query("SELECT o.depth FROM game_item_instances i CROSS JOIN LATERAL game_item_loop_owner(i.item_instance_id) o WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND o.owner_character=encode($3,'hex')::uuid AND o.depth BETWEEN 1 AND 7 FOR UPDATE OF i")
        .bind(target.as_slice()).bind(authority.world.as_slice()).bind(character.as_slice())
        .fetch_optional(&mut **tx).await?;
    let destination_depth: i32 = row
        .ok_or(rejected("equipment managed container ancestry"))?
        .try_get("depth")?;
    // An equipped quiver can itself have contents. Moving its entire subtree must
    // preserve BAGS-0's depth and carried-tree bounds, just as a loop move does.
    let subtree = sqlx::query("WITH RECURSIVE tree(item,depth) AS (SELECT encode($1,'hex')::uuid,0 UNION ALL SELECT e.item_instance_id,t.depth+1 FROM tree t JOIN game_item_nested_entries e ON e.parent_item_instance_id=t.item WHERE t.depth<9) SELECT depth FROM tree LIMIT 501")
        .bind(moving.as_slice()).fetch_all(&mut **tx).await?;
    let carried_count = inventory
        .backpack
        .iter()
        .map(|bag| bag.entries.len())
        .sum::<usize>()
        + inventory.nested.len();
    if carried_count + subtree.len() > 500
        || subtree.iter().any(|row| {
            row.try_get::<i32, _>("depth")
                .map_or(true, |depth| destination_depth + 1 + depth > 8)
        })
    {
        return Err(rejected("equipment backpack capacity"));
    }
    let row = sqlx::query("SELECT count(*) AS entries,COALESCE(max(placement_ordinal),0)::text AS maximum FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid")
        .bind(target.as_slice()).fetch_one(&mut **tx).await?;
    if row.try_get::<i64, _>("entries")? >= i64::from(capacity.min(20)) {
        return Err(rejected("equipment backpack capacity"));
    }
    let ordinal = number(row.try_get("maximum")?)?
        .checked_add(1)
        .ok_or(rejected("equipment backpack ordinal exhausted"))?;
    Ok(Some((target, ordinal)))
}

/// Only a hotkey may vacate a conflicting opposite hand. Manual moves retain refusal.
/// Crystal game.cpp:3770-3791; the caller has already proved the claims conflict.
pub(super) fn displaces_other_hand(hotkey: bool, target: u8, occupied: u8) -> bool {
    hotkey && matches!((target, occupied), (5, 6) | (6, 5))
}

pub(super) async fn main_vacancy(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    content: &impl EquipmentMoveContent,
    backpack: [u8; 16],
    subtree: Option<[u8; 16]>,
) -> Result<()> {
    main_room(tx, authority, content, backpack, None, 1, subtree).await
}

pub(super) async fn main_room(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    content: &impl EquipmentMoveContent,
    backpack: [u8; 16],
    source: Option<[u8; 16]>,
    added: usize,
    subtree: Option<[u8; 16]>,
) -> Result<()> {
    let row=sqlx::query("SELECT definition_production_key,definition_revision_ref,(SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id) AS entries,game_item_loop_tree_size(encode($2,'hex')::uuid) AS tree,EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=encode($3,'hex')::uuid AND parent_item_instance_id=i.item_instance_id) AS direct_source,EXISTS(SELECT 1 FROM game_item_loop_owner(encode($3,'hex')::uuid) WHERE owner_character=encode($2,'hex')::uuid AND depth>0) AS tree_source FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(backpack.as_slice()).bind(authority.fence.character_id.as_bytes().as_slice()).bind(source.map(|id| id.to_vec())).fetch_one(&mut **tx).await?;
    let policy = content
        .equipment_policy(
            &row.try_get::<String, _>("definition_production_key")?,
            &row.try_get::<String, _>("definition_revision_ref")?,
        )
        .ok_or(rejected("equipment actual backpack active policy"))?;
    if policy.source_digest() != authority.content_digest {
        return Err(rejected("equipment backpack profile pin"));
    }
    let capacity = policy
        .container_capacity()
        .ok_or(rejected("equipment unknown backpack capacity"))?;
    let entries = usize::try_from(row.try_get::<i64, _>("entries")?)
        .map_err(|_| rejected("equipment backpack capacity"))?;
    let tree = usize::try_from(row.try_get::<i64, _>("tree")?)
        .map_err(|_| rejected("equipment backpack capacity"))?;
    let (tree_added, tree_capacity) = if let Some(item) = subtree {
        let (height, size): (i32, i64) = sqlx::query_as(
            "SELECT height, size FROM game_item_loop_subtree(encode($1,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if height >= ITEM_LOOP_DEPTH_MAX {
            return Err(rejected("equipment backpack capacity"));
        }
        // The SQL tree size excludes the backpack root, which the inventory reader counts.
        (
            usize::try_from(size).map_err(|_| rejected("equipment backpack capacity"))?,
            ITEM_LOOP_TREE_ITEMS_MAX as usize - 1,
        )
    } else {
        (added, ITEM_LOOP_TREE_ITEMS_MAX as usize)
    };
    if !room_for(
        entries,
        usize::from(row.try_get::<bool, _>("direct_source")?),
        added,
        usize::from(capacity.min(20)),
    ) || !room_for(
        tree,
        usize::from(row.try_get::<bool, _>("tree_source")?),
        tree_added,
        tree_capacity,
    ) {
        return Err(rejected("equipment backpack capacity"));
    }
    Ok(())
}

/// What enters the main backpack counts with its contents, less what leaves the carried tree in
/// the same move.
pub(super) async fn tree_room(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    entering: &[[u8; 16]],
    leaving: Option<[u8; 16]>,
) -> Result<()> {
    let mut added = 0_i64;
    for item in entering {
        added += sqlx::query_scalar::<_, i64>(
            "SELECT size FROM game_item_loop_subtree(encode($1,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .fetch_one(&mut **tx)
        .await?;
    }
    if added == 0 {
        return Ok(());
    }
    let (tree, removed): (i64, i64) = sqlx::query_as("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid),COALESCE((SELECT t.size FROM game_item_loop_owner(encode($2,'hex')::uuid) o CROSS JOIN LATERAL game_item_loop_subtree(encode($2,'hex')::uuid) t WHERE o.owner_character=encode($1,'hex')::uuid AND o.depth>0),0)")
        .bind(authority.fence.character_id.as_bytes().as_slice()).bind(leaving.map(|id| id.to_vec())).fetch_one(&mut **tx).await?;
    if tree_overflows(tree, removed, added) {
        return Err(rejected("equipment backpack capacity"));
    }
    Ok(())
}

/// A move that does not grow the tree always fits.
fn tree_overflows(tree: i64, removed: i64, added: i64) -> bool {
    added > removed && tree - removed + added > ITEM_LOOP_TREE_ITEMS_MAX
}

pub(super) fn room_for(entries: usize, removed: usize, added: usize, capacity: usize) -> bool {
    entries
        .checked_sub(removed)
        .and_then(|n| n.checked_add(added))
        .is_some_and(|n| n <= capacity)
}

#[cfg(test)]
mod tests {
    use super::super::super::item_transfer::{CharacterBackpack, InventoryItem};
    use super::*;
    #[test]
    fn an_unequipped_quiver_counts_with_its_contents() {
        // A quiver with 20 stacks into a tree of 479 and of 480 items.
        assert!(!tree_overflows(479, 0, 21));
        assert!(tree_overflows(480, 0, 21));
        // A sword takes its place on the hand.
        assert!(!tree_overflows(480, 1, 21));
        assert!(tree_overflows(481, 1, 21));
        assert!(!tree_overflows(500, 1, 1));
    }

    fn definition() -> super::super::super::item_mint::TypedDefinitionRef {
        super::super::super::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "test.sword".into(),
            revision_ref: "r1".into(),
        }
    }
    fn entry(id: u8, ordinal: u64) -> BackpackEntry {
        BackpackEntry {
            placement_ordinal: ordinal,
            item: InventoryItem {
                item_instance_id: [id; 16],
                definition: definition(),
                quantity: 1,
            },
        }
    }
    #[test]
    fn hotkey_swap_opposite_hands_only_and_manual_conflicts_stay_refused() {
        for (target, occupied) in [(5, 6), (6, 5)] {
            assert!(displaces_other_hand(true, target, occupied));
            assert!(!displaces_other_hand(false, target, occupied));
        }
        for target in [1, 2, 3, 4, 5, 6, 7, 8, 10] {
            assert!(!displaces_other_hand(true, target, target));
            assert!(!displaces_other_hand(true, target, 10));
        }
    }
    #[test]
    fn hotkey_swap_reserves_all_displaced_items_before_any_move() {
        assert!(room_for(19, 1, 2, 20));
        assert!(!room_for(20, 1, 2, 20));
        assert!(!room_for(19, 0, 2, 20));
        assert!(room_for(20, 1, 1, 20));
        assert!(!room_for(500, 1, 2, 500));
        assert!(!room_for(0, 1, 2, 20));
    }
    #[test]
    fn nested_search_descends_before_sibling_and_preserves_display_order() {
        let inventory = ItemUseInventory {
            content_revision: "c".into(),
            ruleset_revision: "r".into(),
            equipment: vec![],
            fluids: Default::default(),
            bound: Default::default(),
            timed: Default::default(),
            torches: Default::default(),
            backpack: Some(CharacterBackpack {
                backpack: InventoryItem {
                    item_instance_id: [1; 16],
                    definition: definition(),
                    quantity: 1,
                },
                entries: vec![entry(2, 3), entry(3, 2), entry(4, 1)],
                fluids: Default::default(),
            }),
            nested: vec![
                ([2; 16], entry(5, 2)),
                ([2; 16], entry(6, 1)),
                ([5; 16], entry(7, 1)),
            ],
            keys: vec![],
        };
        assert_eq!(
            search_order(&inventory)
                .iter()
                .map(|e| e.item.item_instance_id[0])
                .collect::<Vec<_>>(),
            [2, 5, 7, 6, 3, 4]
        );
    }
    #[test]
    fn upgrade_tier_keeps_only_the_exact_tier_and_absent_rows_are_tier_zero() {
        let other = BackpackEntry {
            placement_ordinal: 9,
            item: InventoryItem {
                item_instance_id: [9; 16],
                definition: super::super::super::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "test.shield".into(),
                    revision_ref: "r1".into(),
                },
                quantity: 1,
            },
        };
        let entries = [entry(1, 3), entry(2, 2), entry(3, 1)];
        let tiers = std::collections::BTreeMap::from([([2; 16], 4), ([3; 16], 0)]);
        let ids = |wanted| {
            let mut kept: Vec<&BackpackEntry> = entries.iter().chain([&other]).collect();
            retain_tier(&mut kept, &definition(), &tiers, wanted);
            kept.iter()
                .map(|entry| entry.item.item_instance_id[0])
                .collect::<Vec<_>>()
        };
        // Without capability 485 every copy stays a candidate.
        assert_eq!(ids(None), [1, 2, 3, 9]);
        // No row and an explicit zero row are both unforged; other definitions are untouched.
        assert_eq!(ids(Some(0)), [1, 3, 9]);
        assert_eq!(ids(Some(4)), [2, 9]);
        assert_eq!(ids(Some(10)), [9]);
        let mut kept: Vec<&BackpackEntry> = entries.iter().collect();
        retain_tier(&mut kept, &definition(), &tiers, Some(4));
        assert_eq!(
            choose(kept, &definition(), &BTreeSet::from([[1; 16]])),
            Some([2; 16])
        );
    }
    #[test]
    fn the_pouch_bound_counts_only_copies_the_hotkey_can_take() {
        let limit = POUCH_COPIES.find("LIMIT 500").unwrap_or(0);
        for filter in [
            "i.definition_family=$4",
            "i.definition_production_key=$5",
            "i.definition_revision_ref=$6",
            "game_item_tiers",
        ] {
            assert!(POUCH_COPIES.find(filter).is_some_and(|at| at < limit));
        }
    }

    #[test]
    fn started_copy_precedes_unused_and_first_started_wins() {
        let entries = [entry(1, 3), entry(2, 2), entry(3, 1)];
        for (started, expected) in [(vec![], 1), (vec![[2; 16]], 2), (vec![[2; 16], [3; 16]], 2)] {
            assert_eq!(
                choose(&entries, &definition(), &started.into_iter().collect()),
                Some([expected; 16])
            );
        }
        assert_eq!(
            choose(&entries, &definition(), &BTreeSet::from([[9; 16]])),
            Some([1; 16])
        );
    }
    #[test]
    fn started_means_less_time_or_charges_than_qualified_full() -> Result<()> {
        use crate::domain::timed_item::TimedValues;
        let values = |c, t| TimedValues::new(c, t).map_err(|_| rejected("test values"));
        for full in [
            values(Some(100), None)?,
            values(None, Some(100))?,
            values(Some(100), Some(100))?,
        ] {
            assert!(!is_started(full, full)?);
        }
        assert!(is_started(
            values(Some(99), None)?,
            values(Some(100), None)?
        )?);
        assert!(is_started(
            values(None, Some(99))?,
            values(None, Some(100))?
        )?);
        assert!(is_started(
            values(Some(99), Some(100))?,
            values(Some(100), Some(100))?
        )?);
        assert!(is_started(values(Some(101), None)?, values(Some(100), None)?).is_err());
        Ok(())
    }
}
