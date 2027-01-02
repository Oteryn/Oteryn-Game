//! Does small things one after another as the player does them: looks, uses, presses a button of
//! the action bar, opens a menu. After each one the player must see an outcome or a message.
use super::{
    screen::Screen,
    sights::{Sights, Watch},
};
use crate::{
    automation::{
        probe::{Evidence, Opens, Sight, judge_press, judge_use, same_text, too_far},
        rules::{Thing, beside, keep_own, leave_alone, name},
        survey::{Finding, Verdict, distance},
    },
    bevy_shell::{automation::Controls, owner::ActivePlay},
};
use bevy::prelude::*;
use oteryn_client_ui::{localization::tr, world_interaction::menu::Target};
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, EntityRef, ItemEntry};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

mod acts;
mod menus;
#[cfg(test)]
mod tests;

/// How long an action may take to show something.
const ANSWER: Duration = Duration::from_secs(2);
/// An outcome stays this long on the screen before it is read, so that a message beside it counts.
const READ: Duration = Duration::from_millis(400);
/// The longest wait when the client first walks to the thing.
const ON_THE_WAY: Duration = Duration::from_secs(10);
/// How long the character may stand still on its way to a thing.
const STUCK: Duration = Duration::from_secs(2);
/// The pause between two actions, so that the server does not refuse the second as too early.
const PAUSE: Duration = Duration::from_millis(700);
/// How often, and how many times, the survey tries to close what an action left open.
const CLOSE: Duration = Duration::from_millis(600);
const CLOSES: usize = 5;
/// How long the key for the item menu is held before the click.
const HOLD: Duration = Duration::from_millis(200);
/// So many places beside a far thing are tried.
const PLACES: usize = 3;

/// What the client says when a spell is refused in a protection zone.
const PROTECTED: &str = "This action is not permitted in a protection zone.";

/// The checks in their order, each with the reason when it had nothing to do.
const CHECKS: [(&str, &str); 6] = [
    ("use_map_item", "nothing in view can be used"),
    ("look", "nothing in view or carried"),
    ("use_own_item", "the character carries nothing to use"),
    ("action_bar", "the action bar is empty"),
    ("context_menu", "nothing has a menu"),
    ("menu_closes", "no menu opened"),
];

/// What a right click opens the menu of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuOf {
    GroundItem,
    Creature,
    Npc,
    OwnItem,
    ChatTab,
    BattleRow,
}

impl MenuOf {
    const ALL: [Self; 6] = [
        Self::GroundItem,
        Self::Creature,
        Self::Npc,
        Self::OwnItem,
        Self::ChatTab,
        Self::BattleRow,
    ];
}

#[derive(Clone, Debug)]
enum Job {
    Look(Thing),
    /// `walked`: the character went to the thing, because the server wanted it closer.
    Use {
        thing: Thing,
        name: String,
        walked: bool,
    },
    /// Uses a switched thing once more, so that it is as before.
    Back {
        thing: Thing,
        name: String,
        target: Target,
    },
    LookOwn(ItemEntry),
    UseOwn {
        item: ItemEntry,
        name: String,
    },
    Button(usize),
    Menu(MenuOf),
}

/// An action that waits for its outcome.
struct Run {
    job: Job,
    /// What the finding calls it.
    label: String,
    since: Instant,
    before: Evidence,
    sight: Sight,
    /// The thing on the map, to know it again.
    target: Option<Target>,
    place: Option<ActorPosition>,
    near: bool,
    /// The first outcome, and when it came.
    change: Option<(Instant, String)>,
    /// Where the character was last, and since when.
    stood: (ActorPosition, Instant),
}

enum Stage {
    /// Fills the queue for the next part of the work.
    Plan(usize),
    Next {
        at: Option<Instant>,
    },
    /// Holds the key that asks for the item menu.
    Holding {
        since: Instant,
    },
    Waiting(Box<Run>),
    Walking {
        thing: Thing,
        name: String,
        places: VecDeque<ActorPosition>,
        stood: (ActorPosition, Instant),
    },
    /// Closes what the action opened.
    Tidy {
        during: String,
        before: Box<Evidence>,
        at: Option<Instant>,
        tries: usize,
    },
    Done,
}

/// What one frame gives to read.
#[derive(Clone, Copy)]
pub(super) struct Eyes<'a, 'w, 's> {
    pub(super) play: &'a ActivePlay,
    pub(super) screen: &'a Screen<'w, 's>,
    pub(super) sights: &'a Sights<'w, 's>,
}

