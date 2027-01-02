use super::*;
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
#[test]
fn public_catalogue_paging_uses_wire_filters_and_keeps_confirmed_page_on_refusal()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        search: "silver".into(),
        category: "sword".into(),
        ..Default::default()
    };
    let command = request_page(&mut panel, false).ok_or("first query")?;
    let query = catalogue::PageQuery::new(0, "silver", "sword").map_err(|_| "query")?;
    assert_eq!(
        decode_request(&command.payload).map_err(|_| "request")?,
        Request::CataloguePage(query)
    );
    let reply = Reply {
        status: 1,
        requests: vec![],
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: 11,
            count: 1,
            tier: 0,
            name: "Silver sword".into(),
            attributes: vec![("Weapon Type".into(), "sword".into())],
        }],
        catalogue: Some(catalogue::Page {
            next: Some(20),
            categories: vec!["sword".into(), "rune".into()],
        }),
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|_| "reply")?,
        },
    );
    assert!(panel.categories().contains(&"rune"));
    let command = request_page(&mut panel, true).ok_or("next query")?;
    assert_eq!(
        decode_request(&command.payload).map_err(|_| "request")?,
        Request::CataloguePage(
            catalogue::PageQuery::new(20, "silver", "sword").map_err(|_| "query")?
        )
    );
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Rejected,
            payload: vec![],
        },
    );
    assert!(panel.catalogue.contains_key(&11));
    assert_eq!(
        panel.catalogue_page.as_ref().and_then(|page| page.next),
        Some(20)
    );
    panel.search = "different".into();
    assert!(request_page(&mut panel, true).is_none());
    Ok(())
}

#[test]
fn catalogue_sources_keep_separate_item_and_creature_cursors()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        catalogue_definition: "40000".into(),
        catalogue_query: Some(catalogue::PageQuery::new(0, "", "").map_err(|_| "query")?),
        catalogue_page: Some(catalogue::Page {
            next: Some(40000),
            categories: vec![],
        }),
        ..Default::default()
    };
    panel.catalogue.insert(
        40000,
        InspectedItem {
            slot: 0,
            definition_ref: 40000,
            count: 1,
            tier: 0,
            name: "Sword".into(),
            attributes: vec![],
        },
    );
    let request = request_sources(&mut panel, false).ok_or("sources")?;
    assert_eq!(
        decode_request(&request.payload).map_err(|_| "request")?,
        Request::CatalogueSources {
            definition: 40000,
            after: 0
        }
    );
    let reply = Reply {
        status: 1,
        requests: vec![],
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: 40000,
            count: 1,
            tier: 0,
            name: "Sword".into(),
            attributes: vec![("Dropped by".into(), "Dragon".into())],
        }],
        catalogue: Some(catalogue::Page {
            next: Some(256),
            categories: vec![],
        }),
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|_| "reply")?,
        },
    );
    assert_eq!(panel.catalogue_sources, ["Dragon"]);
    assert_eq!(panel.catalogue_source_next, Some(256));
    let page = request_page(&mut panel, true).ok_or("catalogue next")?;
    assert_eq!(
        decode_request(&page.payload).map_err(|_| "request")?,
        Request::CataloguePage(catalogue::PageQuery::new(40000, "", "").map_err(|_| "query")?)
    );
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Rejected,
            payload: vec![],
        },
    );
    let source = request_sources(&mut panel, true).ok_or("sources next")?;
    assert_eq!(
        decode_request(&source.payload).map_err(|_| "request")?,
        Request::CatalogueSources {
            definition: 40000,
            after: 256
        }
    );
    let mut wrong = reply;
    wrong.items[0].definition_ref = 39999;
    if let Some(page) = &mut wrong.catalogue {
        page.next = Some(512);
    }
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 3,
            server_sequence: 3,
            status: CommandStatus::Accepted,
            payload: encode_reply(&wrong).map_err(|_| "reply")?,
        },
    );
    assert_eq!(panel.catalogue_sources, ["Dragon"]);
    assert_eq!(panel.catalogue_source_next, Some(256));
    request_page(&mut panel, false).ok_or("restart catalogue")?;
    let invalid_page = Reply {
        status: 1,
        requests: vec![],
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: 40000,
            count: 1,
            tier: 0,
            name: "Sword".into(),
            attributes: vec![],
        }],
        catalogue: Some(catalogue::Page {
            next: Some(256),
            categories: vec![],
        }),
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 4,
            server_sequence: 4,
            status: CommandStatus::Accepted,
            payload: encode_reply(&invalid_page).map_err(|_| "reply")?,
        },
    );
    assert_eq!(
        panel.catalogue_page.as_ref().and_then(|page| page.next),
        Some(40000)
    );
    Ok(())
}

