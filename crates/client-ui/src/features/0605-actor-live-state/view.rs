use oteryn_client_runtime::combat::EntityRef;

pub fn follow_caption(follow: Option<EntityRef>, row: EntityRef) -> Option<&'static str> {
    (follow == Some(row)).then_some(tr!("Following"))
}

pub fn shield_capacity(capacity: Option<u32>) -> Option<String> {
    capacity.map(|amount| amount.to_string())
}