pub(super) struct Probes {
    stage: Stage,
    /// The part of the work that the queue belongs to.
    part: usize,
    queue: VecDeque<Job>,
    findings: Vec<Finding>,
    /// The messages of the item actions as of the last frame, and how often new ones came.
    notices: [Option<String>; 5],
    noticed: u64,
    /// The messages that came last.
    news: Vec<String>,
    /// Where the server said that the character stands in a protection zone.
    protected: Option<ActorPosition>,
    /// The monster that was attacked for the attack spells.
    victim: Option<EntityRef>,
}

impl Default for Probes {
    fn default() -> Self {
        Self {
            stage: Stage::Plan(0),
            part: 0,
            queue: VecDeque::new(),
            findings: Vec::new(),
            notices: Default::default(),
            noticed: 0,
            news: Vec::new(),
            protected: None,
            victim: None,
        }
    }
}

const fn tile(at: ActorPosition) -> TileCoord {
    TileCoord::new(at.x, at.y)
}

/// The same thing, also after its state changed: the server then gives a base object a new revision.
fn same_thing(one: &Target, other: &Target) -> bool {
    match (one, other) {
        (Target::Object(one), Target::Object(other)) => one.placement == other.placement,
        _ => one == other,
    }
}

impl Probes {
    fn found(&mut self, check: &str, label: &str, result: Verdict, detail: impl Into<String>) {
        self.findings
            .push(Finding::new(format!("{check}:{label}"), result, detail));
    }

    /// Goes on with the work; `true` when all of it is over.
    pub(super) fn advance(
        &mut self,
        now: Instant,
        owner: &mut crate::bevy_shell::owner::HostOwner,
        controls: &mut Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
        watch: &mut Watch,
    ) -> bool {
        let Some(play) = owner.play.as_ref() else {
            return false;
        };
        let notices = play.link.item_notices();
        let pairs = notices.iter().zip(&self.notices);
        let news = pairs.filter(|(now, last)| now != last);
        let news: Vec<_> = news.filter_map(|(now, _)| now.clone()).collect();
        if !news.is_empty() {
            self.noticed += 1;
            self.news = news;
        }
        self.notices = notices;
        match std::mem::replace(&mut self.stage, Stage::Done) {
            Stage::Plan(part) => self.plan(now, part, play, controls),
            Stage::Next { at } if at.is_some_and(|at| now < at) => self.stage = Stage::Next { at },
            Stage::Next { .. } => match self.queue.pop_front() {
                Some(job) => self.start(now, job, owner, controls, commands),
                None => self.stage = Stage::Plan(self.part + 1),
            },
            Stage::Holding { since } if now.duration_since(since) < HOLD => {
                self.stage = Stage::Holding { since };
            }
            Stage::Holding { .. } => {
                self.open_menu(now, MenuOf::OwnItem, owner, controls, commands);
                menus::control_key(controls, false);
            }
            Stage::Waiting(run) => {
                let eyes = Eyes {
                    play,
                    screen: &controls.screen,
                    sights: &controls.sights,
                };
                self.wait(now, *run, eyes, watch);
            }
            Stage::Walking {
                thing,
                name,
                places,
                stood,
            } => self.walk(now, play, (thing, name), places, stood),
            Stage::Tidy {
                during,
                before,
                at,
                tries,
            } => {
                if at.is_some_and(|at| now.duration_since(at) < CLOSE) {
                    self.stage = Stage::Tidy {
                        during,
                        before,
                        at,
                        tries,
                    };
                } else {
                    self.tidy(now, owner, controls, watch, (during, before, tries));
                }
            }
            Stage::Done => {}
        }
        matches!(self.stage, Stage::Done)
    }

    /// Something is open, aimed or switched that was not before.
    pub(super) fn restoring(&self) -> bool {
        match &self.stage {
            Stage::Waiting(_) | Stage::Tidy { .. } | Stage::Holding { .. } => true,
            Stage::Next { .. } => matches!(self.queue.front(), Some(Job::Back { .. })),
            _ => false,
        }
    }

    /// Every check with its result. What the survey did not reach is `not_tested`.
    pub(super) fn finish(mut self) -> Vec<Finding> {
        let over = matches!(self.stage, Stage::Done);
        for (check, nothing) in CHECKS {
            let prefix = format!("{check}:");
            if !self
                .findings
                .iter()
                .any(|row| row.check.starts_with(&prefix))
            {
                let why = if over { nothing } else { "no time left" };
                self.findings
                    .push(Finding::new(check, Verdict::NotTested, why));
            }
        }
        if !over {
            let detail = format!(
                "no time for {} more actions of part {}, nor for the parts after it",
                self.queue.len(),
                self.part + 1
            );
            self.findings
                .push(Finding::new("probes_finished", Verdict::NotTested, detail));
        }
        self.findings
    }