#[test]
fn catalogue_item_selection_clears_sources_when_the_selected_template_changes() {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    for id in [10, 20] {
        panel.catalogue.insert(
            id,
            InspectedItem {
                slot: 0,
                definition_ref: id,
                count: 1,
                tier: 0,
                name: format!("Item {id}"),
                attributes: vec![],
            },
        );
    }
    assert!(panel.select_item(false));
    assert_eq!(panel.catalogue_definition, "10");
    panel.catalogue_source_definition = 10;
    panel.catalogue_sources.push("Dragon".into());
    assert!(panel.select_item(false));
    assert_eq!(panel.catalogue_definition, "20");
    assert!(panel.catalogue_sources.is_empty());
    assert_eq!(panel.catalogue_source_definition, 0);
}

#[test]
fn alphabetical_page_continues_across_decreasing_references()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let item = |definition_ref, name: &str| InspectedItem {
        definition_ref,
        name: name.into(),
        count: 1,
        tier: 0,
        slot: 0,
        attributes: vec![],
    };
    let accept = |panel: &mut Panel, after, items| -> Result<(), Box<dyn std::error::Error>> {
        let query = catalogue::ordered_items(after, 0, "", true).map_err(|_| "query")?;
        request(panel, Request::CatalogueQuery(query)).ok_or("command")?;
        let reply = Reply {
            status: 1,
            items,
            requests: vec![],
            catalogue: None,
        };
        apply_result(
            panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_reply(&reply).map_err(|_| "reply")?,
            },
        );
        Ok(())
    };
    let mut first = item(11, "Armor");
    first.attributes.push(("Catalogue next".into(), "7".into()));
    accept(&mut panel, 0, vec![first, item(7, "Blade")])?;
    assert_eq!(
        panel
            .ordered_items()
            .map(|row| row.definition_ref)
            .collect::<Vec<_>>(),
        [11, 7]
    );
    assert!(panel.select_item(false));
    assert_eq!(panel.catalogue_definition, "7");
    accept(&mut panel, 7, vec![item(1, "Axe")])?;
    assert_eq!(panel.feedback, "Invalid catalogue page order");
    accept(&mut panel, 7, vec![item(1, "Sword")])?;
    // The later page joins the list, and the chosen item stays chosen.
    assert_eq!(
        panel
            .ordered_items()
            .map(|row| row.definition_ref)
            .collect::<Vec<_>>(),
        [11, 7, 1]
    );
    assert_eq!(panel.catalogue_definition, "7");
    Ok(())
}

#[test]
fn catalogue_encodings_switch_without_reusing_the_other_cursor()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let page = catalogue::PageQuery::new(0, "", "").map_err(|_| "page query")?;
    panel.catalogue_query = Some(page);
    panel.catalogue_page = Some(catalogue::Page {
        next: Some(100),
        categories: vec![],
    });
    panel.catalogue_sources.push("Dragon".into());
    let compact = catalogue::items(0, 0, "").map_err(|_| "compact query")?;
    request(&mut panel, Request::CatalogueQuery(compact)).ok_or("compact request")?;
    let mut reply = Reply {
        status: 1,
        requests: vec![],
        catalogue: None,
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: 10,
            count: 1,
            tier: 0,
            name: "Sword".into(),
            attributes: vec![
                ("Catalogue next".into(), "10".into()),
                ("Catalogue categories".into(), "Weapon".into()),
            ],
        }],
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|_| "compact reply")?,
        },
    );
    assert_eq!(panel.catalogue_next, Some(10));
    assert!(panel.catalogue_query.is_none());
    assert!(panel.catalogue_page.is_none());
    assert!(panel.catalogue_sources.is_empty());
    assert!(request_page(&mut panel, true).is_none());
    request_page(&mut panel, false).ok_or("page request")?;
    reply.items[0].attributes.clear();
    reply.catalogue = Some(catalogue::Page {
        next: Some(20),
        categories: vec!["sword".into()],
    });
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|_| "page reply")?,
        },
    );
    assert!(panel.catalogue_next.is_none());
    assert!(panel.catalogue_query_categories.is_empty());
    assert_eq!(panel.catalogue_query, Some(page));
    assert_eq!(
        panel.catalogue_page.as_ref().and_then(|page| page.next),
        Some(20)
    );
    Ok(())
}

#[test]
fn catalogue_details_and_compact_sources_preserve_browse_pagination()
-> Result<(), Box<dyn std::error::Error>> {
    for detail in [
        Request::Catalogue(10),
        Request::CatalogueQuery(catalogue::Query::Drops {
            reference: 10,
            after: 0,
        }),
    ] {
        let query = catalogue::PageQuery::new(0, "", "").map_err(|_| "query")?;
        let mut panel = Panel {
            selected: true,
            catalogue_query: Some(query),
            catalogue_page: Some(catalogue::Page {
                next: Some(20),
                categories: vec![],
            }),
            catalogue_next: Some(20),
            ..Default::default()
        };
        request(&mut panel, detail).ok_or("detail request")?;
        let reply = Reply {
            status: 1,
            requests: vec![],
            catalogue: None,
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 10,
                count: 1,
                tier: 0,
                name: "Sword".into(),
                attributes: vec![],
            }],
        };
        apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_reply(&reply).map_err(|_| "reply")?,
            },
        );
        assert_eq!(panel.catalogue_query, Some(query));
        let next = request_page(&mut panel, true).ok_or("browse continuation")?;
        assert_eq!(
            decode_request(&next.payload).map_err(|_| "decode")?,
            Request::CataloguePage(catalogue::PageQuery::new(20, "", "").map_err(|_| "query")?)
        );
        assert_eq!(panel.catalogue_next, Some(20));
    }
    Ok(())
}

