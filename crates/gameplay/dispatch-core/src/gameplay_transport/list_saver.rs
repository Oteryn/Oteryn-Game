//! Core part of `gameplay_transport::list_saver`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::channel_journal::ChannelJournal;
use super::channel_journal::Timing;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_error_codes::FieldValue;
use oteryn_error_codes::Level;
use oteryn_error_codes::Line;
use std::sync::Arc;
use std::time::Duration;

/// How long a planned stop of the node waits for the list. The host kills the node 30 seconds
/// after it asked for the stop, and the last positions, the withdrawal and the drain of the
/// connections come after this. In the usual case one save takes some milliseconds.
pub const LIST_SAVED_AT_STOP: Duration = Duration::from_secs(15);

impl AdmissionOwners<'_, '_, '_> {
    /// Make the list of this Channel, before the first session enters. Without `on` there is none,
    /// and every action is written at once. `None`: this owner has a list already.
    ///
    /// The first kill of a session that has experience rules gives them to the list.
    pub async fn open_list(&self, on: bool) -> Option<()> {
        let (scope, generation) = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            (binding.runtime_scope(), binding.scope_generation())
        };
        let on = on && matches!(scope, RuntimeScopeRefV1::Channel { .. });
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &Line::new(Level::Info, "gameplay_transport", "channel_background_save")
                .field("state", FieldValue::Token(if on { "on" } else { "off" })),
        );
        let timing = Timing {
            stop: LIST_SAVED_AT_STOP,
            group_items: self.root.group_limits().items,
            ..Timing::default()
        };
        let journal = ChannelJournal::new(on, scope, generation, None, timing);
        if !journal.is_on() {
            return Some(());
        }
        self.states.journal.set(Arc::new(journal)).ok()
    }
}
