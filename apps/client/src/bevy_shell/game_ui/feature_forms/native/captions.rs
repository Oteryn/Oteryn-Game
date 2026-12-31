//! The windows' titles and the form buttons in Polish; the catalogue covers the rest.
use super::local;

/// The window's caption, without the key that some form titles name.
pub(in super::super) fn title(source: &str) -> &str {
    match source {
        "House podium" => local("House podium", "Podium w domu"),
        "Outfit Memorial" => local("Outfit Memorial", "Pamiątka stroju"),
        "Account Friends" => local("Account Friends", "Znajomi konta"),
        "Boss cooldown tracker" => local("Boss cooldown tracker", "Czasy odnowienia bossów"),
        "House furniture" => tr!("House furniture"),
        "Rotate house furniture" => tr!("Rotate house furniture"),
        "Writing and mail" => tr!("Writing and mail"),
        "Training" => tr!("Training"),
        "Timed items" => tr!("Timed items"),
        "Cast settings" => tr!("Cast settings"),
        "Live cast chat" => tr!("Live cast chat"),
        "Character information" => tr!("Character information"),
        "Rule violation record" => tr!("Rule violation record"),
        "Oteryn Premium overview" => local("Oteryn Premium overview", "Oteryn Premium"),
        _ => source.split(" — ").next().unwrap_or(source),
    }
}

/// A form button's caption in the player's language.
pub(super) fn caption(label: &'static str) -> &'static str {
    let polish = match label {
        "Refresh" => "Odśwież",
        "Close" => "Zamknij",
        // Who may use Exiva.
        "Add name" => "Dodaj gracza",
        "Remove selected" => "Usuń wybranego",
        "Allow everyone" => "Zezwól wszystkim",
        "Allow player list" => "Zezwól graczom z listy",
        "Allow own guild" => "Zezwól własnej gildii",
        "Allow own party" => "Zezwól własnej drużynie",
        "Allow VIP list" => "Zezwól graczom z listy VIP",
        // The podium.
        "Projection" => "Stan z serwera",
        "Set" => "Zapisz",
        "Outfit" => "Strój",
        "Mount" => "Wierzchowiec",
        "Creature" => "Stworzenie",
        "Turn clockwise" => "Obróć w prawo",
        "Preview artwork" => "Podgląd",
        "Toggle platform" => "Pokaż podium",
        "Toggle outfit" => "Pokaż strój",
        "Toggle mount" => "Pokaż wierzchowca",
        // The memorial.
        "Golden outfits" => "Złote stroje",
        "Token exchange" => "Wymiana żetonów",
        "Previous" => "Poprzedni",
        "Next" => "Następny",
        "Female / male" => "Kobieta / mężczyzna",
        "Preview addons" => "Dodatki",
        "Ask selected NPC" => "Zapytaj NPC",
        "Yes (current quote)" => "Tak (ta oferta)",
        "No" => "Nie",
        "Armour" => "Zbroja",
        "Boots" => "Buty",
        "Helmet" => "Hełm",
        // Item hotkeys.
        "Use key" => "Użyj klawisza",
        "Smart equip (applies at next login)" => {
            "Sprytne zakładanie (działa od następnego logowania)"
        }
        "Equip definition" => "Załóż teraz",
        // Friends.
        "Use this character as main" => "Ustaw tę postać jako główną",
        "Invite account" => "Zaproś konto",
        "Accept account friendship" => "Przyjmij",
        "Withdraw / revoke" => "Wycofaj / usuń",
        "Reject account invitation" => "Odrzuć",
        "Set friend group" => "Ustaw grupę",
        "Share with groups" => "Pokaż grupom",
        "Share publicly" => "Pokaż wszystkim",
        "Block invitations" => "Blokuj zaproszenia",
        "Unblock invitations" => "Odblokuj zaproszenia",
        // The cast; the catalogue has "allow the visible ones".
        "Allow shown" => "Pokazuj mnie",
        // Training.
        "Compare skills" => "Porównaj umiejętności",
        "Train Magic" => "Trenuj magię",
        "Train Fist" => "Trenuj walkę wręcz",
        "Train Club" => "Trenuj walkę obuchem",
        "Train Sword" => "Trenuj walkę mieczem",
        "Train Axe" => "Trenuj walkę toporem",
        "Train Distance" => "Trenuj walkę dystansową",
        // What the server knows of a character.
        "Self" => "Moje dane",
        "Visible" => "Dane gracza",
        "Find public main" => "Znajdź główną postać",
        _ => oteryn_client_ui::localization::tr(label),
    };
    local(label, polish)
}