    fn start(
        &mut self,
        now: Instant,
        job: Job,
        owner: &mut crate::bevy_shell::owner::HostOwner,
        controls: &mut Controls<'_, '_>,
        commands: &mut Commands<'_, '_>,
    ) {
        self.stage = Stage::Next {
            at: Some(now + PAUSE),
        };
        if let Job::Menu(of) = job {
            if of == MenuOf::OwnItem && menus::needs_control(owner) {
                menus::control_key(controls, true);
                self.stage = Stage::Holding { since: now };
            } else {
                self.open_menu(now, of, owner, controls, commands);
            }
            return;
        }
        let Some(play) = owner.play.as_ref() else {
            return;
        };
        let eyes = Eyes {
            play,
            screen: &controls.screen,
            sights: &controls.sights,
        };
        let mut run = self.run(now, job, eyes);
        let began = match &run.job {
            Job::Look(thing) | Job::Use { thing, .. } if !acts::there(play, thing) => {
                Err((Verdict::NotTested, "it is gone or out of view".into()))
            }
            Job::Look(thing) => acts::look(play, thing),
            Job::Use { thing, .. } => acts::use_thing(play, thing),
            Job::Back { thing, target, .. } => {
                let same = play
                    .view
                    .world_context_target(tile(thing.at))
                    .is_some_and(|now| same_thing(&now, target));
                if same {
                    acts::use_thing(play, thing)
                } else {
                    Err((Verdict::NotTested, "it stays as it is now".into()))
                }
            }
            Job::LookOwn(item) => acts::look_own(play, item),
            Job::UseOwn { item, .. } => acts::use_own(play, item),
            Job::Button(slot) => match self.press(*slot, play, controls, commands) {
                Ok(label) => {
                    run.label = label;
                    Ok(())
                }
                Err((label, why)) => {
                    run.label = label;
                    Err((Verdict::NotTested, why.into()))
                }
            },
            Job::Menu(_) => Ok(()),
        };
        match began {
            Ok(()) => self.stage = Stage::Waiting(Box::new(run)),
            Err((result, why)) => {
                let check = check_of(&run.job);
                self.found(check, &run.label, result, why);
            }
        }
    }

    /// The state before the action of `job`.
    fn run(&self, now: Instant, job: Job, eyes: Eyes<'_, '_, '_>) -> Run {
        let place = match &job {
            Job::Look(thing) | Job::Use { thing, .. } | Job::Back { thing, .. } => Some(thing.at),
            _ => None,
        };
        let label = match &job {
            Job::Look(thing) => format!("item {}", thing.appearance),
            Job::LookOwn(item) => format!("own item {}", item.item_definition_ref),
            Job::Use { name, .. } | Job::Back { name, .. } | Job::UseOwn { name, .. } => {
                name.clone()
            }
            Job::Button(slot) => format!("button {}", slot + 1),
            Job::Menu(of) => format!("{of:?}"),
        };
        let own = eyes.play.view.own_position();
        Run {
            label,
            since: now,
            before: self.evidence(now, eyes, place),
            sight: eyes
                .sights
                .sight(eyes.play, eyes.screen, &eyes.screen.shown()),
            target: place.and_then(|at| eyes.play.view.world_context_target(tile(at))),
            place,
            near: place.is_none_or(|at| at.floor == own.floor && distance(at, own) <= 1),
            change: None,
            stood: (own, now),
            job,
        }
    }

