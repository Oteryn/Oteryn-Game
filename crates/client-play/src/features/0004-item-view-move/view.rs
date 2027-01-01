
impl crate::play::PlayLink {
    /// What refused or failed item, container and use actions say in the status line, one entry
    /// per kind of action. Success and waiting stay silent.
    #[cfg(bevy_shell)]
    pub fn item_notices(&self) -> [Option<String>; 5] {
        use oteryn_client_ui::localization::tr;
        const SILENT: [&str; 8] = [
            "Item moved",
            "Moving container contents; stops at the first refusal",
            "Sort accepted",
            "Opened",
            "Closed",
            "Waiting for server",
            "Container page request refused. Retrying…",
            "Waiting for the server",
        ];
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let look = mailbox
            .screen_look
            .as_ref()
            .map(|look| oteryn_client_ui::world_interaction::menu::State::one_line(&look.text));
        let told = |text: Option<String>| {
            text.filter(|text| {
                !text.is_empty()
                    && *text != oteryn_client_ui::item_use::view::targeting_hint()
                    && Some(text) != look.as_ref()
                    && !SILENT.iter().any(|silent| text == silent || text == tr(silent))
            })
            .map(|text| {
                oteryn_client_ui::localization::feedback(
                    oteryn_client_ui::item_use::view::spoken_move(&text),
                )
            })
        };
        [
            told(mailbox.containers.feedback.map(str::to_owned)),
            // A queued move that is on its way does not hide why the one before it failed.
            told(mailbox.item_movement.feedback.map(str::to_owned)),
            told(mailbox.browse_field.feedback.clone()),
            told(
                mailbox
                    .world_context
                    .feedback(std::time::Instant::now())
                    .and_then(|text| {
                        oteryn_client_ui::item_use::view::spoken(&text).map(str::to_owned)
                    }),
            ),
            // Without a sort the panel only says that the session has none.
            told(
                Some(&mailbox.properties.container_sort)
                    .filter(|panel| panel.selected)
                    .map(|panel| panel.feedback.clone()),
            ),
        ]
    }
    /// When the last answer to a use or a look came. The same refusal told again is a new line.
    #[cfg(bevy_shell)]
    pub fn use_answered_at(&self) -> Option<std::time::Instant> {
        crate::play::mailbox::lock(&self.mailbox)
            .world_context
            .feedback_at
    }
    pub fn item_movement_status(&self) -> &'static str {
        let movement = self.item_movement();
        if movement.dragged.is_some() {
            tr!("Dragging item: release over inventory, an equipment slot, a container or map tile")
        } else if movement.prompt.is_some() {
            tr!("Choose the item count in the Move stack window")
        } else if movement.pending {
            tr!("Moving item…")
        } else {
            oteryn_client_ui::localization::tr(
                movement
                    .feedback
                    .unwrap_or("Drag items between inventory, equipment, containers and map"),
            )
        }
    }
}
