//! Read-only projections of delivered mail for the locker window and its children.
use super::super::character_progression::observe_item_only_fence;
use super::super::item_use::CarriedItemText;
use super::*;
use oteryn_gameplay_items::mail::{STAMPED_LETTER_KEY, STAMPED_PARCEL_KEY};

const MAIL_ROOTS_MAX: i64 = 50_000;
const LEGACY_RENT_WARNING_REVISION: &str = "house-rent-warning";

#[derive(Debug, Clone, Copy)]
pub enum MailInboxRead {
    Locker,
    Parcel([u8; 16]),
    Letter([u8; 16]),
}

pub enum MailInboxView {
    Locker(Vec<InventoryItem>),
    Parcel(LoopContainer),
    Letter(TypedDefinitionRef, CarriedItemText),
}

impl DurabilityRoot {
    /// A look at one snapshot: it takes no lock, and a move out of the Inbox proves custody again.
    pub async fn read_locker_mail(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        requested: MailInboxRead,
    ) -> Result<Option<MailInboxView>, DurabilityError> {
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let world = fence.runtime_scope.world_id();
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                if observe_item_only_fence(tx, &fence, &node).await?.is_err() {
                    return Err(DurabilityError::Unavailable);
                }
                let (item, definition_key, limit) = match requested {
                    MailInboxRead::Locker => (None, None, MAIL_ROOTS_MAX + 1),
                    MailInboxRead::Parcel(item) => (Some(item), Some(STAMPED_PARCEL_KEY), 1),
                    MailInboxRead::Letter(item) => (Some(item), Some(STAMPED_LETTER_KEY), 1),
                };
                let rows = sqlx::query(
                    "SELECT uuid_send(x.item_instance_id) AS item, i.definition_family,
                        i.definition_production_key, i.definition_revision_ref, i.quantity,
                        CASE WHEN i.definition_production_key=$7 AND i.definition_revision_ref=$8
                         THEN game_house_rent_legacy_warning_text(
                           i.world_id,i.item_instance_id,i.minted_transaction_id,x.character_id)
                        END AS legacy_warning_text
                 FROM game_item_character_inbox_locations x
                 JOIN game_item_instances i USING(item_instance_id,world_id)
                 WHERE x.character_id=encode($1,'hex')::uuid AND x.world_id=encode($2,'hex')::uuid
                   AND i.lifecycle=1 AND i.definition_family='Item'
                   AND i.definition_production_key IN ($6,$7)
                   AND ($3::bytea IS NULL OR x.item_instance_id=encode($3,'hex')::uuid)
                   AND ($4::text IS NULL OR i.definition_production_key=$4)
                 ORDER BY x.ordinal DESC LIMIT $5",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(world.as_bytes().as_slice())
                .bind(item.as_ref().map(|item| item.as_slice()))
                .bind(definition_key)
                .bind(limit)
                .bind(STAMPED_PARCEL_KEY)
                .bind(STAMPED_LETTER_KEY)
                .bind(LEGACY_RENT_WARNING_REVISION)
                .fetch_all(&mut **tx)
                .await?;
                if i64::try_from(rows.len()).map_err(|_| DurabilityError::InvalidStoredState)?
                    > MAIL_ROOTS_MAX
                {
                    return Err(DurabilityError::InvalidStoredState);
                }
                let mut inventory = Vec::with_capacity(rows.len());
                for row in &rows {
                    let mut definition = definition_of(row).map_err(view_error)?;
                    let legacy_warning_text: Option<String> = row.try_get("legacy_warning_text")?;
                    if definition.production_key == STAMPED_LETTER_KEY
                        && definition.revision_ref == LEGACY_RENT_WARNING_REVISION
                    {
                        if legacy_warning_text.is_none() {
                            // This revision has no catalogue entry. An unproven
                            // warning cannot prevent the rest of the Inbox loading.
                            continue;
                        }
                        definition.revision_ref = "definition-r1".into();
                    }
                    let id: Vec<u8> = row.try_get("item")?;
                    inventory.push((
                        InventoryItem {
                            item_instance_id: id
                                .try_into()
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            definition,
                            quantity: stored_u32(row.try_get("quantity")?).map_err(view_error)?,
                        },
                        legacy_warning_text,
                    ));
                }
                let view = match requested {
                    MailInboxRead::Locker => Some(MailInboxView::Locker(
                        inventory.into_iter().map(|(item, _)| item).collect(),
                    )),
                    MailInboxRead::Parcel(item) => {
                        if let Some((container, _)) = inventory.into_iter().next() {
                            let entries =
                                load_nested_entries(tx, item).await.map_err(view_error)?;
                            let fluids =
                                super::super::item_transfer::load_fluids(tx, &entries).await?;
                            Some(MailInboxView::Parcel(LoopContainer {
                                container,
                                parent: None,
                                entries,
                                fluids,
                                capacity_override: None,
                            }))
                        } else {
                            None
                        }
                    }
                    MailInboxRead::Letter(item) => {
                        if let Some((letter, legacy_warning_text)) = inventory.into_iter().next() {
                            let (text, writer_name, written_at_unix_ms) =
                                sqlx::query_as::<_, (String, Option<String>, Option<i64>)>(
                                    "SELECT t.text, r.name, CASE WHEN isfinite(t.written_at)
                             THEN floor(extract(epoch FROM t.written_at)*1000)::bigint END
                             FROM game_item_texts t LEFT JOIN game_character_roots r
                               ON r.character_id=t.writer_character_id
                             WHERE t.item_instance_id=encode($1,'hex')::uuid",
                                )
                                .bind(item.as_slice())
                                .fetch_optional(&mut **tx)
                                .await?
                                .unwrap_or_else(|| {
                                    (legacy_warning_text.unwrap_or_default(), None, None)
                                });
                            Some(MailInboxView::Letter(
                                letter.definition,
                                CarriedItemText {
                                    text,
                                    writer_name,
                                    written_at_unix_ms,
                                },
                            ))
                        } else {
                            None
                        }
                    }
                };
                Ok(view)
            })
        })
        .await
    }
}

fn view_error(error: LoopError) -> DurabilityError {
    match error {
        LoopError::Durability(error) => error,
        LoopError::Database(error) => error.into(),
        LoopError::Refused(_) => DurabilityError::InvalidStoredState,
    }
}
