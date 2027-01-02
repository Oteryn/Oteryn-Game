//! Native launcher strings and shared client language preference.
use bevy::{prelude::*, ui::UiSystems};

use oteryn_client_ui::localization::{Language, set_default};

#[derive(SystemSet, Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub(super) struct Localize;
pub(super) struct LauncherLanguages(pub(super) Language);
impl Plugin for LauncherLanguages {
    fn build(&self, app: &mut App) {
        let language = self.0;
        set_default(language);
        app.insert_resource(LauncherLanguage(language)).add_systems(
            PostUpdate,
            localize
                .in_set(Localize)
                .run_if(refresh_needed)
                .before(UiSystems::Prepare),
        );
    }
}

#[derive(Resource)]
pub(super) struct LauncherLanguage(pub(super) Language);

/// Keep launcher strings out of live chat and gameplay labels when hosted in the client.
#[derive(Resource)]
pub(super) struct LocaleRoot {
    pub(super) login: Entity,
    pub(super) footer: Entity,
    pub(super) picker: Option<Entity>,
    pub(super) alert: Option<Entity>,
    pub(super) names: std::collections::HashSet<String>,
}

#[derive(Component)]
pub(super) struct LanguageCaption;

#[derive(Component)]
struct Localized {
    source: String,
    rendered: String,
}

const ORDER: [Language; 6] = [
    Language::Pl,
    Language::En,
    Language::De,
    Language::Es,
    Language::Pt,
    Language::Sv,
];

impl LauncherLanguage {
    pub(super) fn render(&self, source: &str) -> String {
        if self.0 == Language::Pl {
            match source {
                "About" => return "O kliencie".into(),
                "Login" => return "Oteryn".into(),
                "Login Error" => return "Błąd logowania".into(),
                "Correct the connection settings to open Platform pages in the browser." => return "Nie udało się otworzyć strony. Sprawdź adres platformy w ustawieniach połączenia dostępnych w menu Pomoc.".into(),
                "Remember-device is off. Correct the connection settings to also forget this device on the Platform." => return "Wyłączono zapamiętywanie urządzenia. Sprawdź ustawienia połączenia, aby usunąć je także z platformy.".into(),
                _ if source.starts_with("Oteryn Game Client\nRelease: ") => return source
                    .replace("Oteryn Game Client", "Oteryn")
                    .replace("Release: ", "Wersja ")
                    .replace("Build: ", "Kompilacja ")
                    .replace("License: ", "Licencja ")
                    .replace("Project: ", "Projekt ")
                    .replace("Survey participation is optional. Responses are queued for delivery to the Oteryn game server only after review and consent.", "\nUdział w ankiecie jest dobrowolny. Odpowiedź trafi do kolejki wysyłki dopiero po jej sprawdzeniu i wyrażeniu zgody."),
                _ => {}
            }
        }
        if self.0 != Language::Pl {
            let index = ORDER
                .iter()
                .position(|&language| language == self.0)
                .unwrap_or(0);
            for row in LABELS {
                if source == row[0] {
                    return row[index].into();
                }
                if let Some((before, after)) = row[0].split_once("{}")
                    && let Some(value) = source
                        .strip_prefix(before)
                        .and_then(|s| s.strip_suffix(after))
                {
                    return row[index].replace("{}", value);
                }
            }
        }
        source.to_owned()
    }
}

#[derive(Component)]
pub(super) struct LanguageOption(pub(super) Language);

fn refresh_needed(selected: Res<LauncherLanguage>, changed: Query<(), Changed<Text>>) -> bool {
    selected.is_changed() || !changed.is_empty()
}

fn localize(
    root: Option<Res<LocaleRoot>>,
    parents: Query<&ChildOf>,
    selected: Res<LauncherLanguage>,
    mut texts: Query<(Entity, &mut Text, Option<&Localized>, Has<LanguageCaption>)>,
    mut commands: Commands,
) {
    for (entity, mut text, stored, caption) in &mut texts {
        if !selected.is_changed() && !text.is_changed() {
            continue;
        }
        if let Some(root) = root.as_ref()
            && !parents.iter_ancestors(entity).any(|parent| {
                parent == root.login
                    || parent == root.footer
                    || Some(parent) == root.alert
                    || (Some(parent) == root.picker && !root.names.contains(&text.0))
            })
        {
            continue;
        }
        if caption {
            if text.0 != selected.0.name() {
                text.0 = selected.0.name().into();
            }
            continue;
        }
        let source = stored
            .filter(|saved| text.0 == saved.rendered)
            .map_or(text.0.as_str(), |saved| saved.source.as_str());
        let next = selected.render(source);
        if next != text.0 {
            commands.entity(entity).insert(Localized {
                source: source.into(),
                rendered: next.clone(),
            });
            text.0 = next;
        }
    }
}

