//! Free source NPC healing under the existing Channel vitals and canonical condition owners.
mod gated;
use super::*;
use crate::content::npc_catalogue::healing::{HealingProfile, profile};
use crate::domain::condition::{ConditionType, DotElement, StatusKind};
use crate::gameplay_transport::npc_command::dialogue::travel_and_hirelings::TEXT as LINES;

pub(super) fn apply<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    command: super::host::UseCommand,
    intent: &NpcTalkIntent,
) -> Option<NpcTalkOutcome> {
    let session = command.game_session_id;
    let (_, _, key) = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        runtime,
        actor,
        session,
        intent,
    )?;
    let text = intent.text.trim_matches(' ');
    let aid = gated::request(admission, command, &key, text);
    let profile = profile(&key).or(aid.map(|_| HealingProfile::Standard))?;
    let greeting = matches!(
        profile,
        HealingProfile::RookGuard | HealingProfile::RookPriest
    ) && ["hi", "hello", "hail"]
        .iter()
        .any(|word| text.eq_ignore_ascii_case(word));
    let healing = if profile == HealingProfile::Full {
        oteryn_gameplay_npc::greeting::words(text)
            .iter()
            .any(|word| word == "healing")
    } else {
        text.eq_ignore_ascii_case("heal") || text.eq_ignore_ascii_case("healing")
    };
    if aid.is_none() && !greeting && !healing {
        return None;
    }
    let mut sessions = admission.host.npc_conversations().sessions.lock().ok()?;
    let conversation = sessions.get_mut(&session)?;
    if conversation
        .healing_command
        .is_some_and(|previous| command.command_id <= previous)
    {
        return Some(NpcConversations::bank_reply(
            intent,
            LINES.healing_attended.into(),
        ));
    }
    let mut states = admission.host.spell_states().try_lock().ok()?;
    if states.has_pending_spell_commit(actor, session)
        || runtime.assert_actor_spell_unreserved(actor).is_err()
        || runtime
            .player_control_facts(actor, session)
            .ok()?
            .control_loss
            .is_some()
    {
        return None;
    }
    let before = states.get(runtime, actor, session)?;
    let vitals = before.vitals();
    if vitals.health == 0 || states.is_dead(actor) {
        return None;
    }
    let now = admission.host.owner_now();
    let store = before.owned_conditions();
    if !store.accepts_time(now.get()) {
        return None;
    }
    let fire = ConditionType::DamageOverTime(DotElement::Fire);
    let poison = ConditionType::DamageOverTime(DotElement::Poison);
    let energy = ConditionType::DamageOverTime(DotElement::Energy);
    let has = |kind| {
        store.instances().iter().any(|instance| {
            instance.definition().condition_type() == kind
                && instance
                    .remaining_duration_ms(now.get())
                    .is_some_and(|remaining| remaining != 0)
        })
    };
    if greeting && vitals.health >= 65 && !has(fire) && !has(poison) {
        return None;
    }
    let mut cures = Vec::new();
    let mut target = vitals.health;
    let line;
    let mut effect = None;
    if let Some((aid, unlocked)) = aid {
        (target, effect, line) = aid.treat(unlocked, vitals.health, has, &mut cures);
    } else if profile == HealingProfile::Full {
        if vitals.health < vitals.max_health {
            target = vitals.max_health;
            cures.extend([
                fire,
                poison,
                energy,
                ConditionType::DamageOverTime(DotElement::Bleeding),
                ConditionType::Status(StatusKind::Drunk),
                ConditionType::DamageOverTime(DotElement::Drown),
                ConditionType::DamageOverTime(DotElement::Cursed),
                ConditionType::DamageOverTime(DotElement::Freezing),
                ConditionType::DamageOverTime(DotElement::Dazzled),
                ConditionType::Paralysis,
            ]);
            line = LINES.healing_path;
        } else {
            line = LINES.healing_path_healthy;
        }
    } else if greeting {
        target = vitals.health.max(65);
        cures.extend([fire, poison]);
        line = LINES.healing_wounds;
    } else if (profile != HealingProfile::PoisonGuard && has(fire))
        || has(poison)
        || (profile == HealingProfile::Standard && has(energy))
    {
        let kind = if profile != HealingProfile::PoisonGuard && has(fire) {
            fire
        } else if has(poison) {
            poison
        } else {
            energy
        };
        cures.push(kind);
        if profile != HealingProfile::Standard {
            target = vitals.health.max(65);
        }
        line = if kind == fire {
            LINES.healing_burning
        } else if kind == poison {
            LINES.healing_poisoned
        } else {
            LINES.healing_electrified
        };
    } else {
        let threshold = match profile {
            HealingProfile::Standard => 40,
            HealingProfile::RookPriest => 185,
            _ => 65,
        };
        if vitals.health < threshold && vitals.health < vitals.max_health {
            target = threshold;
            line = LINES.healing_hurt;
        } else {
            line = LINES.healing_healthy;
        }
    }
    let amount = u64::from(target.min(vitals.max_health).saturating_sub(vitals.health));
    let mut conditions = store.clone();
    for kind in cures {
        conditions.remove_type(kind);
    }
    let conditions_changed = &conditions != store;
    let (mut next, gained) = before.after_health_gain(amount)?;
    if conditions_changed {
        next.apply_batch_conditions(store, &conditions).ok()?;
        if gained == 0 {
            next.advance_batch_revision().ok()?;
        }
    }
    if (gained != 0 || conditions_changed) && !states.commit(runtime, actor, session, next) {
        return None;
    }
    if profile == HealingProfile::Full && gained != 0 {
        // Crystal enpa_deia_pema.lua:116, CONST_ME_MAGIC_BLUE.
        effect = Some(13);
    }
    if let Some(effect) = effect
        && let Some(map) = admission.host.bundle_map()
        && let Ok(position) = runtime.read_actor_position(actor)
        && let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(position.position().x),
            u16::try_from(position.position().y),
            i8::try_from(position.position().floor)
                .ok()
                .and_then(i8::checked_neg),
        )
    {
        map.facts
            .emit_movement_effect(crate::map::overlay::TilePos { x, y, floor }, effect);
    }
    conversation.healing_command = Some(command.command_id);
    conversation.premium = None;
    conversation.bank = None;
    conversation.exchange = None;
    let mut reply = NpcConversations::bank_reply(intent, line.into());
    if line.is_empty()
        && let Some(conversation) = &mut reply.conversation
    {
        conversation.lines.clear();
    }
    Some(reply)
}
