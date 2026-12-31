//! Session-local FIFO for confirmed progression and unlock banners.
use super::*;
use oteryn_client_runtime::character_info_panel::CharacterTitle;
use oteryn_client_ui::task_board::{creature_name, task_board::full};
use paper::Notice;
use std::{
    collections::{BTreeSet, VecDeque},
    time::Duration,
};

const TITLE_REFRESH: Duration = Duration::from_secs(10);

#[derive(Component)]
pub struct Banner;
#[derive(Resource, Default)]
pub struct Queue {
    generation: Option<u64>,
    message_namespace: u64,
    leader_kill_sequence: Option<u64>,
    learned_spells: Option<BTreeSet<u32>>,
    earned_titles: Option<Vec<CharacterTitle>>,
    next_title_refresh: Option<Duration>,
    pub task_board: Option<full::Reply>,
    progress: paper::Progress,
    pub pending: VecDeque<Notice>,
    pub current: Option<(Notice, Duration)>,
}
impl Queue {
    fn observe_titles(&mut self, earned: Vec<CharacterTitle>, notices: &mut VecDeque<Notice>) {
        if let Some(previous) = &self.earned_titles {
            for title in earned.iter().filter(|title| !previous.contains(title)) {
                let mut notice = Notice::new(
                    tr!("Title Gained"),
                    lfmt!("You have earned '{name}'", name = title.name()),
                );
                notice.mark = Some("control-character-information");
                notices.push_back(notice);
            }
        }
        self.earned_titles = Some(earned);
    }

    fn observe_tasks(&mut self, board: full::Reply, notices: &mut VecDeque<Notice>) {
        if let Some(previous) = self.task_board.replace(board)
            && let Some(board) = &self.task_board
            && previous.period == board.period
        {
            let (before, after) = (&previous.bounty, &board.bounty);
            if before.state == 2
                && after.state == 3
                && before.active == after.active
                && let Some(task) = &after.active
            {
                notices.push_back(Notice::line(format!(
                    "{} {}",
                    oteryn_client_ui::localization::tr("Bounty task completed:"),
                    creature_name(&task.race),
                )));
            }
            if previous.weekly.started && board.weekly.started {
                for (before, after) in previous.weekly.kills.iter().zip(&board.weekly.kills) {
                    if !after.race.is_empty()
                        && before.race == after.race
                        && before.required == after.required
                        && before.current < before.required
                        && after.current >= after.required
                    {
                        notices.push_back(Notice::line(format!(
                            "{} {}",
                            oteryn_client_ui::localization::tr("Weekly task completed:"),
                            creature_name(&after.race),
                        )));
                    }
                }
            }
        }
    }

    pub fn next(&mut self, now: Duration) {
        self.current = self.pending.pop_front().map(|text| (text, now));
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Queue>()
        .add_systems(Startup, setup.after(super::super::setup))
        .add_systems(Update, (feed, paper::project).chain());
}
fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    regions: Res<crate::bevy_shell::game_ui::GameRegions>,
) {
    paper::spawn(&mut commands, skins.font.clone(), Some(&regions));
}
pub fn feed(mut owner: NonSendMut<HostOwner>, time: Res<Time>, mut queue: ResMut<Queue>) {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if queue.generation != generation {
        *queue = Queue {
            generation,
            ..default()
        };
    }
    if let Some(play) = &owner.play {
        let mut notices: VecDeque<_> = play
            .link
            .take_achievement_banners()
            .into_iter()
            .map(Notice::line)
            .collect();
        let (screen_banners, _, _, namespace) = play.view.screen_message_controls();
        let banners_enabled = owner.settings.preferences.game_window.banner && screen_banners;
        let existing_notices = notices.len();
        let titles = play.link.character_info_panel();
        if titles.selected {
            let now = time.elapsed();
            let loaded = titles.own_titles.is_some();
            if let Some(titles) = titles.own_titles {
                queue.observe_titles(titles.earned, &mut notices);
                queue.next_title_refresh.get_or_insert(now + TITLE_REFRESH);
            }
            if !titles.pending
                && queue.next_title_refresh.is_none_or(|next| now >= next)
                && !play.view.gameplay_input_blocked(&play.link)
                && play.link.quiet_read()
            {
                if loaded {
                    play.link.refresh_own_character_titles();
                } else {
                    play.link.request_own_character_title();
                }
                queue.next_title_refresh = Some(now + TITLE_REFRESH);
            }
        }
        if let Some(board) = play
            .link
            .task_board_panel()
            .weekly
            .filter(|board| board.refusal == 0)
        {
            queue.observe_tasks(board, &mut notices);
        }
        if queue.message_namespace != namespace {
            queue.message_namespace = namespace;
            queue.leader_kill_sequence = None;
        }
        for notice in play.view.server_messages() {
            if let oteryn_session::ServerMessage::LeaderMonsterKilled {
                creature,
                charm_points,
            } = &notice.value
                && queue
                    .leader_kill_sequence
                    .is_none_or(|last| notice.server_sequence > last)
            {
                let name = oteryn_client_ui::prey::creature_label(creature);
                notices.push_back(Notice::new(
                    "Echo Warden Killed",
                    format!("{name}. You received {charm_points} Charm Points."),
                ));
                queue.leader_kill_sequence = Some(notice.server_sequence);
            }
        }
        let spells = play.link.spell_catalog_panel();
        if spells.selected {
            let initial_catalogue = queue.learned_spells.is_none();
            let learned = queue.learned_spells.get_or_insert_default();
            for spell in spells.catalog.entries() {
                if spell.learned && learned.insert(spell.cast_index) && !initial_catalogue {
                    notices.push_back(Notice::new("Unlocked spell", spell.name.clone()));
                }
            }
        } else {
            queue.learned_spells = None;
        }
        let preferences = &owner.settings.preferences.screenshots;
        let screenshot = notices.len() > existing_notices
            && preferences.on_achievement
            && !preferences.automatic_disabled;
        // The options for a level and a skill take their screenshot.
        let skills = play.link.skill_progress_panel();
        notices.extend(
            queue.progress.observe(
                skills.complete.map(|complete| complete.level),
                skills
                    .snapshot
                    .map(|snapshot| snapshot.skills.map(|skill| skill.level)),
            ),
        );
        if screenshot {
            owner.settings.request_screenshot();
        }
        if !banners_enabled {
            queue.pending.clear();
            queue.current = None;
            return;
        }
        queue.pending.extend(notices);
        if queue.current.is_none() {
            queue.next(time.elapsed());
        }
    }
}
fn click(
    event: On<Activate>,
    banners: Query<(), With<Banner>>,
    owner: NonSend<HostOwner>,
    time: Res<Time>,
    mut queue: ResMut<Queue>,
) {
    if banners.contains(event.entity)
        && owner.play.is_some()
        && queue.generation == Some(owner.generation())
    {
        queue.next(time.elapsed());
    }
}
pub mod paper;
