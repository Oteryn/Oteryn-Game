//! The subscribers of a creature's death in their fixed order, the one place that names them.
//!
//! The order is behaviour: change it only with a review of what each subscriber reads.
use super::quest_callbacks::{maior, phosphorus, script_actors, timira};
use super::soul_war_callbacks::greed;
use super::source_death::death_scripts;
use super::{
    attack, death_followups, echo_warden, gem_atelier_drops, grizzly_kills, hazard, kill_reward,
    party_xp, quest_death_loot, quest_kill_objectives, raid_live, soul_war_malice,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::creature_death::{
    CopiedDeathSubscriber, CreatureDeathSubscribers, DeathContributions, DeathFlow, DeathScene,
    LethalHit, ProjectedDeath, RecognisedDeath,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;

pub(super) static SUBSCRIBERS: CreatureDeathSubscribers = CreatureDeathSubscribers {
    lethal: &[
        maior_guardian,
        phosphorus_death,
        timira_death,
        soul_war_death,
        encounter_phase_death,
        // Takes the death over; the arena and Soulpit branch comes after it.
        feroxa_next_form,
    ],
    projected: &[
        quest_script_actor,
        boss_defeat_notice,
        encounter_phase_projection,
        quest_guardian,
    ],
    recognised: &[shared_room_death, death_followup, quest_combat_gate],
    entry: &[
        quest_kill_credit,
        quest_objectives,
        library_room_credit,
        kill_reward::freeze_death_outfit,
        quest_loot,
        corruptor_tutorial_loot,
        encounter_terminal,
    ],
    copied: &[
        CopiedDeathSubscriber {
            handles: |event| event == "SoulCageDeath",
            run: |runtime, states, death| {
                soul_war_malice::consume_cage_death(
                    runtime,
                    states,
                    death.room,
                    death.native,
                    death.begin,
                    death.event,
                    death.action_now_us,
                )
            },
        },
        CopiedDeathSubscriber {
            handles: |event| matches!(event, "GreedMonsterDeath" | "SoulSphereDeath"),
            run: |runtime, states, death| {
                greed::consume_death(
                    runtime,
                    states,
                    death.room,
                    death.native,
                    death.begin,
                    death.event,
                    death.action_now_us,
                )
            },
        },
        CopiedDeathSubscriber {
            handles: death_scripts::is_death_script,
            run: |runtime, states, death| {
                let fixed = (death.fixed_tiles)(runtime);
                states.native_callbacks.run_death_script(
                    runtime,
                    death.room,
                    death.native,
                    death.begin,
                    &fixed,
                    death.now_us,
                )
            },
        },
    ],
    contributions: DeathContributions {
        hazard_drop: hazard::death_drop,
        hazard_effects: hazard::effects,
        echo_draw: echo_warden::draw,
        echo_recipients: echo_warden::rewards::capture_recipients,
        echo_scroll: echo_warden::drops::warden_scroll,
        echo_catalyst: echo_warden::drops::warden_catalyst,
        soul_cores: echo_warden::drops::soul_core_drops,
        quest_tracks: |queue, creature| {
            grizzly_kills::tracks_creature(creature)
                || grizzly_kills::tracks_native_creature(queue, creature)
        },
        party_activity: party_xp::capture_activity_at_death,
        gut_bonus: attack::charm_combat::gut_bonus_hundredths,
        atelier_gems: |table, digest, death, recipient, kind| {
            gem_atelier_drops::roll(table, digest, death, recipient, kind.into())
        },
    },
};

fn maior_guardian(scene: &mut DeathScene<'_>, hit: &LethalHit) -> DeathFlow {
    if let Some(states) = scene.states {
        maior::note_guardian_death(states, scene.runtime, hit.target, hit.lethal);
    }
    DeathFlow::Next
}

fn phosphorus_death(scene: &mut DeathScene<'_>, hit: &LethalHit) -> DeathFlow {
    if let (Some(states), Some(observed)) = (scene.states, hit.observed_at) {
        phosphorus::note_death(
            states,
            scene.runtime,
            hit.target,
            hit.lethal,
            observed.get(),
        );
    }
    DeathFlow::Next
}

fn timira_death(scene: &mut DeathScene<'_>, hit: &LethalHit) -> DeathFlow {
    if let (Some(states), Some(observed)) = (scene.states, hit.observed_at) {
        timira::note_death(
            states,
            scene.runtime,
            hit.target,
            hit.lethal,
            observed.get(),
        );
    }
    DeathFlow::Next
}

fn soul_war_death(scene: &mut DeathScene<'_>, hit: &LethalHit) -> DeathFlow {
    if let Some(states) = scene.states {
        states
            .soul_war_callbacks
            .record_committed_death(scene.runtime, hit.target, hit.now_ms);
    }
    DeathFlow::Next
}

fn encounter_phase_death(scene: &mut DeathScene<'_>, hit: &LethalHit) -> DeathFlow {
    if let Some(states) = scene.states {
        states
            .encounter_phases
            .note_death(scene.runtime, hit.target, hit.at_us());
    }
    DeathFlow::Next
}

fn feroxa_next_form(scene: &mut DeathScene<'_>, hit: &LethalHit) -> DeathFlow {
    if raid_live::continue_feroxa_death(scene.runtime, hit.target) {
        DeathFlow::Handled
    } else {
        DeathFlow::Next
    }
}

fn quest_script_actor(scene: &mut DeathScene<'_>, death: &ProjectedDeath<'_>) -> DeathFlow {
    if death.first
        && let Some(states) = scene.states
    {
        script_actors::note_death(states, scene.runtime, death.hit.target);
    }
    DeathFlow::Next
}

fn boss_defeat_notice(scene: &mut DeathScene<'_>, death: &ProjectedDeath<'_>) -> DeathFlow {
    if let Some(boss) = death.defeated {
        scene.queue.publish_boss_defeat(
            scene.runtime,
            death.hit.target,
            death.hit.lethal,
            boss.to_owned(),
        );
    }
    DeathFlow::Next
}

fn encounter_phase_projection(scene: &mut DeathScene<'_>, death: &ProjectedDeath<'_>) -> DeathFlow {
    scene
        .states
        .and_then(|states| {
            states.encounter_phases.note_projected_death(
                scene.runtime,
                death.hit.target,
                death.hit.at_us(),
            )
        })
        .map_or(DeathFlow::Next, DeathFlow::Linked)
}

fn quest_guardian(scene: &mut DeathScene<'_>, death: &ProjectedDeath<'_>) -> DeathFlow {
    grizzly_kills::note_guardian_death(scene.queue, scene.runtime, death.hit.target);
    DeathFlow::Next
}

fn shared_room_death(scene: &mut DeathScene<'_>, death: &RecognisedDeath<'_>) {
    if death.wild
        && let Some(states) = scene.states
    {
        states.encounter_phases.shared_deaths.note_death(
            scene.runtime,
            death.hit.target,
            death.creature,
            death.hit.now_ms.saturating_mul(1000),
        );
    }
}

fn death_followup(scene: &mut DeathScene<'_>, death: &RecognisedDeath<'_>) {
    if death.wild
        && death.first
        && let Some(followup) =
            death_followups::after_death(scene.runtime, death.hit.target, death.creature)
    {
        scene.queue.state().death_followups.push(followup);
    }
}

fn quest_combat_gate(scene: &mut DeathScene<'_>, death: &RecognisedDeath<'_>) {
    if death.wild
        && death.first
        && let Some(states) = scene.states
    {
        states.quest_combat_gates.record(
            scene.runtime,
            death.hit.target,
            death.creature,
            death.hit.now_ms,
        );
    }
}

fn quest_kill_credit(
    scene: &mut DeathScene<'_>,
    entry: &mut PendingKillSettlement,
    lethal_unix_micros: Option<i64>,
) {
    if entry.soulpit_experience.is_none() {
        let room_source = scene.states.and_then(|states| {
            states
                .encounter_phases
                .room_source(scene.runtime, entry.facts.death)
        });
        grizzly_kills::capture(
            scene.runtime,
            scene.queue,
            entry,
            lethal_unix_micros,
            room_source.as_deref(),
        );
    }
}

fn quest_objectives(scene: &mut DeathScene<'_>, entry: &mut PendingKillSettlement, _: Option<i64>) {
    if entry.soulpit_experience.is_none() {
        quest_kill_objectives::capture(scene.runtime, scene.queue, scene.states, entry);
    }
}

fn library_room_credit(
    scene: &mut DeathScene<'_>,
    entry: &mut PendingKillSettlement,
    _: Option<i64>,
) {
    if matches!(
        entry.creature.as_str(),
        "oteryn:creature.ghulosh"
            | "oteryn:creature.gorzindel"
            | "oteryn:creature.lokathmor"
            | "oteryn:creature.mazzinor"
            | "oteryn:creature.the_scourge_of_oblivion"
            | "oteryn:creature.grand_master_oberon"
    ) {
        let roster = scene.states.and_then(|states| {
            states
                .encounter_phases
                .library_terminal_roster(scene.runtime, entry.target)
        });
        grizzly_kills::retain_library_room_credit(entry, roster.as_deref().unwrap_or_default());
    }
}

fn quest_loot(_: &mut DeathScene<'_>, entry: &mut PendingKillSettlement, _: Option<i64>) {
    quest_death_loot::capture(entry);
}

fn corruptor_tutorial_loot(
    scene: &mut DeathScene<'_>,
    entry: &mut PendingKillSettlement,
    _: Option<i64>,
) {
    if entry.creature == "oteryn:creature.the_corruptor" {
        entry.tutorial_loot = scene
            .queue
            .freeze_tutorial_loot(scene.runtime, entry.target);
    }
}

fn encounter_terminal(
    scene: &mut DeathScene<'_>,
    entry: &mut PendingKillSettlement,
    _: Option<i64>,
) {
    if let Some(states) = scene.states {
        states
            .encounter_phases
            .capture_terminal(scene.runtime, states, entry);
    }
}
