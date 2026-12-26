//! Cosmetic projection consumes only a fenced Quest copy and this generation's Creature policy.
use super::{ComposedFreshAdmission, GameSessionId};
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::appearance::{AppearanceContent, AppearanceSelection};
use oteryn_gameplay_items::novelty_items;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_quest_disguise(&self, session: GameSessionId) -> bool {
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return false;
        };
        let (version, tracks) = {
            let Ok(sessions) = self.states.quest_sessions.lock() else {
                return true;
            };
            let Some(entry) = sessions.get(&session) else {
                return false;
            };
            (
                entry.version,
                entry
                    .copy
                    .as_ref()
                    .and_then(|copy| copy.read_tracks(self.quest_catalogue.as_deref()?)),
            )
        };
        let mut creature = tracks.as_ref().and_then(|tracks| {
            oteryn_gameplay_quests::quest::world_callbacks::active_disguise(tracks)
                .ok()
                .flatten()
                .map(|rule| (rule.creature.clone(), None))
        });
        let recifar = oteryn_gameplay_quests::quest::make_believe::THALASSARA;
        if tracks.as_ref().and_then(|tracks| tracks.get(recifar)) == Some(&4) {
            creature = Some((
                oteryn_gameplay_quests::quest::make_believe::CULT_INITIATE.into(),
                None,
            ));
        }
        if let Some(&stamp) = tracks
            .as_ref()
            .and_then(|tracks| tracks.get(SPIKE_DISGUISE.stamp))
            .filter(|stamp| **stamp > 0)
        {
            let Ok(now) = self.root.quest_clock_seconds().await else {
                return true;
            };
            let elapsed = now.saturating_sub(stamp);
            if (0..i64::from(SPIKE_DISGUISE.seconds)).contains(&elapsed) {
                creature = Some((
                    SPIKE_DISGUISE.creature.into(),
                    Some((SPIKE_DISGUISE.seconds - elapsed as u32) * 1000),
                ));
            }
        }
        let look = creature.as_ref().and_then(|(key, _)| {
            native
                .policies()
                .policies()
                .iter()
                .find(|policy| {
                    policy.definition_key == *key && policy.definition_revision == "definition-r1"
                })
                .and_then(|policy| policy.outfit_appearance())
        });
        let runtime = self.runtime.lock().await;
        let Some(actor) = runtime.positioned_player_census().ok().and_then(|actors| {
            actors
                .into_iter()
                .find(|(_, _, present)| *present == session)
                .map(|(actor, _, _)| actor)
        }) else {
            return false;
        };
        if runtime.player_control_facts(actor, session).is_err() {
            return false;
        }
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return true;
        };
        if states.is_dead(actor) {
            return false;
        }
        if !states.spell_idle(&runtime, actor, session) {
            return true;
        }
        let Some(current) = states.get(&runtime, actor, session) else {
            return true;
        };
        // Serialize the version check and projection with publication of a newer quest copy.
        let Ok(sessions) = self.states.quest_sessions.lock() else {
            return true;
        };
        let Some(entry) = sessions.get(&session) else {
            return false;
        };
        if entry.version != version {
            return true;
        }
        match crate::spell::actor_conditions::stage_quest_disguise_for(
            current,
            look,
            creature.and_then(|(_, duration)| duration),
            self.owner_now().get() / 1000,
        ) {
            Ok(Some(next)) => {
                if !states.commit(&runtime, actor, session, next) {
                    return true;
                }
                states.owner_wake.notify_one();
                false
            }
            Ok(None) => false,
            Err(_) => true,
        }
    }
}

/// Resolve the kit's authored colours against the Creature and palette in the active generation.
pub(super) fn carried_disguise_selection(
    native: &NativeGameplayState,
    monster: &str,
    look_type: u32,
    colours: [u16; 4],
) -> Option<AppearanceSelection<String>> {
    let palette_size = native.cosmetics()?.palette_size();
    if colours.iter().any(|colour| *colour >= palette_size) {
        return None;
    }
    let appearances = native.spell_appearances()?;
    let creature = format!("oteryn:creature.{monster}");
    let member = appearances.for_creature(&creature, "definition-r1")?;
    if member.source_digest() != native.source_digest() || member.look_type() != look_type {
        return None;
    }
    let mut selection = member.selection();
    selection.colours = colours;
    selection.addons = 0;
    selection.mount_key = None;
    Some(selection)
}

pub(super) fn qualified_carried_disguise(
    native: &NativeGameplayState,
    look_type: u32,
    selection: &AppearanceSelection<String>,
) -> bool {
    novelty_items::rules().is_some_and(|rules| {
        rules.iter().flat_map(|rule| &rule.costumes).any(|costume| {
            costume.look_type == look_type
                && costume.colours == Some(selection.colours)
                && carried_disguise_selection(
                    native,
                    &costume.monster,
                    look_type,
                    selection.colours,
                )
                .as_ref()
                    == Some(selection)
        })
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SpikeDisguise<'a> {
    stamp: &'a str,
    creature: &'a str,
    seconds: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static SPIKE_DISGUISE: std::sync::LazyLock<SpikeDisguise<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/spike-disguise.json"
        ))
        .expect("invalid spike-disguise content")
    });

#[test]
fn loads_spike_disguise() {
    assert!(SPIKE_DISGUISE.seconds > 0);
}