    fn wait(&mut self, now: Instant, mut run: Run, eyes: Eyes<'_, '_, '_>, watch: &mut Watch) {
        let mut after = self.evidence(run.since, eyes, run.place);
        let waited = now.duration_since(run.since);
        let own = eyes.play.view.own_position();
        if own != run.stood.0 {
            run.stood = (own, now);
        }
        // Looking has one outcome only: its text.
        let looks = matches!(run.job, Job::Look(_) | Job::LookOwn(_));
        if !looks {
            acts::drop_look(eyes.play, &mut after.said);
        }
        let change = if looks {
            // An older line may still be on the screen beside a look that shows nothing.
            (eyes.play.link.look_message())
                .filter(|_| run.before.heard[1] != after.heard[1])
                .filter(|look| after.said.iter().any(|line| same_text(line, &look.text)))
                .map(|_| after.said.join(" / "))
        } else if matches!(run.job, Job::Menu(_)) {
            let entries = eyes.sights.menu_entries(eyes.screen);
            (entries > 0).then(|| format!("{entries} entries"))
        } else {
            run.before.change(&after, run.near)
        };
        if run.change.is_none() {
            run.change = change.map(|change| (now, change));
        }
        let walks = !run.near && run.stood.0 != position(&run.before) && {
            now.duration_since(run.stood.1) < STUCK && waited < ON_THE_WAY
        };
        let over = match &run.change {
            Some((since, _)) => now.duration_since(*since) >= READ,
            None => waited >= ANSWER && !walks,
        };
        if !over {
            self.stage = Stage::Waiting(Box::new(run));
            return;
        }
        // An item may open what it likes; a look, a spell or a menu may not.
        if looks || matches!(run.job, Job::Button(_)) {
            let sight = eyes
                .sights
                .sight(eyes.play, eyes.screen, &eyes.screen.shown());
            for fault in run.sight.faults(&sight, Opens::Nothing) {
                watch.fault(&format!("{}:{}", check_of(&run.job), run.label), fault);
            }
        }
        let mut told = self.told(eyes.play, &run.before, &after);
        told.extend(eyes.play.link.world_context_feedback());
        if matches!(run.job, Job::Button(_)) {
            told.push(eyes.play.view.combat_answer().to_owned());
        }
        let answer = run.before.answer(&after, &told);
        if matches!(run.job, Job::Button(_))
            && !answer.is_empty()
            && eyes.play.view.combat_answer() == tr(PROTECTED)
        {
            self.protected = Some(own);
        }
        self.stage = Stage::Tidy {
            during: format!("{}:{}", check_of(&run.job), run.label),
            before: Box::new(run.before.clone()),
            at: None,
            tries: 0,
        };
        self.judge(now, run, &after, &answer, eyes.play);
    }

    fn judge(
        &mut self,
        now: Instant,
        run: Run,
        after: &Evidence,
        answer: &[String],
        play: &ActivePlay,
    ) {
        let change = run.change.map(|(_, change)| change);
        let raw = play.link.world_context_feedback().unwrap_or_default();
        let label = run.label;
        match run.job {
            Job::Look(_) | Job::LookOwn(_) => {
                let text = change.as_ref().and_then(|_| play.link.look_message());
                let Some(text) = text.map(|look| look.text) else {
                    self.found("look", &label, Verdict::Broken, format!("silent; {raw}"));
                    return;
                };
                let name = name(&text).to_owned();
                self.found("look", &name, Verdict::Works, text.replace('\n', " "));
                self.use_after_look(run.job, name, &text, play);
            }
            Job::Use {
                thing,
                name,
                walked,
            } => {
                let own = play.view.own_position();
                if change.is_none() && too_far(&raw) && !walked && thing.at.floor == own.floor {
                    self.stage = Stage::Walking {
                        thing,
                        name,
                        places: beside(thing.at, own).into_iter().take(PLACES).collect(),
                        stood: (own, now),
                    };
                    return;
                }
                let (result, mut detail) = judge_use(change, answer, &raw, thing.usable);
                detail.push_str(&format!(
                    "; item {} at {},{}",
                    thing.appearance, thing.at.x, thing.at.y
                ));
                // A lamp or a door is the same thing with another look. Food has one piece less.
                let switched = matches!(
                    (run.before.thing, after.thing),
                    (Some(was), Some(is)) if was.1 != is.1 && was.2 == is.2
                );
                if switched
                    && let Some(target) = run.target
                    && play
                        .view
                        .world_context_target(tile(thing.at))
                        .is_some_and(|now| same_thing(&now, &target))
                {
                    self.queue.push_front(Job::Back {
                        thing,
                        name: name.clone(),
                        target,
                    });
                }
                self.found("use_map_item", &name, result, detail);
            }
            Job::Back { name, .. } => {
                if change.is_none() {
                    let (_, said) = judge_use(None, answer, &raw, true);
                    self.found(
                        "use_map_item",
                        &name,
                        Verdict::NotTested,
                        format!("it stays as it is now: the second use {said}"),
                    );
                }
            }
            Job::UseOwn { item, name } => {
                let usable = acts::own_use(play, &item).is_some();
                let (result, detail) = judge_use(change, answer, &raw, usable);
                self.found("use_own_item", &name, result, detail);
            }
            Job::Button(_) => {
                let said = play.view.combat_answer();
                let (result, detail) = judge_press(change, answer, &format!("{raw}; {said}"));
                self.found("action_bar", &label, result, detail);
            }
            Job::Menu(_) => {
                let (result, detail) = match change {
                    Some(entries) => (Verdict::Works, entries),
                    None => (Verdict::Broken, "no menu opened".into()),
                };
                self.found("context_menu", &label, result, detail);
            }
        }
    }

