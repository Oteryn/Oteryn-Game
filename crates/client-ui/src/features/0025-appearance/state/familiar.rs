use oteryn_client_runtime::{
    appearance::familiar as wire,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
use std::sync::Arc;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FamiliarPanel {
    available: bool,
    catalogue: Option<Arc<wire::View>>,
    draft: Option<String>,
    pending: Option<u32>,
    feedback: String,
}

impl FamiliarPanel {
    pub fn new(available: bool) -> Self {
        Self {
            available,
            ..Self::default()
        }
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn catalogue(&self) -> Option<&wire::View> {
        self.catalogue.as_deref()
    }

    pub fn draft(&self) -> Option<&str> {
        self.draft.as_deref()
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn feedback(&self) -> &str {
        &self.feedback
    }

    pub fn can_apply(&self) -> bool {
        self.available
            && !self.pending()
            && self.catalogue().is_some_and(|catalogue| {
                self.draft().is_some_and(|key| {
                    catalogue
                        .selected
                        .as_ref()
                        .is_none_or(|choice| choice.key != key)
                })
            })
    }

    pub fn select(&mut self, key: &str) {
        if !self.pending()
            && self
                .catalogue()
                .is_some_and(|catalogue| catalogue.choices.iter().any(|choice| choice.key == key))
        {
            self.draft = Some(key.to_owned());
            self.feedback.clear();
        }
    }

    pub fn reset_draft(&mut self) {
        self.draft = self
            .catalogue()
            .and_then(|catalogue| catalogue.selected.as_ref())
            .map(|choice| choice.key.clone());
    }

    pub fn request(&mut self, kind: u32) -> Option<FeatureCommand> {
        if !self.available || self.pending() {
            return None;
        }
        let payload = match kind {
            wire::QUERY => Vec::new(),
            wire::CHANGE if self.can_apply() => wire::Change {
                root_revision: self.catalogue()?.root_revision,
                key: self.draft.clone()?,
            }
            .encode()?,
            _ => return None,
        };
        self.pending = Some(kind);
        self.feedback.clear();
        Some(FeatureCommand {
            capability: wire::CAPABILITY_FAMILIAR_APPEARANCE_V1,
            kind,
            payload,
        })
    }

    pub fn finish(&mut self, message: &str) {
        self.pending = None;
        self.feedback = message.into();
    }

    pub fn apply(&mut self, command: &FeatureCommand, result: &GatedCommandResult) {
        if self.pending != Some(command.kind) {
            return;
        }
        if result.status != CommandStatus::Accepted {
            self.finish(tr!("The server refused the appearance request"));
            return;
        }
        let reply = wire::View::decode(&result.payload).filter(|view| {
            command.kind == wire::QUERY
                || wire::Change::decode(&command.payload).is_some_and(|sent| {
                    view.root_revision >= sent.root_revision
                        && view
                            .selected
                            .as_ref()
                            .is_some_and(|choice| choice.key == sent.key)
                })
        });
        let Some(view) = reply else {
            self.finish(tr!("Invalid appearance reply"));
            return;
        };
        self.catalogue = Some(Arc::new(view));
        self.reset_draft();
        self.finish(if command.kind == wire::CHANGE {
            tr!("The server confirmed the request")
        } else {
            ""
        });
    }
}
