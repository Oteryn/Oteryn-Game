//! The words of the market that stand outside the language catalogue.
pub(in crate::bevy_shell::game_ui) fn term(value: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return value;
    }
    match value {
        "TOO LARGE" => "ZA DUŻO",
        "Required level" => "Wymagany poziom",
        "Forge class" | "Class" => "Klasa",
        "Tier" => "Stopień",
        "Market" => "Rynek",
        "All" => "Wszystkie",
        "None" => "Brak",
        "Level" => "Poz.",
        "Voc." => "Prof.",
        "Show Locker only" => "Tylko depozyt",
        "Items:" => "Przedmioty:",
        "No items found" => "Brak przedmiotów",
        "Unknown item" => "Nieznany przedmiot",
        "Select an item" => "Wybierz przedmiot",
        "Search:" => "Szukaj:",
        "Item" => "Przedmiot",
        "Amount" => "Ilość",
        "Amount:" => "Ilość:",
        "Piece Price" => "Cena za szt.",
        "Piece Price:" => "Cena za szt.:",
        "Total" | "Total Price" => "Łącznie",
        "Total Price:" => "Łącznie:",
        "Price:" => "Cena:",
        "Fee:" => "Opłata:",
        "Gross Profit:" => "Przychód:",
        "Total Profit:" => "Zysk:",
        "Status" => "Stan",
        "Active" => "Aktywna",
        "Accepted" => "Przyjęta",
        "Cancelled" => "Anulowana",
        "Expired" => "Wygasła",
        "Ended" => "Zakończona",
        "Accept" => "Przyjmij",
        "Create" => "Utwórz",
        "Create Offer:" => "Nowa oferta:",
        "Cancel Offer" => "Anuluj ofertę",
        "Sell" => "Sprzedaż",
        "Buy" => "Kupno",
        "Anonymous" => "Anonimowo",
        "Offers" => "Oferty",
        "Details" => "Szczegóły",
        "Details:" => "Szczegóły:",
        "Statistics:" => "Statystyki:",
        "Name" => "Imię",
        "Ends At" => "Koniec",
        "Date" => "Data",
        "Description" => "Opis",
        "Try Again" => "Ponów",
        "This trade is still being settled." => "Ta transakcja jest jeszcze rozliczana.",
        "Number of Transactions" => "Liczba transakcji",
        "Highest Price" => "Najwyższa cena",
        "Average Price" => "Średnia cena",
        "Lowest Price" => "Najniższa cena",
        "My Offers" => "Moje oferty",
        "Current Offers" => "Bieżące oferty",
        "Offer History" => "Historia ofert",
        "Get Coins" => "Kup monety",
        "Coin Market" => "Rynek monet",
        "Close" => "Zamknij",
        "Sell Offers" => "Oferty sprzedaży",
        "Buy Offers" => "Oferty kupna",
        "Sell Offers:" => "Oferty sprzedaży:",
        "Buy Offers:" => "Oferty kupna:",
        "gold" => "złota",
        "Cash" => "Gotówka",
        "Bank" => "Bank",
        "Get Potions" => "Kup mikstury",
        "Piece price is far from the market average." => "Cena odbiega od średniej rynkowej.",
        "Counting the items in your depot…" => "Liczenie przedmiotów w depozycie…",
        "Market is unavailable in this session" => "Rynek niedostępny w tej sesji",
        "Waiting for the server…" => "Oczekiwanie na serwer…",
        _ => category_term(value),
    }
}

/// The server's name of the category that Tibia does not list.
pub(super) const UNCLASSIFIED: &str = "Unclassified";
/// The row below all others that lists the weapons of every weapon category.
pub(super) const ALL_WEAPONS: &str = "Weapons: All";

/// The name in Tibia's list for a category of the server (`category_label` of its protocol).
pub(super) fn category(name: &str) -> &str {
    match name {
        "Armour" => "Armors",
        "Neckwear" => "Amulets",
        "Decorations" => "Decoration",
        "Headwear" => "Helmets and Hats",
        "Legwear" => "Legs",
        "Other items" => "Others",
        "Premium items" => "Premium Scrolls",
        "Coin items" => "Tibia Coins",
        "Creature products" => "Creature Products",
        "Soul cores" => "Soul Cores",
        "Ammunition" => "Weapons: Ammo",
        "Axes" => "Weapons: Axes",
        "Clubs" => "Weapons: Clubs",
        "Distance weapons" => "Weapons: Distance",
        "Fist weapons" => "Weapons: Fist",
        "Swords" => "Weapons: Swords",
        "Wands and rods" => "Weapons: Wands",
        _ => name,
    }
}

/// Whether the ware belongs to one of Tibia's weapon categories.
pub(super) fn weapon(name: &str) -> bool {
    category(name).starts_with("Weapons: ")
}

/// The Polish words of Tibia's categories.
fn category_term(value: &str) -> &str {
    match value {
        "Armors" => "Zbroje",
        "Amulets" => "Amulety",
        "Boots" => "Buty",
        "Containers" => "Pojemniki",
        "Decoration" => "Dekoracje",
        "Food" => "Jedzenie",
        "Helmets and Hats" => "Hełmy i kapelusze",
        "Legs" => "Spodnie",
        "Others" => "Inne",
        "Potions" => "Mikstury",
        "Premium Scrolls" => "Zwoje Premium",
        "Rings" => "Pierścienie",
        "Runes" => "Runy",
        "Shields" => "Tarcze",
        "Tools" => "Narzędzia",
        "Valuables" => "Kosztowności",
        "Creature Products" => "Produkty ze stworzeń",
        "Quivers" => "Kołczany",
        "Soul Cores" => "Rdzenie dusz",
        "Weapons: Ammo" => "Broń: Amunicja",
        "Weapons: Axes" => "Broń: Topory",
        "Weapons: Clubs" => "Broń: Maczugi",
        "Weapons: Distance" => "Broń: Dystansowa",
        "Weapons: Fist" => "Broń: Pięści",
        "Weapons: Swords" => "Broń: Miecze",
        "Weapons: Wands" => "Broń: Różdżki",
        "Weapons: All" => "Broń: Wszystkie",
        _ => value,
    }
}
