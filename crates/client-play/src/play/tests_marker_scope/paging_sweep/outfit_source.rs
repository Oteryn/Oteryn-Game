use super::*;
use oteryn_client_runtime::cyclopedia_character::gallery::{self as wire, owned};
use tokio::sync::mpsc::error::TryRecvError;

#[cfg_attr(not(bevy_shell), test)]
pub fn cyclo5_outfit_replays_the_in_flight_gallery_selection_once_after_init() -> Result<(), Error>
{
    for (caption, source) in [
        ("Browse owned appearances", None),
        ("Source: Quest", Some(owned::Source::Quest)),
    ] {
        let case = Case::new();
        case.outbox
            .cyclopedia_character_initialize_with_gallery(true, true);
        {
            let mut mailbox = lock(&case.link.mailbox);
            mailbox.properties.appearance.open = true;
            if source.is_some() {
                mailbox.cyclopedia_character.gallery.page = Some(wire::Page {
                    offset: 0,
                    total: 0,
                    entries: vec![],
                });
            }
        }
        let mut app = case.app("outfit")?;
        let select = control(&mut app, caption)?;
        press(&mut app, select, false);
        let request = case.feature()?;
        assert_eq!(
            owned::Query::decode(&request.payload).map_err(dbg_error)?,
            owned::Query {
                offset: 0,
                outfit_source: source,
            }
        );
        let _source_exchange = case
            .outbox
            .start_cyclopedia_exchange(&request)
            .ok_or("source exchange")?;

        let mut destination = super::super::cyclopedia_lifecycle::destination(2);
        destination.scope.selection.push(owned::CAPABILITY);
        super::super::cyclopedia_lifecycle::queue_scope_replacement(&mut destination)?;
        assert!(case.outbox.scope_publish(&mut destination));
        case.link.scope_presented(destination.scope.session);
        case.idle("Outfit selection replay before destination initialization");
        crate::play::session_initialize::initialize_scope(&destination, &case.outbox)?;
        let replay = case
            .feature()
            .map_err(|error| format!("missing Outfit replay for {caption}: {error}"))?;
        assert_eq!(replay, request);
        let exchange = case
            .outbox
            .start_cyclopedia_exchange(&replay)
            .ok_or("destination exchange")?;
        let gallery = wire::Page {
            offset: 0,
            total: 1,
            entries: vec![wire::Entry {
                kind: wire::Kind::Outfit,
                key: "destination-outfit".into(),
                look_type: 128,
            }],
        };
        let payload = owned::Page {
            sources: vec![owned::Source::Quest as u8],
            gallery: gallery.clone(),
        }
        .encode()
        .map_err(dbg_error)?;
        case.outbox
            .cyclopedia_reply(exchange, &response(true, payload));
        let shown = case.link.outfit_gallery().0;
        assert_eq!(shown.page, Some(gallery));
        assert_eq!(shown.outfit_source, source);
        case.idle("Outfit selection replay must run once");
    }
    Ok(())
}

#[cfg_attr(not(bevy_shell), test)]
pub fn cyclo4_outfit_source_change_supersedes_a_queued_gallery_page() -> Result<(), Error> {
    let case = Case::new();
    case.outbox
        .cyclopedia_character_initialize_with_gallery(true, true);
    let entries: Vec<_> = (0..wire::PAGE_SIZE)
        .map(|index| wire::Entry {
            kind: wire::Kind::Outfit,
            key: format!("outfit-{index}"),
            look_type: 128,
        })
        .collect();
    {
        let mut mailbox = lock(&case.link.mailbox);
        mailbox.properties.appearance.open = true;
        mailbox.cyclopedia_character.gallery.page = Some(wire::Page {
            offset: 0,
            total: wire::PAGE_SIZE as u16 + 1,
            entries: entries.clone(),
        });
        mailbox.cyclopedia_character.gallery.sources =
            vec![owned::Source::Quest as u8; entries.len()];
    }
    let mut app = case.app("outfit")?;
    let next = control(&mut app, "Next gallery page")?;
    let quest = control(&mut app, "Source: Quest")?;
    press(&mut app, next, false);
    press(&mut app, quest, false);

    let request = case.feature()?;
    assert_eq!(
        owned::Query::decode(&request.payload).map_err(dbg_error)?,
        owned::Query {
            offset: 0,
            outfit_source: Some(owned::Source::Quest),
        }
    );
    let exchange = case
        .outbox
        .start_cyclopedia_exchange(&request)
        .ok_or("Quest exchange")?;
    let payload = owned::Page {
        sources: vec![owned::Source::Quest as u8; entries.len()],
        gallery: wire::Page {
            offset: 0,
            total: wire::PAGE_SIZE as u16,
            entries,
        },
    }
    .encode()
    .map_err(dbg_error)?;
    case.outbox
        .cyclopedia_reply(exchange, &response(true, payload));

    let trailing_query = match case.outbox.scope_command(&case.receiver) {
        Err(TryRecvError::Empty) => None,
        Ok(PlayCommand::Feature(command)) => {
            Some(owned::Query::decode(&command.payload).map_err(dbg_error)?)
        }
        other => return Err(format!("unexpected command after the Quest reply: {other:?}").into()),
    };
    assert_eq!(trailing_query, None, "Quest must supersede the queued Next");
    app.update();
    control(&mut app, "Source: Quest (selected)")?;
    Ok(())
}
