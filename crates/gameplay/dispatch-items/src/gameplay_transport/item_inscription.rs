//! ITEM_INSCRIPTION_READ_V1: the stored text of one carried item for the writing window.
//! Custody is the MAIL text writer's, proven under the same session item fence; the read may
//! reconcile the carried death tree but never writes the item text.

use crate::content::ReferenceItemField::Known;
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::item_definition::TypedDefinitionRef;
use crate::durability::item_use::{CarriedItemText, ItemUseError};
use crate::durability::mail_text_policy::NativeGameplayMailTextPolicyExt;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::item_inscription::{
    CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1, CAPABILITY_ITEM_INSCRIPTION_READ_V1,
    MAX_TEXT_LENGTH, Reply,
};

/// The item's content text profile. A generated Guild Bank receipt uses its
/// fixed body length as the read window bound. MAIL policy controls rewriting.
pub fn reply(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
    text: String,
) -> Option<Reply> {
    // MAIL keeps the original letter text when it stamps the carried item. The
    // stamped definition's zero write limit still permits reading that text.
    if definition.production_key == oteryn_gameplay_items::mail::STAMPED_LETTER_KEY {
        native.item_index()?.definition_ref(
            &definition.family,
            &definition.production_key,
            &definition.revision_ref,
        )?;
        let reply = Reply {
            text,
            max_length: u32::try_from(crate::domain::mail::LETTER_TEXT_SCALARS_MAX).ok()?,
            writable: false,
            writer_name: None,
            written_at_unix_ms: None,
        };
        return reply.valid().then_some(reply);
    }
    let policy = native.item_policy(&definition.production_key, &definition.revision_ref)?;
    let Known(profile) = &policy.record().semantics.readable_writeable else {
        return None;
    };
    if profile.readable != Known(true) {
        return None;
    }
    let writable = native.mail_text_policy(definition).is_ok();
    let max_length = match profile.max_text_length {
        Known(max_length @ 1..=MAX_TEXT_LENGTH) => max_length,
        _ if !writable
            && INSCRIPTIONS
                .read_only
                .contains(&definition.production_key.as_str()) =>
        {
            u32::try_from(text.chars().count().max(1)).ok()?
        }
        _ => return None,
    };
    let reply = Reply {
        text,
        max_length,
        writable,
        writer_name: None,
        written_at_unix_ms: None,
    };
    reply.valid().then_some(reply)
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn item_inscription_wire(
        &self,
        admitted: AdmittedSession,
        item: Option<ItemKey>,
        attributed: bool,
    ) -> Option<Vec<u8>> {
        let capability = if attributed {
            CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1
        } else {
            CAPABILITY_ITEM_INSCRIPTION_READ_V1
        };
        if !admitted
            .continuity
            .selected_capabilities
            .contains(capability)
            || admitted.controller.is_none()
        {
            return None;
        }
        let fence = admitted.item_fence?;
        let native = self.active_generation?.native_gameplay()?;
        let (definition, inscription) = match item? {
            ItemKey::Instance(item) => {
                let house_origin = self.resident_origin(admitted).await;
                let read = AdmissionRetryBudget::for_command(self.root)
                    .retry_command_guard(async || {
                        match self
                            .root
                            .read_carried_item_text(
                                self.character,
                                self.holder,
                                fence,
                                house_origin,
                                item,
                            )
                            .await
                        {
                            Err(ItemUseError::Unavailable(error)) => Err(error),
                            result => Ok(result),
                        }
                    })
                    .await
                    .ok()?;
                read.ok()??
            }
            ItemKey::InboxEntry(item) => {
                use crate::durability::item_loop_move::MailInboxRead;
                use crate::durability::item_loop_move::MailInboxView;
                use oteryn_protocol_oteryn::container_tree::CAPABILITY_INBOX_CONTAINER_V1;
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_INBOX_CONTAINER_V1)
                {
                    return None;
                }
                let _permit = self.host.optional_spell_lane_permit().await?;
                if !crate::gameplay_transport::inbox_container::at_locker(
                    self,
                    admitted.runtime_actor?,
                    fence,
                )
                .await
                {
                    return None;
                }
                let MailInboxView::Letter(definition, inscription) = self
                    .root
                    .read_locker_mail(
                        self.character,
                        self.holder,
                        fence,
                        MailInboxRead::Letter(item),
                    )
                    .await
                    .ok()??
                else {
                    return None;
                };
                (definition, inscription)
            }
            _ => return None,
        };
        let CarriedItemText {
            text,
            writer_name,
            written_at_unix_ms,
        } = inscription;
        let mut reply = reply(native, &definition, text)?;
        if attributed {
            reply.writer_name = writer_name.filter(|_| written_at_unix_ms.is_some());
            reply.written_at_unix_ms = written_at_unix_ms;
        }
        reply.encode()
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InscriptionsContent {
    #[serde(borrow)]
    pub read_only: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static INSCRIPTIONS: std::sync::LazyLock<InscriptionsContent> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/inscriptions.json"
        ))
        .expect("invalid items/inscriptions content")
    });

#[test]
pub fn load_inscriptions_content() {
    assert!(!INSCRIPTIONS.read_only.is_empty());
}
