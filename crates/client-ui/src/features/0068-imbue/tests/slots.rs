use crate::imbue::*;

fn panel() -> ImbuePanel {
    ImbuePanel {
        selected: true,
        details_selected: true,
        item: Some(ItemHandle::MIN),
        window: Some(imbuement::ImbuementWindow {
            slot_count: 3,
            applied: vec![imbuement::AppliedImbuement {
                slot: 1,
                family: 2,
                tier: 1,
                remaining_ms: 7_200_000,
            }],
            offers: vec![
                imbuement::ImbuementOffer {
                    family: 4,
                    tier: 2,
                    gold: 90,
                    requires_premium: false,
                },
                imbuement::ImbuementOffer {
                    family: 5,
                    tier: 3,
                    gold: 250,
                    requires_premium: true,
                },
            ],
            clear_gold: 12,
        }),
        ..ImbuePanel::default()
    }
}

#[test]
fn t115_slot_view_selects_only_existing_slots_and_labels_empty_and_applied_slots() {
    let mut panel = panel();
    assert_eq!(slot_label(&panel, 0), "Slot 1: empty");
    assert!(slot_label(&panel, 1).starts_with("Slot 2: family"));
    assert!(slot_label(&panel, 1).contains("7200 seconds left"));
    assert_eq!(slot_label(&panel, 3), "");
    assert!(panel.select_slot(1));
    assert!(panel.can_clear());
    assert!(!panel.can_apply());
    assert!(panel.select_slot(2));
    assert!(!panel.can_clear());
    assert!(!panel.select_slot(3));
    assert_eq!(panel.slot, 2);
    panel.pending = true;
    assert!(!panel.select_slot(0));
    assert_eq!(panel.slot, 2);
}

#[test]
fn t115_cost_and_chance_detail_follows_the_selected_offer_and_its_quote() {
    let mut panel = panel();
    assert!(panel.select_offer(1));
    assert!(!panel.select_offer(2));
    let text = selected_detail_text(&panel);
    assert!(text.contains("Clear cost: 12 gold"));
    assert!(text.contains("Apply cost: 250 gold (premium required)"));
    assert!(text.contains("Success chance: 100%"));
    assert!(text.contains("Material details are unavailable"));
    panel.details = Some(oteryn_client_runtime::imbuement_details::Reply {
        item: ItemHandle::MIN,
        quotes: vec![oteryn_client_runtime::imbuement_details::Quote {
            family: 5,
            tier: 3,
            gold: 250,
            requires_premium: true,
            recipe_available: true,
            success_percent: 100,
            materials: vec![oteryn_client_runtime::imbuement_details::Material {
                definition_key: "oteryn:item.gold_token".into(),
                quantity: 4,
            }],
        }],
    });
    let text = selected_detail_text(&panel);
    assert!(text.contains("Quoted cost: 250 gold; success chance: 100%"));
    assert!(text.contains("4 × oteryn:item.gold_token"));
    assert!(panel.select_slot(0));
    assert!(panel.can_apply());
    if let Some(details) = &mut panel.details {
        details.quotes[0].recipe_available = false;
    }
    assert!(!panel.can_apply());
}

#[test]
fn imbuement_parity_rejects_conflicting_families_in_different_slots() {
    let mut panel = panel();
    panel.details_selected = false;
    if let Some(window) = &mut panel.window {
        window.applied[0].family = 21;
        window.offers[0].family = 22;
    }
    assert!(panel.select_slot(0));
    assert!(request(&mut panel, Intent::Apply).is_none());
    assert!(panel.select_offer(1));
    assert!(request(&mut panel, Intent::Apply).is_some());
}

#[test]
fn imbuement_parity_clears_stale_window_on_transport_refusal() {
    let mut panel = panel();
    panel.pending = true;
    panel.success = vec![75, 100];
    panel.details_affordable = vec![true, false];
    apply_result(
        &mut panel,
        &ImbueResponse {
            status: oteryn_client_runtime::imbue::CommandStatus::Rejected,
            reply: None,
            success: vec![],
        },
    );
    assert!(!panel.pending);
    assert!(panel.window.is_none());
    assert!(panel.success.is_empty());
    assert!(panel.details_affordable.is_empty());
    assert!(panel.feedback.is_some());
    assert!(request(&mut panel, Intent::Apply).is_none());
}

#[test]
fn imbuement_parity_allows_apply_after_material_details_refusal() -> Result<(), &'static str> {
    let mut panel = panel();
    let command = details::request(&mut panel).ok_or("material details request")?;
    details::apply(
        &mut panel,
        &command,
        &oteryn_client_runtime::raw_feature::GatedCommandResult {
            command_id: 1,
            status: oteryn_client_runtime::raw_feature::CommandStatus::Rejected,
            server_sequence: 1,
            payload: vec![],
        },
    );
    assert!(panel.details_feedback.is_some());
    assert!(request(&mut panel, Intent::Apply).is_some());
    Ok(())
}

#[test]
fn imbuement_parity_sends_apply_despite_an_old_unaffordable_quote() {
    let mut panel = panel();
    panel.affordability_selected = true;
    panel.details_affordable = vec![false];
    panel.details = Some(oteryn_client_runtime::imbuement_details::Reply {
        item: ItemHandle::MIN,
        quotes: vec![oteryn_client_runtime::imbuement_details::Quote {
            family: 4,
            tier: 2,
            gold: 90,
            requires_premium: false,
            recipe_available: true,
            success_percent: 100,
            materials: vec![],
        }],
    });
    assert_eq!(details::gold_affordable(&panel, 0), Some(false));
    assert!(request(&mut panel, Intent::Apply).is_some());
}
