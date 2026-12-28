//! Bind the imported console callbacks once when spawning the controls.
//! Only known verb names can reach the game. Lua source is never evaluated.
use super::{Action, widgets::ChatLink};

pub(super) fn bind(id: &str, fallback: Action) -> Action {
    resolve(super::super::otui::CONSOLE_CLICKS, id).unwrap_or(fallback)
}

fn resolve(routes: Option<&[(&str, &str)]>, id: &str) -> Option<Action> {
    let (_, verb) = routes?.iter().find(|(source, _)| *source == id)?;
    match *verb {
        "Close" => Some(Action::Close),
        "Channels" => Some(Action::Channels),
        "Ignore" => Some(Action::Link(ChatLink::IgnoreList)),
        "SayMode" => Some(Action::Mode),
        "Toggle" => Some(Action::ComposerMode),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_clicks_follow_source_ids_even_when_reordered() {
        let routes = Some(
            [
                ("toggleChat", "Toggle"),
                ("ignoreButton", "Ignore"),
                ("sayModeButton", "SayMode"),
                ("channelsButton", "Channels"),
                ("closeChannelButton", "Close"),
            ]
            .as_slice(),
        );
        assert!(matches!(
            resolve(routes, "closeChannelButton"),
            Some(Action::Close)
        ));
        assert!(matches!(
            resolve(routes, "channelsButton"),
            Some(Action::Channels)
        ));
        assert!(matches!(
            resolve(routes, "ignoreButton"),
            Some(Action::Link(ChatLink::IgnoreList))
        ));
        assert!(matches!(
            resolve(routes, "sayModeButton"),
            Some(Action::Mode)
        ));
        assert!(matches!(
            resolve(routes, "toggleChat"),
            Some(Action::ComposerMode)
        ));
        let remapped = [("channelsButton", "Toggle")];
        assert!(matches!(
            resolve(Some(&remapped), "channelsButton"),
            Some(Action::ComposerMode)
        ));
    }

    #[test]
    fn absent_or_unsupported_console_routes_keep_native_actions() {
        let routes = [("channelsButton", "removeCurrentTab()"), ("other", "Close")];
        for source in [None, Some(routes.as_slice())] {
            for id in ["channelsButton", "missing"] {
                let action = resolve(source, id).unwrap_or(Action::Channels);
                assert!(matches!(action, Action::Channels));
            }
        }
    }
}
