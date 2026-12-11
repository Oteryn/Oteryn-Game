use oteryn_client_runtime::container_tree::{
    CAPABILITY_CONTAINER_PAGES_V1, COMMAND_TYPE_CONTAINER_VIEW_SEEK, ContainerSeek,
};
use oteryn_client_runtime::raw_feature::FeatureCommand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAction {
    Previous,
    Next,
    First,
}

pub fn seek_command(seek: ContainerSeek) -> Option<FeatureCommand> {
    Some(FeatureCommand {
        capability: CAPABILITY_CONTAINER_PAGES_V1,
        kind: COMMAND_TYPE_CONTAINER_VIEW_SEEK,
        payload: seek.encode()?.to_vec(),
    })
}
