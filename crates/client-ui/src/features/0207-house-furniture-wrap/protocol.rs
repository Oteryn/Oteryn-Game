use super::Panel;
pub fn request(panel: &mut Panel, payload: Vec<u8>) -> bool {
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return false;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return false;
    }
    use oteryn_client_runtime::raw_feature::house_wrap::Request;
    let action = if panel.handles_selected {
        Request::decode_with_handle(&payload).map(|(request, _)| request)
    } else {
        Request::decode(&payload)
    };
    if let Some(action) = action
        && panel.reviewed_payload.as_ref() != Some(&payload)
    {
        panel.feedback = lfmt!(
            "Review {:?} for item {:02x?} at {}, {}, floor {}. Press Wrap / place again to confirm. Changing the item or destination requires another review.",
            action.action,
            action.item,
            action.position[0],
            action.position[1],
            action.position[2]
        );
        panel.reviewed_payload = Some(payload);
        return false;
    }
    panel.reviewed_payload = None;
    panel.pending = true;
    panel.pending_payload = payload;
    panel.feedback.clear();
    true
}
