use crate::content::QualifiedNativeEntryRoom;
use crate::foundation::MovementLocalPosition;

pub fn visual_position(position: MovementLocalPosition) -> Option<crate::map::overlay::TilePos> {
    Some(crate::map::overlay::TilePos {
        x: u16::try_from(position.x).ok()?,
        y: u16::try_from(position.y).ok()?,
        floor: i8::try_from(position.floor).ok()?.checked_neg()?,
    })
}

pub fn emit_speech(
    room: &QualifiedNativeEntryRoom,
    lines: Vec<
        oteryn_gameplay_encounters::bosses::source_callbacks::callback_speech::CallbackSpeech,
    >,
) {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::boot::BundleCollisionIndexExt;
    use oteryn_protocol_oteryn::chat::{ChatLine, ChatSpeechMode};
    let NativeMovementCollisionIndex::Bundle(map) = room.movement_cells().index() else {
        return;
    };
    for speech in lines {
        let ChatLine::Local {
            speaker_name,
            text,
            mode,
            ..
        } = speech.line()
        else {
            continue;
        };
        let Some(position) = visual_position(speech.position()) else {
            continue;
        };
        let Some(name) =
            oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(speaker_name).ok()
        else {
            continue;
        };
        map.map()
            .facts
            .emit_movement_speech(crate::map::facts::MovementSpeech {
                speaker: speech.actor(),
                position,
                talk_type: if *mode == ChatSpeechMode::Yell {
                    37
                } else {
                    36
                },
                text: text.clone(),
                captured_name: Some(name),
            });
    }
}

pub fn wire_position(at: MovementLocalPosition) -> Option<crate::map::overlay::TilePos> {
    if !(0..=15).contains(&at.floor) {
        return None;
    }
    Some(crate::map::overlay::TilePos {
        x: at.x.try_into().ok()?,
        y: at.y.try_into().ok()?,
        floor: at.floor.checked_neg()?.try_into().ok()?,
    })
}
