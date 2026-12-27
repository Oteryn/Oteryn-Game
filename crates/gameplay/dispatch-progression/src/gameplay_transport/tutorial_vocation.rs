//! Newhaven's first vocation choice, using the existing Character build receipt owner.

use crate::durability::character_build::BuildOccurrence;
use crate::foundation::GameSessionId;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static MISSING_KIT_REVISION: u32;
    pub static VOCATION_READBACK_PAUSE: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
}

pub struct InitialVitalsHold<'a> {
    pub sessions:
        &'a oteryn_gameplay_dispatch_core::gameplay_transport::tutorial_session::TutorialSessions,
    pub session: GameSessionId,
    pub occurrence: Option<BuildOccurrence>,
}

impl Drop for InitialVitalsHold<'_> {
    fn drop(&mut self) {
        if let Some(occurrence) = self.occurrence {
            self.sessions.clear_vocation(self.session, occurrence);
        }
    }
}

pub fn newhaven_kit_definitions(
    native: &crate::content::native_gameplay::NativeGameplayState,
    vocation: &str,
) -> Option<Vec<crate::durability::item_mint::TypedDefinitionRef>> {
    let index = native.item_index()?;
    oteryn_gameplay_items::starter_grant::newhaven_starter_items(vocation)?
        .iter()
        .map(|item| {
            #[cfg(any(test, feature = "test-support"))]
            if MISSING_KIT_REVISION.try_with(|missing| *missing == item.tibia_id) == Ok(true) {
                return None;
            }
            let key = format!("oteryn:item.tibia.i{}", item.tibia_id);
            Some(crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                revision_ref: index.revision(&key)?.to_owned(),
                production_key: key,
            })
        })
        .collect()
}
