use bevy::prelude::Component;

#[derive(Component)]
pub(super) struct SupplyMenu;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SupplySelection {
    ShowAll,
    Delivery,
    Imbuement,
    ExcludeDelivery,
    ExcludeImbuement,
}

#[derive(Default)]
pub(super) struct SupplyFilter {
    pub(super) category: String,
    pub(super) exclude_delivery: bool,
    pub(super) exclude_imbuement: bool,
}

impl SupplyFilter {
    pub(super) fn parse(value: &str) -> Self {
        let mut filter = Self::default();
        let mut category = value.trim();
        loop {
            let (base, exclusion) = category.rsplit_once(';').unwrap_or(("", category));
            match exclusion.trim() {
                value if value.eq_ignore_ascii_case("!delivery") => filter.exclude_delivery = true,
                value if value.eq_ignore_ascii_case("!imbuement") => {
                    filter.exclude_imbuement = true;
                }
                _ => break,
            }
            category = base.trim();
        }
        filter.category = category.into();
        filter
    }

    pub(super) fn special_label(&self) -> Option<&'static str> {
        match self.category.as_str() {
            value if value.eq_ignore_ascii_case("delivery") => Some("Show Delivery Items"),
            value if value.eq_ignore_ascii_case("imbuement") => Some("Show Imbuement Items"),
            _ => None,
        }
    }

    pub(super) fn select(&mut self, selection: SupplySelection) {
        match selection {
            SupplySelection::ShowAll => self.category.clear(),
            SupplySelection::Delivery => self.category = "delivery".into(),
            SupplySelection::Imbuement => self.category = "imbuement".into(),
            SupplySelection::ExcludeDelivery => self.exclude_delivery = !self.exclude_delivery,
            SupplySelection::ExcludeImbuement => self.exclude_imbuement = !self.exclude_imbuement,
        }
    }

    pub(super) fn encode(self) -> String {
        // The browse query uses the existing 128-byte category field.
        let mut category = self.category.trim().to_owned();
        let suffix = match (self.exclude_delivery, self.exclude_imbuement) {
            (true, true) => ";!delivery;!imbuement",
            (true, false) => ";!delivery",
            (false, true) => ";!imbuement",
            (false, false) => "",
        };
        category.truncate(category.floor_char_boundary(128 - suffix.len()));
        category.push_str(if category.is_empty() {
            suffix.trim_start_matches(';')
        } else {
            suffix
        });
        category
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supply_filter_trims_category_when_encoding_exclusions() {
        let mut filter = SupplyFilter {
            category: "rune ".into(),
            ..Default::default()
        };
        filter.select(SupplySelection::ExcludeDelivery);
        assert_eq!(filter.encode(), "rune;!delivery");
        assert_eq!(
            SupplyFilter::parse("rune ; !delivery ; !imbuement").encode(),
            "rune;!delivery;!imbuement"
        );
    }
}
