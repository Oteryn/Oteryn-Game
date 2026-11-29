use oteryn_client_runtime::container_tree::{ItemHandle, OpenContainer};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CorpseWindow {
    projection: OpenContainer,
    dismissed: bool,
}

pub(crate) fn apply(window: &mut CorpseWindow, projection: OpenContainer) {
    *window = CorpseWindow {
        projection,
        dismissed: false,
    };
}

pub(crate) fn current(window: &CorpseWindow) -> Option<&OpenContainer> {
    (window.projection.container_handle.is_some() && !window.dismissed)
        .then_some(&window.projection)
}

impl CorpseWindow {
    pub(crate) fn dismiss(&mut self, handle: ItemHandle) {
        if current(self).and_then(|corpse| corpse.container_handle) == Some(handle) {
            self.dismissed = true;
        }
    }
}

#[cfg(test)]
#[test]
fn container_tree_corpse_projection_reopens_only_from_a_new_update() {
    let handle = ItemHandle::MIN;
    let mut window = CorpseWindow::default();
    let open = OpenContainer {
        container_handle: Some(handle),
        entries: Vec::new(),
    };

    apply(&mut window, open.clone());
    assert_eq!(current(&window), Some(&open));
    window.dismiss(handle);
    assert_eq!(current(&window), None);
    apply(&mut window, open.clone());
    assert_eq!(current(&window), Some(&open));
    apply(&mut window, OpenContainer::default());
    assert_eq!(current(&window), None);
}
