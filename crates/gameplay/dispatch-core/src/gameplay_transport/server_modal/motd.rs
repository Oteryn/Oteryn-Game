//! Core part of `gameplay_transport::server_modal::motd`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_protocol_oteryn::server_modal::Dialog;

const OK_BUTTON: u8 = 1;

pub fn dialog(text: &str) -> Option<Dialog> {
    (!text.is_empty()).then(|| Dialog {
        id: 1,
        title: "Message of the day".into(),
        message: text.to_owned(),
        choices: Vec::new(),
        buttons: vec![(OK_BUTTON, "Ok".into())],
        default_button: Some(OK_BUTTON),
        cancel_button: Some(OK_BUTTON),
        image: None,
    })
}