// Polish source, then English, German, Spanish, Portuguese and Swedish.
#[rustfmt::skip]
const LABELS: &[[&str;6]] = &[
    ["Filtry listy walki pomogą Ci znaleźć pobliskie stworzenia.", "Use the battle list filters to find nearby creatures.", "Mit den Filtern der Kampfliste findest du Kreaturen in der Nähe.", "Usa los filtros de combate para encontrar criaturas cercanas.", "Use os filtros de combate para encontrar criaturas próximas.", "Använd stridslistans filter för att hitta varelser i närheten."],
    ["W księdze zaklęć sprawdzisz wymagania każdego czaru.", "Check spell requirements in your spellbook.", "Die Voraussetzungen für jeden Zauber stehen im Zauberbuch.", "Consulta los requisitos en el libro de hechizos.", "Consulte os requisitos no livro de feitiços.", "Se kraven för varje besvärjelse i trollformelsboken."],
    ["Adres platformy", "Platform URL", "Plattform-URL", "URL de la plataforma", "URL da plataforma", "Plattformens adress"],
    ["Adres bramy gry", "Gateway URL", "Gateway-URL", "URL de la puerta de enlace", "URL do gateway", "Gateway-adress"],
    ["Identyfikator klienta OAuth", "OAuth client ID", "OAuth-Client-ID", "ID de cliente OAuth", "ID de cliente OAuth", "OAuth-klient-ID"],
    ["Świat (opcjonalnie)", "World (optional)", "Welt (optional)", "Mundo (opcional)", "Mundo (opcional)", "Värld (valfritt)"],
    ["UUIDv7 postaci (opcjonalnie)", "Character UUIDv7 (optional)", "Charakter-UUIDv7 (optional)", "UUIDv7 del personaje (opcional)", "UUIDv7 do personagem (opcional)", "Karaktärens UUIDv7 (valfritt)"],
    ["Ścieżka certyfikatu (PEM / DER)", "Certificate path (PEM / DER)", "Zertifikatspfad (PEM / DER)", "Ruta del certificado (PEM / DER)", "Caminho do certificado (PEM / DER)", "Certifikatsökväg (PEM / DER)"],
    ["Pomoc i konto", "Help & account", "Hilfe und Konto", "Ayuda y cuenta", "Ajuda e conta", "Hjälp och konto"],
    ["Aktualności", "News", "Neuigkeiten", "Noticias", "Notícias", "Nyheter"],
    ["O kliencie", "About the client", "Über den Client", "Acerca del cliente", "Sobre o cliente", "Om klienten"],
    ["Ankieta", "Survey", "Umfrage", "Encuesta", "Pesquisa", "Enkät"],
    ["Pomoc techniczna", "Support", "Technischer Support", "Soporte técnico", "Suporte técnico", "Teknisk support"],
    ["Polityka plików cookie", "Cookie policy", "Cookie-Richtlinie", "Política de cookies", "Política de cookies", "Cookiepolicy"],
    ["Wyloguj urządzenie", "Sign out device", "Gerät abmelden", "Desconectar dispositivo", "Sair neste dispositivo", "Logga ut enheten"],
    ["Utwórz konto", "Create account", "Konto erstellen", "Crear cuenta", "Criar conta", "Skapa konto"],
    ["Ustawienia połączenia", "Connection settings", "Verbindungseinstellungen", "Ajustes de conexión", "Configurações de conexão", "Anslutningsinställningar"],
    ["Wróć", "Back", "Zurück", "Volver", "Voltar", "Tillbaka"],
    ["Wylogować urządzenie?", "Sign out this device?", "Dieses Gerät abmelden?", "¿Desconectar este dispositivo?", "Sair neste dispositivo?", "Logga ut enheten?"],
    ["Przy następnym logowaniu trzeba będzie ponownie potwierdzić konto.", "You’ll need to confirm your account again the next time you sign in.", "Bei der nächsten Anmeldung musst du dein Konto erneut bestätigen.", "La próxima vez que inicies sesión tendrás que confirmar tu cuenta de nuevo.", "Você precisará confirmar a conta novamente no próximo acesso.", "Nästa gång du loggar in behöver du bekräfta ditt konto igen."],
    ["Wyloguj", "Sign out", "Abmelden", "Salir", "Sair", "Logga ut"],
    ["Anuluj", "Cancel", "Abbrechen", "Cancelar", "Cancelar", "Avbryt"],
    ["OSTATNIA POSTAĆ", "LAST CHARACTER", "LETZTER CHARAKTER", "ÚLTIMO PERSONAJE", "ÚLTIMO PERSONAGEM", "SENASTE KARAKTÄR"],
    ["Witaj ponownie", "Welcome back", "Willkommen zurück", "Te damos la bienvenida", "Boas-vindas de volta", "Välkommen tillbaka"],
    ["Kontynuuj grę", "Continue", "Weiterspielen", "Continuar", "Continuar", "Fortsätt"],
    ["Zmień świat lub postać", "Change world or character", "Welt oder Charakter ändern", "Cambiar mundo o personaje", "Mudar mundo ou personagem", "Byt värld eller karaktär"],
    ["Kanał automatyczny", "Automatic channel", "Automatischer Kanal", "Canal automático", "Canal automático", "Automatisk kanal"],
    ["Wybierz świat i kanał, a następnie postać.", "Choose a world and channel, then a character.", "Wähle Welt, Kanal und dann einen Charakter.", "Elige mundo, canal y personaje.", "Escolha o mundo, o canal e o personagem.", "Välj värld, kanal och sedan karaktär."],
    ["Zatwierdź wybór", "Confirm choice", "Bestätigen", "Confirmar", "Confirmar", "Bekräfta"],
    ["Wybierz świat i kanał", "Choose a world and channel", "Welt und Kanal wählen", "Elige mundo y canal", "Escolha o mundo e o canal", "Välj värld och kanal"],
    ["Dane przykładowe", "Sample data", "Beispieldaten", "Datos de ejemplo", "Dados de exemplo", "Exempeldata"],
    ["ŚWIATY", "WORLDS", "WELTEN", "MUNDOS", "MUNDOS", "VÄRLDAR"],
    ["ŚWIAT", "WORLD", "WELT", "MUNDO", "MUNDO", "VÄRLD"],
    ["KANAŁ", "CHANNEL", "KANAL", "CANAL", "CANAL", "KANAL"],
    ["KANAŁY", "CHANNELS", "KANÄLE", "CANALES", "CANAIS", "KANALER"],
    ["KANAŁY ŚWIATA {}", "{} CHANNELS", "KANÄLE IN {}", "CANALES DE {}", "CANAIS DE {}", "KANALER I {}"],
    ["Postacie na świecie: {}", "Characters: {}", "Charaktere: {}", "Personajes: {}", "Personagens: {}", "Karaktärer: {}"],
    ["Kanał", "Channel", "Kanal", "Canal", "Canal", "Kanal"],
    ["Tryb", "Mode", "Modus", "Modo", "Modo", "Läge"],
    ["Obłożenie", "Population", "Belegung", "Ocupación", "Ocupação", "Beläggning"],
    ["Automatyczny", "Automatic", "Automatisch", "Automático", "Automático", "Automatisk"],
    ["Dobór przez serwer", "Server choice", "Serverauswahl", "Elige el servidor", "Escolha pelo servidor", "Servern väljer"],
    ["Opcjonalne PvP", "Optional PvP", "Optionales PvP", "PvP opcional", "PvP opcional", "Valfri PvP"],
    ["Otwarte PvP", "Open PvP", "Offenes PvP", "PvP abierto", "PvP aberto", "Öppen PvP"],
    ["Wolny", "Open", "Frei", "Libre", "Livre", "Ledig"],
    ["Pełny", "Full", "Voll", "Lleno", "Cheio", "Full"],
    ["Niedostępny", "Offline", "Offline", "Sin conexión", "Offline", "Offline"],
    ["Brak danych", "No data", "Keine Daten", "Sin datos", "Sem dados", "Inga data"],
    ["Wstecz", "Back", "Zurück", "Volver", "Voltar", "Tillbaka"],
    ["Wybierz postać", "Select character", "Charakter wählen", "Elegir personaje", "Escolher personagem", "Välj karaktär"],
    ["TWOJE POSTACIE", "YOUR CHARACTERS", "DEINE CHARAKTERE", "TUS PERSONAJES", "SEUS PERSONAGENS", "DINA KARAKTÄRER"],
    ["Wróć do światów", "Worlds", "Welten", "Mundos", "Mundos", "Världar"],
    ["Zmień kanał", "Channel", "Kanal", "Canal", "Canal", "Kanal"],
    ["Odśwież", "Refresh", "Aktualisieren", "Actualizar", "Atualizar", "Uppdatera"],
    ["Nowa postać", "New character", "Neu", "Crear", "Criar", "Ny karaktär"],
    ["Utwórz postać", "Create character", "Erstellen", "Crear personaje", "Criar personagem", "Skapa karaktär"],
    ["Zarządzaj kontem", "Manage account", "Konto verwalten", "Gestionar cuenta", "Gerir conta", "Hantera konto"],
    ["Więcej opcji", "More options", "Mehr Optionen", "Más opciones", "Mais opções", "Fler alternativ"],
    ["Mniej opcji", "Fewer options", "Weniger Optionen", "Menos opciones", "Menos opções", "Färre alternativ"],
    ["Więcej", "More", "Mehr", "Más", "Mais", "Mer"],
    ["Mniej", "Less", "Weniger", "Menos", "Menos", "Mindre"],
    ["Pokaż emblematy", "Show emblems", "Wappen zeigen", "Ver emblemas", "Mostrar emblemas", "Visa emblem"],
    ["Wracaj do gry po śmierci", "Return to the game after death", "Nach dem Tod weiterspielen", "Volver al juego al morir", "Voltar ao jogo ao morrer", "Återvänd till spelet efter döden"],
    ["Trening offline", "Offline training", "Offline-Training", "Entrenar", "Treinar", "Offlineträning"],
    ["Zaznacz trening", "Select training", "Auswählen", "Seleccionar", "Selecionar", "Välj träning"],
    ["Odznacz trening", "Deselect", "Abwählen", "Desmarcar", "Desmarcar", "Avmarkera"],
    ["Trenuj wybrane ({})", "Train selected ({})", "Trainieren ({})", "Entrenar ({})", "Treinar ({})", "Träna ({})"],
    ["Makieta launchera", "Launcher mockup", "Launcher-Entwurf", "Maqueta del lanzador", "Maquete do inicializador", "Startprogram – prototyp"],
    ["Kompaktowe okno", "Compact window", "Kompaktes Fenster", "Ventana compacta", "Janela compacta", "Kompakt fönster"],
    ["Przeciągnij górny pasek, aby przesunąć okno. Przeciągnij prawy dolny róg, aby zmienić rozmiar.", "Drag the top bar to move the window or the bottom right corner to resize it.", "Ziehe die Titelleiste zum Verschieben oder die rechte untere Ecke zum Ändern der Größe.", "Arrastra la barra superior para mover la ventana o la esquina inferior derecha para cambiar su tamaño.", "Arraste a barra superior para mover a janela ou o canto inferior direito para redimensionar.", "Dra i namnlisten för att flytta fönstret eller i nedre högra hörnet för att ändra storlek."],
    ["Wybór świata i postaci", "World and character selection", "Welt- und Charakterauswahl", "Selección de mundo y personaje", "Seleção de mundo e personagem", "Val av värld och karaktär"],
    ["Podgląd prowadzi przez świat, kanał i postać do gry.", "Preview a world, select a channel and a character, then enter the game.", "Die Vorschau führt durch die Welt-, Kanal- und Charakterauswahl ins Spiel.", "La vista previa te guía por la selección de mundo, canal y personaje hasta el juego.", "A prévia guia você pela seleção de mundo, canal e personagem até o jogo.", "I förhandsvisningen väljer du värld, kanal och karaktär och går sedan in i spelet."],
    ["Opóźnienie połączenia", "Connection latency", "Verbindungslatenz", "Latencia de conexión", "Latência da conexão", "Anslutningslatens"],
    ["Przełącznik języka", "Language selector", "Sprachauswahl", "Selector de idioma", "Seletor de idioma", "Språkväljare"],
    ["Język", "Language", "Sprache", "Idioma", "Idioma", "Språk"],
    ["Zamknij", "Close", "Schließen", "Cerrar", "Fechar", "Stäng"],
    ["Brak pomiaru", "Not measured", "Nicht gemessen", "Sin medición", "Sem medição", "Ej uppmätt"],
    ["Serwer logowania", "Login server", "Anmeldeserver", "Servidor de acceso", "Servidor de login", "Inloggningsserver"],
    ["Historia zmian", "Changelog", "Änderungen", "Historial de cambios", "Histórico de alterações", "Ändringslogg"],
    ["Konto", "Account", "Konto", "Cuenta", "Conta", "Konto"],
    ["Świat i kanał", "World and channel", "Welt und Kanal", "Mundo y canal", "Mundo e canal", "Värld och kanal"],
    ["Postać", "Character", "Charakter", "Personaje", "Personagem", "Karaktär"],
    ["Gra", "Game", "Spiel", "Juego", "Jogo", "Spel"],
    ["Wejdź do gry", "Enter the game", "Spiel betreten", "Entrar al juego", "Entrar no jogo", "Gå in i spelet"],
    ["Ustawienia", "Settings", "Einstellungen", "Ajustes", "Configurações", "Inställningar"],
    ["Pomoc", "Help", "Hilfe", "Ayuda", "Ajuda", "Hjälp"],
    ["Uruchom klienta, by zalogować się przez Oteryn i wybrać świat swojej postaci.", "Launch the client to sign in with Oteryn and choose your character’s world.", "Starte den Client, melde dich mit Oteryn an und wähle die Welt deines Charakters.", "Abre el cliente para iniciar sesión con Oteryn y elegir el mundo de tu personaje.", "Abra o cliente para entrar com a conta Oteryn e escolher o mundo do seu personagem.", "Starta klienten, logga in med Oteryn och välj din karaktärs värld."],
    ["Zaloguj się", "Sign in", "Anmelden", "Iniciar sesión", "Entrar", "Logga in"],
    ["Poznaj światy Oteryn", "Explore Oteryn worlds", "Welten entdecken", "Explora Oteryn", "Explorar Oteryn", "Utforska Oteryn"],
    ["Potwierdź logowanie w przeglądarce, a następnie wybierz świat i postać.", "Confirm sign-in in your browser, then choose a world and character.", "Bestätige die Anmeldung im Browser und wähle Welt und Charakter.", "Confirma el acceso en tu navegador y elige mundo y personaje.", "Confirme o acesso no navegador e selecione o mundo e o personagem.", "Bekräfta i webbläsaren och välj värld och karaktär."],
    ["Uruchom grę", "Launch game", "Spiel starten", "Iniciar juego", "Iniciar jogo", "Starta spelet"],
    ["Podgląd światów i postaci", "Preview worlds and characters", "Welten und Charaktere ansehen", "Ver mundos y personajes", "Ver mundos e personagens", "Visa världar och karaktärer"],
    ["Most na szlaku", "The bridge on the trail", "Die Brücke am Weg", "El puente del sendero", "A ponte na trilha", "Bron längs stigen"],
    ["Brama miasta", "The city gate", "Das Stadttor", "La puerta de la ciudad", "O portão da cidade", "Stadsporten"],
    ["Zmień ilustrację świata", "Change scene", "Szene wechseln", "Cambiar escena", "Mudar cena", "Byt scen"],
    ["KONTO OTERYN", "OTERYN ACCOUNT", "OTERYN-KONTO", "CUENTA DE OTERYN", "CONTA OTERYN", "OTERYN-KONTO"],
    ["Uruchom klienta, aby zalogować się i wybrać świat, kanał oraz postać.", "Launch the client to sign in and choose your world, channel and character.", "Starte den Client, melde dich an und wähle Welt, Kanal und Charakter.", "Abre el cliente para iniciar sesión y elegir mundo, canal y personaje.", "Abra o cliente para entrar e escolher mundo, canal e personagem.", "Starta klienten, logga in och välj värld, kanal och karaktär."],
    ["Jak wejść do gry", "How to start playing", "So startest du das Spiel", "Cómo entrar al juego", "Como entrar no jogo", "Så börjar du spela"],
    ["Uruchom grę i potwierdź konto w przeglądarce. Po zalogowaniu wybierz świat, kanał i postać.", "Launch the game and confirm your account in your browser. Then choose a world, channel and character.", "Starte das Spiel und bestätige dein Konto im Browser. Wähle dann Welt, Kanal und Charakter.", "Inicia el juego y confirma tu cuenta en el navegador. Luego elige mundo, canal y personaje.", "Inicie o jogo e confirme a conta no navegador. Depois escolha mundo, canal e personagem.", "Starta spelet och bekräfta ditt konto i webbläsaren. Välj sedan värld, kanal och karaktär."],
    ["Wersja klienta: {}", "Client version: {}", "Clientversion: {}", "Versión del cliente: {}", "Versão do cliente: {}", "Klientversion: {}"],
    ["Nie znaleziono klienta w wersji {}. Napraw instalację i spróbuj ponownie.", "Client version {} was not found. Repair the installation and try again.", "Clientversion {} wurde nicht gefunden. Repariere die Installation und versuche es erneut.", "No se encontró la versión {} del cliente. Repara la instalación e inténtalo de nuevo.", "Não foi encontrada a versão {} do cliente. Repare a instalação e tente novamente.", "Klientversion {} saknas. Reparera installationen och försök igen."],
    ["Nie można odczytać bieżącej wersji klienta: {}", "Could not read the current client version: {}", "Die aktuelle Clientversion konnte nicht gelesen werden: {}", "No se pudo leer la versión actual del cliente: {}", "Não foi possível ler a versão atual do cliente: {}", "Kunde inte läsa aktuell klientversion: {}"],
    ["Nie można uruchomić klienta: {}", "Could not launch the client: {}", "Client konnte nicht gestartet werden: {}", "No se pudo iniciar el cliente: {}", "Não foi possível iniciar o cliente: {}", "Kunde inte starta klienten: {}"],
    ["Klient zakończył pracę ({}).", "The client exited ({}).", "Der Client wurde beendet ({}).", "El cliente se cerró ({}).", "O cliente foi encerrado ({}).", "Klienten avslutades ({})."],
    ["Brakuje pliku current.txt. Napraw instalację i spróbuj ponownie.", "The current.txt file is missing. Repair the installation and try again.", "Die Datei current.txt fehlt. Repariere die Installation und versuche es erneut.", "Falta el archivo current.txt. Repara la instalación e inténtalo de nuevo.", "O arquivo current.txt está ausente. Repare a instalação e tente novamente.", "Filen current.txt saknas. Reparera installationen och försök igen."],
    ["Plik current.txt zawiera nieprawidłową wersję. Napraw instalację i spróbuj ponownie.", "The current.txt file contains an invalid version. Repair the installation and try again.", "Die Datei current.txt enthält eine ungültige Version. Repariere die Installation und versuche es erneut.", "El archivo current.txt contiene una versión no válida. Repara la instalación e inténtalo de nuevo.", "O arquivo current.txt contém uma versão inválida. Repare a instalação e tente novamente.", "Filen current.txt innehåller en ogiltig version. Reparera installationen och försök igen."],
    ["Instalator nadal pracuje. Spróbuj ponownie po zakończeniu instalacji.", "The installer is still running. Try again when installation is complete.", "Die Installation läuft noch. Versuche es danach erneut.", "La instalación sigue en curso. Inténtalo de nuevo cuando termine.", "A instalação ainda está em andamento. Tente novamente quando terminar.", "Installationen pågår. Försök igen när den är klar."],
    ["Uruchamianie klienta…", "Launching client…", "Client wird gestartet…", "Iniciando cliente…", "Iniciando cliente…", "Startar klienten…"],
    ["Minimalizuj", "Minimize", "Minimieren", "Minimizar", "Minimizar", "Minimera"],
    ["Maksymalizuj lub przywróć", "Maximize or restore", "Maximieren oder wiederherstellen", "Maximizar o restaurar", "Maximizar ou restaurar", "Maximera eller återställ"],
    ["Launcher Oteryn", "Oteryn launcher", "Oteryn-Launcher", "Lanzador de Oteryn", "Inicializador Oteryn", "Oteryns startprogram"],
    ["Po zalogowaniu wybierz świat, kanał i postać.", "After signing in, choose your world, channel and character.", "Wähle nach der Anmeldung deine Welt, deinen Kanal und deinen Charakter.", "Después de iniciar sesión, elige mundo, canal y personaje.", "Depois de entrar, escolha seu mundo, canal e personagem.", "Välj värld, kanal och karaktär när du har loggat in."],
    ["Muzyka na ekranie startowym", "Title music", "Titelmusik", "Música de inicio", "Música inicial", "Titelmusik"],
    ["Muzykę można wyciszyć przyciskiem na dolnym pasku.", "Mute the music using the button on the bottom bar.", "Mit der Schaltfläche in der unteren Leiste kannst du die Musik stummschalten.", "Silencia la música con el botón de la barra inferior.", "Silencie a música com o botão na barra inferior.", "Stäng av musiken med knappen i det nedre fältet."],
    ["Pomiar opóźnienia", "Latency measurement", "Latenzmessung", "Medición de latencia", "Medição de latência", "Latensmätning"],
    ["Pasek pokazuje czas połączenia TCP z serwerem logowania.", "The bar shows the time to establish a TCP connection to the login server.", "Die Leiste zeigt, wie lange der TCP-Verbindungsaufbau zum Anmeldeserver dauert.", "La barra muestra cuánto tarda en establecerse una conexión TCP con el servidor de acceso.", "A barra mostra o tempo para estabelecer uma conexão TCP com o servidor de login.", "Fältet visar hur lång tid det tar att upprätta en TCP-anslutning till inloggningsservern."],
    ["Dźwięk niedostępny", "Audio unavailable", "Audio nicht verfügbar", "Audio no disponible", "Áudio indisponível", "Ljudet är inte tillgängligt"],
    ["Włącz muzykę", "Unmute music", "Musik einschalten", "Activar música", "Ativar música", "Slå på musik"],
    ["Wycisz muzykę", "Mute music", "Musik stummschalten", "Silenciar música", "Silenciar música", "Stäng av musik"],
    ["Stan", "Status", "Status", "Estado", "Estado", "Status"],
    ["Profesja", "Vocation", "Berufung", "Vocación", "Vocação", "Yrke"],
    ["Poziom", "Level", "Stufe", "Nivel", "Nível", "Nivå"],
    ["Świat", "World", "Welt", "Mundo", "Mundo", "Värld"],
    ["Poz. {}", "Level {}", "Stufe {}", "Nivel {}", "Nível {}", "Nivå {}"],
    ["Bez profesji", "No vocation", "Keine Berufung", "Sin vocación", "Sem vocação", "Inget yrke"],
    ["Rycerz", "Knight", "Ritter", "Caballero", "Cavaleiro", "Riddare"],
    ["Mnich", "Monk", "Mönch", "Monje", "Monge", "Munk"],
    ["Paladyn", "Paladin", "Paladin", "Paladín", "Paladino", "Paladin"],
    ["Czarodziej", "Sorcerer", "Zauberer", "Hechicero", "Feiticeiro", "Trollkarl"],
    ["Niedostępna", "Unavailable", "Nicht verfügbar", "No disponible", "Indisponível", "Inte tillgänglig"],
    ["Trening", "Training", "Training", "Entrenamiento", "Treino", "Träning"],
    ["Brak postaci w tym świecie.", "No characters in this world.", "Keine Charaktere auf dieser Welt.", "No hay personajes en este mundo.", "Nenhum personagem neste mundo.", "Inga karaktärer i den här världen."],
    ["Brak dostępnych światów dla postaci na tym koncie.", "No world is available for the characters of this account.", "Für die Charaktere dieses Kontos ist keine Welt verfügbar.", "No hay mundos disponibles para los personajes de esta cuenta.", "Nenhum mundo disponível para os personagens desta conta.", "Ingen värld är tillgänglig för karaktärerna på det här kontot."],
    ["Wybrany kanał jest niedostępny", "The chosen channel is unavailable", "Der gewählte Kanal ist nicht verfügbar", "El canal elegido no está disponible", "O canal escolhido está indisponível", "Den valda kanalen är inte tillgänglig"],
    ["Obłożenie: brak danych", "Population: no data", "Belegung: keine Daten", "Ocupación: sin datos", "Ocupação: sem dados", "Beläggning: inga data"],
    ["Obłożenie: {}", "Population: {}", "Belegung: {}", "Ocupación: {}", "Ocupação: {}", "Beläggning: {}"],
];

