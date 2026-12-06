use oteryn_client_runtime::raw_feature::loop_training::{
    OfflineTrainingSkill, OfflineTrainingSkills,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Offline,
    Start,
    Status,
    Stop,
    CompareSkills,
    ChooseSkill(OfflineTrainingSkill),
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub offline_confirmed: bool,
    pub batch_summary: String,
    pub selected: bool,
    pub choice_selected: bool,
    pub skills: Option<OfflineTrainingSkills>,
    pub open: bool,
    pub pending: bool,
    pub pending_kind: u32,
    pub fields: [String; 3],
    pub feedback: String,
    pub summary: String,
    pub charges: Option<u32>,
    pub pool_seconds: Option<u32>,
}
impl Panel {
    pub fn begin(&mut self, kind: u32) -> bool {
        if !self.selected {
            self.feedback = tr!("Unavailable in this session").into();
            return false;
        }
        if self.pending {
            self.feedback = tr!("Waiting for the server").into();
            return false;
        }
        self.pending = true;
        self.pending_kind = kind;
        self.feedback.clear();
        true
    }
    pub fn failed(&mut self, message: &str) {
        self.pending = false;
        self.feedback = message.into();
    }
}
