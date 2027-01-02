//! The boot check of the embedded catalogues that play reads through lookups.
use super::{
    admission_binding, arena_completion, authored_bindings, classic_dialogue, death_objectives,
    grave_danger, grizzly_adams, hot_cuisine, isle_of_evil, item_disguises, lightbearer,
    liquid_black, monk_shrines, native_kill_goals, npc_magic, npc_rules, reward_callbacks,
    rottin_walls, soul_war_dialogue, source_deaths, task_board, threatened_dreams, world_callbacks,
};
use std::fmt::Debug;

fn named<T, E: Debug>(name: &str, result: Result<T, E>) -> Result<(), String> {
    result
        .map(|_| ())
        .map_err(|error| format!("{name}: {error:?}"))
}

fn present<T>(name: &str, value: Option<T>) -> Result<(), String> {
    value.map(|_| ()).ok_or_else(|| format!("{name}: invalid"))
}

/// Reads every embedded catalogue once. Their lookups admit nothing from an invalid document,
/// so it refuses the boot here, and none is parsed for the first time during play.
pub(super) fn check() -> Result<(), String> {
    named("World callbacks", world_callbacks::check())?;
    named("reward callbacks", reward_callbacks::embedded_callbacks())?;
    named("bound callback owners", admission_binding::check())?;
    named("item disguises", item_disguises::load())?;
    named("arena-completion.json", arena_completion::rule())?;
    named("death objectives", death_objectives::load())?;
    named("shared death objectives", death_objectives::shared())?;
    named("native death bindings", source_deaths::rules())?;
    named("native-kill-goals.json", native_kill_goals::load())?;
    named("lightbearer.json", lightbearer::callbacks())?;
    named("killing-in-the-name-of.json", grizzly_adams::catalogue())?;
    named("Isle of Evil", isle_of_evil::load())?;
    named("NPC rules", npc_rules::NpcRuleCatalog::embedded())?;
    named("NPC rules", npc_rules::NpcRuleCatalog::runtime())?;
    named("Hot Cuisine", hot_cuisine::HotCuisineProgram::embedded())?;
    named("classic-quest-branches.json", classic_dialogue::check())?;
    named("Grave Danger dialogue", grave_danger::check())?;
    named("Liquid Black dialogue", liquid_black::check())?;
    named("soul-war.json", soul_war_dialogue::check())?;
    named(
        "bounty_elite_v1.json",
        task_board::full::elite::Policy::checked_in(),
    )?;
    present("client-ids.json", npc_magic::effects())?;
    present("monk-pilgrimage.json", monk_shrines::final_points())?;
    present(
        "r4_d06_bored_mini_world_change.json",
        authored_bindings::blood_herb_opening(),
    )?;
    present(
        "threatened-dreams.json",
        threatened_dreams::reply(
            threatened_dreams::ALKESTIOS,
            threatened_dreams::dialogue::ALKESTIOS_BOOK,
        ),
    )?;
    // Built in code and from a plain list: only read here before play needs them.
    task_board::full::master_creatures();
    rottin_walls::callbacks()
        .iter()
        .all(rottin_walls::accepts)
        .then_some(())
        .ok_or_else(|| "Rottin wall callbacks: invalid".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalogues_pass_and_a_refusal_names_its_document() {
        assert_eq!(check(), Ok(()));
        assert_eq!(
            named::<(), _>("broken.json", Err("line 1")),
            Err("broken.json: \"line 1\"".to_owned())
        );
        assert_eq!(
            present::<()>("broken.json", None),
            Err("broken.json: invalid".to_owned())
        );
    }
}