#[test]
fn compact_drop_sources_preserve_inspected_attributes() -> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let item = InspectedItem {
        slot: 0,
        definition_ref: 10,
        count: 1,
        tier: 0,
        name: "Sword".into(),
        attributes: vec![
            ("attack".into(), "25".into()),
            ("Dropped by".into(), "Full source detail".into()),
        ],
    };
    panel.catalogue.insert(10, item);
    for after in [0, 10] {
        request(
            &mut panel,
            Request::CatalogueQuery(catalogue::Query::Drops {
                reference: 10,
                after,
            }),
        )
        .ok_or("sources request")?;
        let reply = Reply {
            status: 1,
            requests: vec![],
            catalogue: None,
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 10,
                count: 1,
                tier: 0,
                name: "Sword".into(),
                attributes: if after == 0 {
                    vec![
                        ("Drop sources".into(), format!("Dragon {after}")),
                        ("Catalogue drop next".into(), "10".into()),
                    ]
                } else {
                    vec![("Drop sources".into(), format!("Dragon {after}"))]
                },
            }],
        };
        apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_reply(&reply).map_err(|_| "reply")?,
            },
        );
        assert_eq!(panel.catalogue_drop_next, (after == 0).then_some(10));
        let cached = panel.catalogue.get(&10).ok_or("cached item")?;
        assert!(cached.attributes.contains(&("attack".into(), "25".into())));
        assert!(
            cached
                .attributes
                .contains(&("Dropped by".into(), "Full source detail".into()))
        );
        assert_eq!(
            cached
                .attributes
                .iter()
                .filter(|(key, _)| key == "Drop sources")
                .count(),
            1
        );
        assert!(
            cached
                .attributes
                .contains(&("Drop sources".into(), format!("Dragon {after}")))
        );
    }
    Ok(())
}

/// A later page joins the rows; a new search starts the list over.
#[test]
fn a_following_page_joins_the_list_until_the_next_search() -> Result<(), Box<dyn std::error::Error>>
{
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    for (after, search, id, rows) in [
        (0, "", 11, vec![11]),
        (11, "", 12, vec![11, 12]),
        (0, "axe", 30, vec![30]),
    ] {
        let query = catalogue::items(after, 0, search).map_err(|_| "query")?;
        request(&mut panel, Request::CatalogueQuery(query)).ok_or("command")?;
        let reply = Reply {
            status: 1,
            requests: vec![],
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: id,
                count: 1,
                tier: 0,
                name: format!("Item {id}"),
                attributes: vec![],
            }],
            catalogue: None,
        };
        apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: encode_reply(&reply).map_err(|_| "reply")?,
            },
        );
        assert_eq!(panel.catalogue.keys().copied().collect::<Vec<_>>(), rows);
        assert_eq!(panel.catalogue_definition, rows[0].to_string());
    }
    Ok(())
}

/// Items beyond the most the client keeps are told, not dropped behind the player's back.
#[test]
fn a_browse_that_fills_the_list_says_so() -> Result<(), Box<dyn std::error::Error>> {
    let full = 2050_usize;
    let blade = |id: u32| InspectedItem {
        slot: 0,
        definition_ref: id,
        count: 1,
        tier: 0,
        name: format!("Blade {id}"),
        attributes: vec![],
    };
    let after = u32::try_from(full - 1)?;
    let mut panel = Panel {
        selected: true,
        catalogue: (1..=after).map(|id| (id, blade(id))).collect(),
        catalogue_query_categories: vec!["Weapon".into()],
        ..Default::default()
    };
    let query = catalogue::items(after, 1, "").map_err(|_| "query")?;
    request(&mut panel, Request::CatalogueQuery(query)).ok_or("request")?;
    let mut last = blade(after + 1);
    last.attributes
        .push(("Catalogue next".into(), (after + 1).to_string()));
    let reply = Reply {
        status: 1,
        requests: vec![],
        catalogue: None,
        items: vec![last],
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|_| "reply")?,
        },
    );
    assert_eq!(panel.catalogue.len(), full);
    assert!(panel.catalogue_cut);
    assert!(
        panel.catalogue_next.is_none(),
        "no page is asked for in vain"
    );
    Ok(())
}
