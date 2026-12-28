//! ITEM_INSCRIPTION_READ_V1: the stored text of one carried item for the writing window.
//! Custody is the MAIL text writer's, proven under the same session item fence; the read may
//! reconcile the carried death tree but never writes the item text.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::item_view::ItemKey;
#[cfg(test)]
use crate::domain::item_definition::TypedDefinitionRef;
#[cfg(test)]
use oteryn_protocol_oteryn::item_inscription::Reply;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_inscription::reply;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn item_inscription_wire(
        &self,
        admitted: AdmittedSession,
        item: Option<ItemKey>,
        attributed: bool,
    ) -> Option<Vec<u8>> {
        self.items()
            .item_inscription_wire(admitted, item, attributed)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn item_inscription_read(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _item: Option<$crate::gameplay_transport::item_view::ItemKey>,
            _attributed: bool,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn item_inscription_read(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
            attributed: bool,
        ) -> Option<Vec<u8>> {
            self.item_inscription_wire(admitted, item, attributed).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    fn definition(id: u32) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{id}"),
            revision_ref: "definition-r1".into(),
        }
    }

    #[test]
    fn inscription_reply_uses_the_content_maximum_and_the_mail_writer_policy()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(&crate::bestiary_postgres_harness::id(42))?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("production gameplay activation missing")?;
        // A letter: writable, the accepted MAIL limit, the stored text echoed.
        let letter = reply(native, &definition(3505), "Old inscription".into()).ok_or("letter")?;
        assert_eq!(
            letter,
            Reply {
                text: "Old inscription".into(),
                max_length: 1_999,
                writable: true,
                writer_name: None,
                written_at_unix_ms: None,
            }
        );
        let stamped =
            reply(native, &definition(3506), "Delivered".into()).ok_or("stamped letter")?;
        assert_eq!(
            stamped,
            Reply {
                text: "Delivered".into(),
                max_length: 1_999,
                writable: false,
                writer_name: None,
                written_at_unix_ms: None
            }
        );
        // The write-once document target 2834 shows its text and refuses a rewrite.
        let sealed = reply(native, &definition(2834), "Sealed".into()).ok_or("read-only")?;
        assert!(!sealed.writable);
        assert_eq!(sealed.text, "Sealed");
        for (id, max_length, writable) in [(401, 1023, true), (8748, 511, false)] {
            let length = usize::try_from(max_length)?;
            let inscription = reply(native, &definition(id), "x".repeat(length))
                .ok_or("Crystal inscription")?;
            assert_eq!(inscription.max_length, max_length);
            assert_eq!(inscription.writable, writable);
            assert_eq!(inscription.text.len(), length);
            assert!(inscription.text.bytes().all(|byte| byte == b'x'));
        }
        // A stored text beyond the item's maximum, a non-readable item and an unknown
        // revision are refused rather than sent.
        assert!(reply(native, &definition(3507), "x".repeat(80)).is_none());
        assert!(reply(native, &definition(3031), String::new()).is_none());
        let mut unknown = definition(3505);
        unknown.revision_ref = "definition-r2".into();
        assert!(reply(native, &unknown, String::new()).is_none());
        Ok(())
    }
}