    /// A thing with a harmless name is used next.
    fn use_after_look(&mut self, job: Job, name: String, look: &str, play: &ActivePlay) {
        match job {
            Job::Look(thing) => match leave_alone(look) {
                Some(why) => self.found("use_map_item", &name, Verdict::NotTested, why),
                None => self.queue.push_front(Job::Use {
                    thing,
                    name,
                    walked: false,
                }),
            },
            Job::LookOwn(item) => {
                // Most things are made to be worn or sold and not to be used.
                let Some((_, consumed)) = acts::own_use(play, &item) else {
                    return;
                };
                let why = keep_own(look, consumed, u64::from(item.count.get()));
                match why {
                    Some(why) => self.found("use_own_item", &name, Verdict::NotTested, why),
                    None => self.queue.push_front(Job::UseOwn { item, name }),
                }
            }
            _ => {}
        }
    }

    /// Walks next to a thing that the server found too far away, then uses it once more.
    fn walk(
        &mut self,
        now: Instant,
        play: &ActivePlay,
        (thing, name): (Thing, String),
        mut places: VecDeque<ActorPosition>,
        mut stood: (ActorPosition, Instant),
    ) {
        let own = play.view.own_position();
        if own != stood.0 {
            stood = (own, now);
        }
        if own.floor == thing.at.floor && distance(own, thing.at) <= 1 {
            self.queue.push_front(Job::Use {
                thing,
                name,
                walked: true,
            });
            self.stage = Stage::Next {
                at: Some(now + PAUSE),
            };
            return;
        }
        // The first place is asked for at once, the next one when the character stays where it is.
        if places.len() == PLACES || now.duration_since(stood.1) >= STUCK {
            let Some(place) = places.pop_front() else {
                self.found(
                    "use_map_item",
                    &name,
                    Verdict::NotTested,
                    "the character cannot get to it",
                );
                self.stage = Stage::Next { at: None };
                return;
            };
            play.link.request_target_walk(place);
            stood = (own, now);
        }
        self.stage = Stage::Walking {
            thing,
            name,
            places,
            stood,
        };
    }

    /// Closes the containers, menus, windows and the crosshair that the action left.
    fn tidy(
        &mut self,
        now: Instant,
        owner: &mut crate::bevy_shell::owner::HostOwner,
        controls: &mut Controls<'_, '_>,
        watch: &mut Watch,
        (during, before, tries): (String, Box<Evidence>, usize),
    ) {
        let Some(play) = owner.play.as_ref() else {
            return;
        };
        let shown = controls.screen.shown();
        let containers = acts::containers(play)
            .into_iter()
            .filter(|view| !before.containers.contains(view))
            .collect::<Vec<_>>();
        let menu = controls.sights.menu_entries(&controls.screen) > 0;
        let aiming = play.view.aiming(&play.link);
        let dialog = shown.dialogs > before.dialogs;
        let window = shown
            .windows
            .iter()
            .any(|window| !before.windows.iter().any(|old| old == window));
        let menu_probe = during.starts_with("context_menu:");
        let left = menu || aiming || dialog;
        if (left || window || !containers.is_empty()) && tries < CLOSES {
            for (view, handle) in containers {
                if let Some(handle) = std::num::NonZeroU64::new(handle) {
                    play.link.container_close_bound(view, handle);
                }
            }
            if left || window {
                super::press_escape(owner, controls);
            }
            self.stage = Stage::Tidy {
                during,
                before,
                at: Some(now),
                tries: tries + 1,
            };
            return;
        }
        if left {
            watch.fault(
                &during,
                "a menu, a dialog or the crosshair stays after Escape".into(),
            );
        }
        // Only a menu that opened can show that Escape closes it.
        if menu_probe && (menu || tries > 0) {
            let of = during.trim_start_matches("context_menu:").to_owned();
            let (result, detail) = if left {
                (Verdict::Broken, "it stays after Escape")
            } else {
                (Verdict::Works, "Escape closes it")
            };
            self.found("menu_closes", &of, result, detail);
        }
        self.stage = Stage::Next {
            at: Some(now + PAUSE),
        };
    }
}

const fn check_of(job: &Job) -> &'static str {
    match job {
        Job::Look(_) | Job::LookOwn(_) => "look",
        Job::Use { .. } | Job::Back { .. } => "use_map_item",
        Job::UseOwn { .. } => "use_own_item",
        Job::Button(_) => "action_bar",
        Job::Menu(_) => "context_menu",
    }
}

const fn position(of: &Evidence) -> ActorPosition {
    let (x, y, floor) = of.position;
    ActorPosition { x, y, floor }
}