#[cfg(test)]
mod tests {
    use super::*;
    /// The list of characters reads in the chosen language, its columns and its rows alike.
    #[test]
    fn the_character_list_has_no_polish_word_in_another_language() {
        let read = |language, text| LauncherLanguage(language).render(text);
        for (polish, english) in [
            ("Stan", "Status"),
            ("Profesja", "Vocation"),
            ("Świat", "World"),
            ("Poz. 42", "Level 42"),
            ("Czarodziej", "Sorcerer"),
            ("Niedostępna", "Unavailable"),
            (
                "Brak postaci w tym świecie.",
                "No characters in this world.",
            ),
            ("Obłożenie: brak danych", "Population: no data"),
            ("Obłożenie: 7 / 90", "Population: 7 / 90"),
        ] {
            assert_eq!(read(Language::En, polish), english);
            assert_eq!(read(Language::Pl, polish), polish);
            for language in [Language::De, Language::Es, Language::Pt, Language::Sv] {
                assert_ne!(read(language, polish), polish);
            }
        }
    }
    #[test]
    fn language_changes_keep_live_status_values_and_restore_originals() {
        let mut app = App::new();
        app.insert_resource(LauncherLanguage(Language::En))
            .add_systems(Update, localize.run_if(refresh_needed));
        let entity = app.world_mut().spawn(Text::new("Wersja klienta: 1.0")).id();
        app.update();
        assert_eq!(
            app.world()
                .entity(entity)
                .get::<Text>()
                .map(|t| t.0.as_str()),
            Some("Client version: 1.0")
        );
        app.world_mut()
            .entity_mut(entity)
            .insert(Text::new("Wersja klienta: 1.1"));
        app.update();
        app.update();
        for (locale, expected) in [
            (Language::De, "Clientversion: 1.1"),
            (Language::Pl, "Wersja klienta: 1.1"),
            (Language::En, "Client version: 1.1"),
        ] {
            app.world_mut().resource_mut::<LauncherLanguage>().0 = locale;
            app.update();
            assert_eq!(
                app.world()
                    .entity(entity)
                    .get::<Text>()
                    .map(|t| t.0.as_str()),
                Some(expected)
            );
        }
    }
    #[test]
    fn the_checkbox_to_return_after_a_death_speaks_the_language_of_the_launcher() {
        let mut app = App::new();
        app.insert_resource(LauncherLanguage(Language::En))
            .add_systems(Update, localize.run_if(refresh_needed));
        let label = Text::new("Wracaj do gry po śmierci");
        let entity = app.world_mut().spawn(label).id();
        app.update();
        let shown = app.world().get::<Text>(entity).map(|text| text.0.as_str());
        assert_eq!(shown, Some("Return to the game after death"));
    }
    #[test]
    fn entry_scope_round_trips_without_translating_names_or_chat() {
        let mut app = App::new();
        let login = app.world_mut().spawn_empty().id();
        let picker = app.world_mut().spawn_empty().id();
        let footer = app.world_mut().spawn_empty().id();
        let alert = app.world_mut().spawn_empty().id();
        let title = app
            .world_mut()
            .spawn((Text::new("Pomoc i konto"), ChildOf(login)))
            .id();
        let welcome = app
            .world_mut()
            .spawn((Text::new("Witaj ponownie"), ChildOf(picker)))
            .id();
        let caption = app
            .world_mut()
            .spawn((Text::new("Polski"), LanguageCaption, ChildOf(footer)))
            .id();
        let confirm = app
            .world_mut()
            .spawn((Text::new("Wyloguj"), ChildOf(alert)))
            .id();
        let character = app
            .world_mut()
            .spawn((Text::new("Konto"), ChildOf(picker)))
            .id();
        let chat = app.world_mut().spawn(Text::new("Witaj ponownie")).id();
        app.insert_resource(LocaleRoot {
            login,
            footer,
            picker: Some(picker),
            alert: Some(alert),
            names: ["Konto".to_owned()].into(),
        })
        .insert_resource(LauncherLanguage(Language::Pl))
        .add_systems(Update, localize.run_if(refresh_needed));
        for (locale, expected) in [
            (
                Language::En,
                ["Help & account", "Welcome back", "English", "Sign out"],
            ),
            (
                Language::Pl,
                ["Pomoc i konto", "Witaj ponownie", "Polski", "Wyloguj"],
            ),
        ] {
            app.world_mut().resource_mut::<LauncherLanguage>().0 = locale;
            app.update();
            app.update();
            let text = |entity| app.world().get::<Text>(entity).map(|t| t.0.as_str());
            for (id, value) in [title, welcome, caption, confirm].into_iter().zip(expected) {
                assert_eq!(text(id), Some(value));
            }
            assert_eq!(text(character), Some("Konto"));
            assert_eq!(text(chat), Some("Witaj ponownie"));
        }
    }
}
