mod input;
mod protocol;

pub use input::open_key;
pub use oteryn_client_runtime::vip::{VipCommand, VipResponse, vip};
pub use protocol::{Intent, apply_result, request};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VipPanel {
    pub account_view: Option<String>,
    pub account_open: bool,
    pub account_fields: [String; 3],
    pub friends_filter: FriendsFilter,
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub revision: u64,
    pub view: Option<String>,
    pub feedback: Option<String>,
}

#[must_use]
pub fn panel_text(panel: &VipPanel) -> String {
    if !panel.selected {
        return tr!("VIP unavailable in this session").into();
    }
    let mut text = panel
        .view
        .clone()
        .unwrap_or_else(|| tr!("Loading VIP list…").into());
    if let Some(feedback) = &panel.feedback {
        text.push_str("\r\n");
        text.push_str(feedback);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_runtime::vip::CommandStatus;
    #[test]
    fn vip_rate_limit_feedback_includes_server_wait() -> Result<(), &'static str> {
        let mut panel = VipPanel {
            selected: true,
            revision: 7,
            view: Some(r#"{"entries":[]}"#.into()),
            ..VipPanel::default()
        };
        request(&mut panel, Intent::Query(0)).ok_or("VIP query")?;
        apply_result(
            &mut panel,
            &VipResponse {
                status: CommandStatus::Accepted,
                result: vip::ResultView {
                    code: 8,
                    revision: 7,
                    number: 0,
                    wait: 3,
                    view: String::new(),
                },
            },
        );
        assert!(!panel.pending);
        assert!(panel_text(&panel).contains("You are exhausted. Wait 3 s"));
        Ok(())
    }

    #[test]
    fn vip_unavailable_detail_is_feedback_and_preserves_the_list() -> Result<(), &'static str> {
        let confirmed = r#"{"entries":[]}"#;
        let mut panel = VipPanel {
            selected: true,
            revision: 7,
            view: Some(confirmed.into()),
            ..VipPanel::default()
        };
        for (view, feedback) in [
            (
                r#"{"reason":"holder_unavailable"}"#,
                "VIP data is temporarily unavailable. Try again in a moment.",
            ),
            (
                "",
                "VIP data is temporarily unavailable. Try again in a moment.",
            ),
            (
                r#"{"reason":"unknown"}"#,
                "VIP data is temporarily unavailable. Try again in a moment.",
            ),
            (
                "{",
                "VIP data is temporarily unavailable. Try again in a moment.",
            ),
        ] {
            request(&mut panel, Intent::Query(0)).ok_or("VIP query")?;
            let bytes = vip::encode_result(9, 0, 0, 0, view).map_err(|_| "encode reply")?;
            apply_result(
                &mut panel,
                &VipResponse {
                    status: CommandStatus::Accepted,
                    result: vip::decode_result(&bytes).map_err(|_| "decode reply")?,
                },
            );
            assert_eq!(panel.feedback.as_deref(), Some(feedback));
            assert!(!panel.pending);
            assert_eq!(panel.revision, 7);
            assert_eq!(panel.view.as_deref(), Some(confirmed));
        }
        Ok(())
    }

    #[test]
    fn requests_every_operation_and_displays_refusals() {
        let mut panel = VipPanel {
            selected: true,
            ..VipPanel::default()
        };
        let intents = [
            Intent::Add("A".into()),
            Intent::Remove(1),
            Intent::GroupAdd("G".into()),
            Intent::GroupRename(1, "H".into()),
            Intent::GroupRemove(1),
            Intent::Accept(1),
            Intent::Reject(1),
            Intent::Revoke(1),
            Intent::Withdraw(1),
            Intent::Status(1),
            Intent::Query(0),
        ];
        for intent in intents {
            assert!(request(&mut panel, intent).is_some());
            panel.pending = false;
        }
        assert!(
            request(
                &mut panel,
                Intent::Edit {
                    number: 1,
                    text: "friend".into(),
                    icon: 2,
                    notify: true,
                    groups: vec![1]
                }
            )
            .is_some()
        );
        apply_result(
            &mut panel,
            &VipResponse {
                status: CommandStatus::Accepted,
                result: vip::ResultView {
                    code: 4,
                    revision: 3,
                    number: 0,
                    wait: 0,
                    view: "{\"entries\":[]}".into(),
                },
            },
        );
        assert!(panel_text(&panel).contains("You cannot add more buddies."));
        assert_eq!(panel.revision, 3);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FriendsFilter {
    #[default]
    All,
    Confirmed,
    Invitations,
}
/// Account/world consent view from the existing VIP owner, without inferring main characters.
pub fn friends_text(panel: &VipPanel) -> String {
    if !panel.selected {
        return tr!("Friends unavailable in this session").into();
    }
    let Some(raw) = panel.view.as_deref() else {
        return tr!("Loading Friends…").into();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return tr!("Friends reply is invalid; refresh").into();
    };
    let mut text = String::from(tr!("Friends and invitations (current page)\r\n"));
    if panel.friends_filter != FriendsFilter::Invitations {
        for row in value["entries"].as_array().into_iter().flatten() {
            let confirmed = row["confirmed"] == true;
            if panel.friends_filter == FriendsFilter::Confirmed && !confirmed {
                continue;
            }
            if let Some(name) = row["name"].as_str() {
                text.push_str(&format!(
                    "{name} — {}\r\n",
                    if confirmed {
                        "friend"
                    } else {
                        tr!("invitation sent")
                    }
                ));
            }
        }
    }
    if panel.friends_filter != FriendsFilter::Confirmed {
        for row in value["consents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["accepted"] != true)
        {
            if let Some(name) = row["name"].as_str() {
                text.push_str(&lfmt!("{name} — invitation received\r\n", name = name));
            }
        }
    }
    text
}

#[cfg(test)]
#[path = "tests/e2e_s04a.rs"]
mod e2e_s04a;
