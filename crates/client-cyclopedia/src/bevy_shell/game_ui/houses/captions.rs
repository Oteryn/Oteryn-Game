//! The texts of the Houses tab. The names of towns, houses and players stay as they are.
use super::*;

pub fn caption(en: &'static str) -> &'static str {
    if current() != Language::Pl {
        return oteryn_client_ui::localization::translate(current(), en);
    }
    match en {
        "Own Houses" => "Moje domy",
        "All States" => "Wszystkie stany",
        "Auctioned" => "Na aukcji",
        "Rented" => "Wynajęte",
        "Sort by name" => "Według nazwy",
        "Sort by size" => "Według wielkości",
        "Sort by rent" => "Według czynszu",
        "Sort by bid" => "Według oferty",
        "Sort by auction end" => "Według końca aukcji",
        "Houses and Flats" => "Domy i mieszkania",
        "Guildhalls" => "Siedziby gildii",
        "No house selected" => "Nie wybrano domu",
        "Auction" => "Aukcja",
        "Rental Details" => "Szczegóły wynajmu",
        "Pending Transfer" => "Trwające przekazanie",
        "Pending Move Out" => "Zaplanowana wyprowadzka",
        "There is no bid so far.\nBe the first to bid on this house." => {
            "Nie ma jeszcze żadnej oferty.\nZłóż pierwszą ofertę na ten dom."
        }
        "There is no bid so far." => "Nie ma jeszcze żadnej oferty.",
        "End Time:" => "Koniec:",
        "Highest Bid:" => "Najwyższa oferta:",
        "Your Limit:" => "Twój limit:",
        "Tenant:" => "Najemca:",
        "New Owner:" => "Nowy właściciel:",
        "Date:" => "Data:",
        "Price:" => "Cena:",
        "Size:" => "Wielkość:",
        "Max. Beds:" => "Łóżka:",
        "Rent:" => "Czynsz:",
        "Status:" => "Stan:",
        "Name:" => "Nazwa:",
        "auctioned" => "na aukcji",
        "no bid yet" => "brak ofert",
        "Bid:" => "Oferta:",
        "Ends in:" => "Koniec za:",
        "rented" => "wynajęty",
        "rented by" => "najemca:",
        "you" => "ty",
        "Previous houses" => "Poprzednie domy",
        "Next houses" => "Następne domy",
        "You own this house." => "To jest twój dom.",
        "This house is a shop." => "Ten dom jest sklepem.",
        "This house is going to be transferred." => "Ten dom zostanie przekazany.",
        "Bid" => "Licytuj",
        "Transfer" => "Przekaż",
        "Move Out" => "Wyprowadź",
        "Cancel Move Out" => "Anuluj wyprowadzkę",
        "Cancel Transfer" => "Anuluj",
        "Accept Transfer" => "Przyjmij",
        "Reject Transfer" => "Odrzuć",
        "Edit Lists" => "Listy dostępu",
        "Cancel" => "Wróć",
        "Save" => "Zapisz",
        "Remove Players" => "Usuń graczy",
        "Place Your Bid" => "Złóż ofertę",
        "Select Move Date" => "Wybierz datę wyprowadzki",
        "Transfer House" => "Przekaż dom",
        "Cancel House Transfer" => "Anuluj przekazanie domu",
        "Accept House Transfer" => "Przyjmij przekazanie domu",
        "Reject House Transfer" => "Odrzuć przekazanie domu",
        "Edit House List" => "Edytuj listę dostępu",
        "House Information" => "Informacje o domu",
        "Auction Information" => "Informacje o aukcji",
        "Move Information" => "Informacje o wyprowadzce",
        "Transfer Information" => "Informacje o przekazaniu",
        "Set bid limit:" => "Limit oferty:",
        "Move Date:" => "Data:",
        "Transfer Date:" => "Data przekazania:",
        "Transfer Price:" => "Cena przekazania:",
        "Select a date in the future!" => "Wybierz datę w przyszłości!",
        "Field must be completed." => "To pole trzeba wypełnić.",
        "All items you have left in the house will be automatically\nsent to your inbox." => {
            "Wszystkie przedmioty pozostawione w domu trafią\nautomatycznie do twojej skrzynki."
        }
        "Please remember to take your personal belongings out of\nthe house before you move out. Items remaining in the\nhouse are sent to your inbox before the transfer." => {
            "Pamiętaj, aby zabrać z domu swoje rzeczy. Przedmioty\npozostawione w domu trafią przed przekazaniem\ndo twojej skrzynki."
        }
        "If you want to keep this house, click on \"Cancel Transfer\"." => {
            "Jeśli chcesz zatrzymać ten dom, kliknij „Anuluj”."
        }
        "Make sure to have enough gold in your bank account to\npay the costs for this house transfer and the next rent.\nRemember to edit the door rights as only the guest list\nwill be reset after the transfer!" => {
            "Upewnij się, że masz w banku dość złota, aby zapłacić\nza przekazanie domu i następny czynsz. Pamiętaj o zmianie\ndostępu do drzwi: po przekazaniu czyszczona jest tylko\nlista gości!"
        }
        "Reject the transfer if you do not want the house\ntransferred to you." => {
            "Odrzuć przekazanie, jeśli nie chcesz przejąć\ntego domu."
        }
        "Guest List" => "Lista gości",
        "Subowner List" => "Lista współwłaścicieli",
        "Door in front of you" => "Drzwi przed tobą",
        "Door where you stand" => "Drzwi, przy których stoisz",
        "List:" => "Lista:",
        "Players on this list:" => "Gracze na liście:",
        "Character names, one per line" => "Imiona postaci, po jednym w wierszu",
        "Enter a unique character name or UUID per line" => {
            "Wpisz w każdym wierszu imię lub identyfikator jednej postaci, bez powtórzeń"
        }
        "Enter one @Guild or Rank@Guild selector per line" => {
            "Wpisz w każdym wierszu jeden wpis: @Gildia lub Ranga@Gildia"
        }
        "Guilds and ranks, one per line: @Guild or Rank@Guild" => {
            "Gildie i rangi, po jednej w wierszu: @Gildia lub Ranga@Gildia"
        }
        "Confirm House Action" => "Potwierdź",
        "Do you really want to remove all players from this list?" => {
            "Czy na pewno chcesz usunąć wszystkich graczy z tej listy?"
        }
        "Your bid was successful. You are currently holding the highest bid." => {
            "Oferta przyjęta. Twoja oferta jest obecnie najwyższa."
        }
        "Your bid was successful, but another player holds the highest bid." => {
            "Oferta przyjęta, ale najwyższą ofertę ma inny gracz."
        }
        "You have successfully initiated your move out." => "Wyprowadzka została zaplanowana.",
        "You have successfully cancelled your move out. You will keep the house." => {
            "Wyprowadzka została anulowana. Zatrzymujesz dom."
        }
        "You have successfully initiated the transfer of your house." => {
            "Przekazanie domu zostało rozpoczęte."
        }
        "You have successfully cancelled the transfer. You will keep the house." => {
            "Przekazanie zostało anulowane. Zatrzymujesz dom."
        }
        "You have successfully accepted the transfer." => "Przekazanie zostało przyjęte.",
        "You rejected the house transfer successfully. The old owner will keep the house." => {
            "Przekazanie zostało odrzucone. Dom zostaje u dotychczasowego właściciela."
        }
        "The access list has been saved." => "Lista dostępu została zapisana.",
        "Your bid was successful." => "Oferta przyjęta.",
        "Waiting for the server" => "Oczekiwanie na serwer",
        "Houses are unavailable in this session" => "Domy są niedostępne w tej sesji.",
        "House ownership is unavailable in this session" => {
            "Zarządzanie domami jest niedostępne w tej sesji."
        }
        "The server refused the action" => "Serwer odrzucił operację.",
        "You do not own a house." => "Nie masz domu.",
        "No houses found." => "Nie znaleziono domów.",
        _ => oteryn_client_ui::localization::translate(current(), en),
    }
}

/// `os.date("%Y-%m-%d, %H:%M")`; the server's days are UTC.
pub(super) fn moment(ms: i64) -> String {
    let text = format_ownership_date(ms);
    match (text.get(..10), text.get(11..16)) {
        (Some(day), Some(time)) => format!("{day}, {time} UTC"),
        _ => text,
    }
}

/// `%02dh %02dmin` of the list.
pub(super) fn remaining(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    format!("{:02}h {:02}min", minutes / 60, minutes % 60)
}

/// The questions of `house.lua`, which name the house and the terms the server will hold.
pub fn bid_question(house: &str, limit: u64, rent: u64) -> String {
    let [limit, rent] = [limit, rent].map(comma);
    if current() == Language::Pl {
        return format!(
            "Czy na pewno chcesz licytować dom „{house}”?\nTwój limit oferty to {limit}.\nPo \
             zakończeniu aukcji z twojego konta bankowego zostanie pobrana\nwygrana oferta oraz \
             czynsz za pierwszy miesiąc ({rent})."
        );
    }
    format!(
        "Do you really want to bid on the house '{house}'?\nYou have set your bid limit to \
         {limit}.\nWhen the auction ends, the winning bid plus the rent of {rent} for the first \
         month\nwill be debited from your bank account."
    )
}

pub(super) fn bid_information(ends: Option<i64>, rent: u64) -> String {
    let rent = comma(rent);
    let end = ends.map(moment);
    match (current() == Language::Pl, end) {
        (true, end) => format!(
            "Po zakończeniu aukcji{} z twojego konta\nbankowego zostanie pobrana wygrana oferta \
             oraz czynsz\nza pierwszy miesiąc ({rent}).",
            end.map_or_else(String::new, |end| format!(" ({end})"))
        ),
        (false, Some(end)) => format!(
            "When the auction ends at {end} the\nwinning bid plus the rent for the first month \
             ({rent}) will\nbe debited from your bank account."
        ),
        (false, None) => format!(
            "When the auction ends, the winning bid plus the rent for\nthe first month ({rent}) \
             will be debited from your bank account."
        ),
    }
}

/// The question before an action on an own or offered house.
pub(super) fn action_question(act: Act, terms: &Terms) -> String {
    let Terms {
        house,
        person,
        due,
        price,
        rent,
    } = terms;
    let date = moment(*due);
    let [price, rent] = [*price, *rent].map(comma);
    if current() == Language::Pl {
        return match act {
            Act::MoveOut => format!(
                "Czy na pewno chcesz wyprowadzić się z domu „{house}”?\nKliknij „Tak”, aby \
                 wyprowadzić się {date}."
            ),
            Act::KeepHouse => {
                format!(
                    "Czy na pewno chcesz zatrzymać dom „{house}”?\nWyprowadzka {date} zostanie anulowana."
                )
            }
            Act::Transfer => format!(
                "Czy na pewno chcesz przekazać dom „{house}” graczowi {person}?\nTermin \
                 przekazania: {date}.\nCena przekazania: {price}.\n\nPrzekazanie nastąpi tylko \
                 wtedy, gdy {person} je przyjmie!\n\nPrzedmioty pozostawione w domu trafią do \
                 twojej skrzynki."
            ),
            Act::Cancel => format!(
                "Czy na pewno chcesz zatrzymać dom „{house}”?\nDom nie zostanie przekazany \
                 graczowi {person} ({date})."
            ),
            Act::Accept => format!(
                "Czy chcesz przyjąć od gracza {person} dom „{house}”?\nTermin przekazania: \
                 {date}.\nCena przekazania: {price}, czynsz: {rent}.\n\nUpewnij się, że masz w \
                 banku dość złota na koszt przekazania i następny czynsz.\nPamiętaj o zmianie \
                 dostępu do drzwi: po przekazaniu czyszczona jest tylko lista gości!"
            ),
            _ => format!(
                "Czy na pewno chcesz odrzucić dom „{house}” od gracza {person}?\nNie otrzymasz \
                 tego domu. {person} zatrzyma dom i w każdej chwili może zaproponować nowe \
                 przekazanie."
            ),
        };
    }
    match act {
        Act::MoveOut => format!(
            "Do you really want to move out of the house '{house}'?\nClick on 'Yes' to move out \
             on {date}."
        ),
        Act::KeepHouse => format!(
            "Do you really want to keep your house '{house}'?\nYou will no longer move out on \
             {date}."
        ),
        Act::Transfer => format!(
            "Do you really want to transfer your house '{house}' to {person}?\nThe transfer is \
             scheduled for {date}.\nYou have set the transfer price to {price}.\n\nThe transfer \
             will only take place if {person} accepts it!\n\nPlease take all your personal \
             belongings out of the house before the day you move out.\nItems that remain in the \
             house are sent to your inbox."
        ),
        Act::Cancel => format!(
            "Do you really want to keep your house '{house}'?\nYou will no longer transfer the \
             house to {person} on {date}."
        ),
        Act::Accept => format!(
            "Do you want to accept the house transfer offered by {person} for the property \
             '{house}'?\nThe transfer is scheduled for {date}.\nThe transfer price was set to \
             {price}; the rent is {rent}.\n\nMake sure to have enough gold in your bank account \
             to pay the costs for this house transfer and the next rent.\nRemember to edit the \
             door rights as only the guest list will be reset after the transfer!"
        ),
        _ => format!(
            "Do you really want to reject the transfer for the house '{house}' offered by \
             {person}?\nYou will not get the house. {person} will keep the house and can set up \
             a new transfer anytime."
        ),
    }
}
