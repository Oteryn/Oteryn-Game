//! Pick Quest's track and Al Dee's exchange; the journal is `content/quests/journals/r4_pick_quest.json`.

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/pick-quest.json",
    pub TRACK: str = track,
    pub EXCHANGE: str = exchange,
);
