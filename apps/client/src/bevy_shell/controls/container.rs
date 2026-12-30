use super::*;
impl HostOwner {
    pub(in crate::bevy_shell) fn take_container_tool_request(
        &mut self,
    ) -> Option<ContainerToolRequest> {
        self.controls.container_tool.take()
    }
    pub(in crate::bevy_shell) fn request_container_tool(
        &mut self,
        tool: ContainerTool,
        position: Option<(i32, i32, i16)>,
        view: Option<(u8, oteryn_session::ItemHandle)>,
    ) -> bool {
        if self.modal_active() {
            return false;
        }
        let Some(play) = &self.play else {
            return false;
        };
        if play.view.gameplay_input_blocked(&play.link)
            || position.is_some_and(|position| position.2 != play.view.satellite_player().2)
            || view.is_some_and(|(id, handle)| {
                !play
                    .link
                    .container_panel()
                    .views
                    .as_ref()
                    .is_some_and(|views| {
                        views.views.iter().any(|view| {
                            view.view_id == id
                                && view.container_handle == handle
                                && view.browse.is_none()
                        })
                    })
            })
        {
            return false;
        }
        // Menu actions call the existing canonical opener, independent of the user's keyboard binding.
        let Some(event) = oteryn_client_ui::registered_key::press(match tool {
            ContainerTool::BrowseField => "0230-browse-field-open",
            ContainerTool::Depot => "0037-depot-open",
            ContainerTool::Search => "0153-depot-search-open",
            ContainerTool::Sort => "0146-container-sort-open",
        }) else {
            return false;
        };
        let events = [event];
        let opened = match tool {
            ContainerTool::BrowseField => play.link.browse_field_input(&events),
            ContainerTool::Depot => play.link.depot_input(&events),
            ContainerTool::Search => play.link.depot_search_input(&events),
            ContainerTool::Sort => play.link.container_sort_input(&events),
        };
        // The Depot already has its own retained window (game_ui::depot) over `depot_panel().open`.
        if opened && tool != ContainerTool::Depot {
            self.controls.container_tool = Some(ContainerToolRequest {
                generation: self.generation(),
                tool,
                position,
                view,
            });
        }
        opened
    }
}

impl HostOwner {
    pub(in crate::bevy_shell) fn request_container_page(
        &self,
        generation: u64,
        view: u8,
        handle: oteryn_session::ItemHandle,
        page: oteryn_session::container_tree::ContainerPage,
        action: oteryn_client_ui::container_tree::pages::PageAction,
    ) -> bool {
        if generation != self.generation() || self.modal_active() {
            return false;
        }
        self.play.as_ref().is_some_and(|play| {
            !play.view.gameplay_input_blocked(&play.link)
                && play.link.container_page_seek(view, handle, page, action)
        })
    }
}
