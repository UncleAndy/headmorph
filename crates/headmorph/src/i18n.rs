//! User-interface translations and language selection.

use serde::{Deserialize, Serialize};

/// Languages supported by the tray and settings window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    #[default]
    Russian,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "sr_latn")]
    SerbianLatin,
    #[serde(rename = "it")]
    Italian,
}

impl Language {
    /// All selectable languages, in the order shown in the settings window.
    pub const ALL: [Language; 7] = [
        Language::English,
        Language::Russian,
        Language::German,
        Language::French,
        Language::Spanish,
        Language::SerbianLatin,
        Language::Italian,
    ];

    /// Stable value stored in `config.toml`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
            Self::German => "de",
            Self::French => "fr",
            Self::Spanish => "es",
            Self::SerbianLatin => "sr_latn",
            Self::Italian => "it",
        }
    }

    /// Language name written in the language itself.
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
            Self::German => "Deutsch",
            Self::French => "Français",
            Self::Spanish => "Español",
            Self::SerbianLatin => "Srpski (latinica)",
            Self::Italian => "Italiano",
        }
    }

    /// Index in [`Language::ALL`].
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&item| item == self).unwrap_or(0)
    }
}

/// All user-facing strings for one language. Templates use `{name}` placeholders
/// substituted with [`fill`].
#[derive(Debug, Clone, Copy)]
pub struct UiText {
    pub tray_status_idle: &'static str,
    pub tray_status_running: &'static str,
    pub tray_status_error: &'static str,
    pub tooltip_idle: &'static str,
    pub tooltip_running: &'static str,
    pub tooltip_error: &'static str,
    pub start: &'static str,
    pub stop: &'static str,
    pub settings_menu: &'static str,
    pub quit: &'static str,
    pub window_title: &'static str,
    pub settings_status_idle: &'static str,
    pub settings_status_running: &'static str,
    pub settings_status_error: &'static str,
    pub language_label: &'static str,
    pub output_label: &'static str,
    pub volume_label: &'static str,
    pub taps_label: &'static str,
    pub taps_hint: &'static str,
    pub taps_default_suffix: &'static str,
    pub source_section: &'static str,
    pub target_section: &'static str,
    pub source_placeholder: &'static str,
    pub target_placeholder: &'static str,
    pub picker_toggle_tooltip: &'static str,
    pub current_none: &'static str,
    pub current_prefix: &'static str,
    pub notify_open_settings: &'static str,
    pub notify_same_model: &'static str,
    pub notify_load_model: &'static str,
    pub notify_save_settings: &'static str,
    pub notify_start_bypass: &'static str,
    pub notify_start: &'static str,
    pub notify_resume: &'static str,
    pub output_reconnected: &'static str,
}

/// Returns the strings for `language`.
pub fn tr(language: Language) -> &'static UiText {
    match language {
        Language::English => &EN,
        Language::Russian => &RU,
        Language::German => &DE,
        Language::French => &FR,
        Language::Spanish => &ES,
        Language::SerbianLatin => &SR,
        Language::Italian => &IT,
    }
}

/// Substitutes `{name}` placeholders in a UI template.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut result = template.to_string();
    for (name, value) in args {
        result = result.replace(&format!("{{{name}}}"), value);
    }
    result
}

const EN: UiText = UiText {
    tray_status_idle: "Status: correction stopped (audio bypassed)",
    tray_status_running: "Status: correction running",
    tray_status_error: "Error: {message}",
    tooltip_idle: "HeadMorph: correction stopped (audio bypassed)",
    tooltip_running: "HeadMorph: correction running",
    tooltip_error: "HeadMorph: error — {message}",
    start: "Start",
    stop: "Stop",
    settings_menu: "Settings…",
    quit: "Quit",
    window_title: "HeadMorph — Settings",
    settings_status_idle: "Correction stopped (audio bypassed)",
    settings_status_running: "Correction running",
    settings_status_error: "Error: {message}",
    language_label: "Interface language",
    output_label: "Output",
    volume_label: "Output volume",
    taps_label: "FIR length (taps)",
    taps_hint: "2048 is the default; 4096/8192 are more accurate at low frequencies but cost more CPU. Filter latency stays the same.",
    taps_default_suffix: " (default)",
    source_section: "Headphones (the model you own)",
    target_section: "Target sound (what we match)",
    source_placeholder: "Search headphone model…",
    target_placeholder: "Search target model…",
    picker_toggle_tooltip: "Show or hide the model list",
    current_none: "Current: none selected",
    current_prefix: "Current: {model}",
    notify_open_settings: "Failed to open settings: {error}",
    notify_same_model: "Cannot set the same model in both fields: '{model}'",
    notify_load_model: "Failed to load model '{model}': {error}",
    notify_save_settings: "Failed to save settings: {error}",
    notify_start_bypass: "Failed to start bypass audio: {reason}",
    notify_start: "Failed to start: {reason}",
    notify_resume: "Failed to resume audio: {reason}",
    output_reconnected: "Physical output is available again — playback resumed.",
};

const RU: UiText = UiText {
    tray_status_idle: "Состояние: коррекция остановлена (звук без обработки)",
    tray_status_running: "Состояние: коррекция работает",
    tray_status_error: "Ошибка: {message}",
    tooltip_idle: "HeadMorph: коррекция остановлена (звук без обработки)",
    tooltip_running: "HeadMorph: коррекция работает",
    tooltip_error: "HeadMorph: ошибка — {message}",
    start: "Запустить",
    stop: "Остановить",
    settings_menu: "Настройки…",
    quit: "Выход из приложения",
    window_title: "HeadMorph — настройки",
    settings_status_idle: "Коррекция остановлена (звук без обработки)",
    settings_status_running: "Коррекция работает",
    settings_status_error: "Ошибка: {message}",
    language_label: "Язык интерфейса",
    output_label: "Выход",
    volume_label: "Громкость выхода",
    taps_label: "Длина FIR (отсчётов)",
    taps_hint: "2048 — по умолчанию; 4096/8192 точнее на НЧ, но дороже для CPU. Задержка фильтра не меняется.",
    taps_default_suffix: " (по умолчанию)",
    source_section: "Наушники (модель, которая у вас)",
    target_section: "Целевой звук (к чему приводим)",
    source_placeholder: "Поиск модели наушников…",
    target_placeholder: "Поиск целевой модели…",
    picker_toggle_tooltip: "Показать или скрыть список моделей",
    current_none: "Сейчас: не выбрана",
    current_prefix: "Сейчас: {model}",
    notify_open_settings: "Не удалось открыть настройки: {error}",
    notify_same_model: "Нельзя установить одну и ту же модель в оба поля: '{model}'",
    notify_load_model: "Не удалось загрузить модель '{model}': {error}",
    notify_save_settings: "Не удалось сохранить настройки: {error}",
    notify_start_bypass: "Не удалось запустить звук без коррекции: {reason}",
    notify_start: "Не удалось запустить: {reason}",
    notify_resume: "Не удалось возобновить звук: {reason}",
    output_reconnected: "Физический выход снова доступен — звук восстановлен.",
};

const DE: UiText = UiText {
    tray_status_idle: "Status: Korrektur gestoppt (Audio ohne Bearbeitung)",
    tray_status_running: "Status: Korrektur läuft",
    tray_status_error: "Fehler: {message}",
    tooltip_idle: "HeadMorph: Korrektur gestoppt (Audio ohne Bearbeitung)",
    tooltip_running: "HeadMorph: Korrektur läuft",
    tooltip_error: "HeadMorph: Fehler — {message}",
    start: "Starten",
    stop: "Stoppen",
    settings_menu: "Einstellungen…",
    quit: "Beenden",
    window_title: "HeadMorph — Einstellungen",
    settings_status_idle: "Korrektur gestoppt (Audio ohne Bearbeitung)",
    settings_status_running: "Korrektur läuft",
    settings_status_error: "Fehler: {message}",
    language_label: "Sprache der Oberfläche",
    output_label: "Ausgang",
    volume_label: "Ausgangslautstärke",
    taps_label: "FIR-Länge (Taps)",
    taps_hint: "2048 ist Standard; 4096/8192 sind bei tiefen Frequenzen genauer, kosten aber mehr CPU. Die Filterlatenz bleibt gleich.",
    taps_default_suffix: " (Standard)",
    source_section: "Kopfhörer (Ihr Modell)",
    target_section: "Zielklang (woran angeglichen wird)",
    source_placeholder: "Kopfhörermodell suchen…",
    target_placeholder: "Zielmodell suchen…",
    picker_toggle_tooltip: "Modellliste ein- oder ausblenden",
    current_none: "Aktuell: nicht ausgewählt",
    current_prefix: "Aktuell: {model}",
    notify_open_settings: "Einstellungen konnten nicht geöffnet werden: {error}",
    notify_same_model: "Dasselbe Modell kann nicht in beiden Feldern gesetzt werden: '{model}'",
    notify_load_model: "Modell '{model}' konnte nicht geladen werden: {error}",
    notify_save_settings: "Einstellungen konnten nicht gespeichert werden: {error}",
    notify_start_bypass: "Audio ohne Korrektur konnte nicht gestartet werden: {reason}",
    notify_start: "Start fehlgeschlagen: {reason}",
    notify_resume: "Audio konnte nicht fortgesetzt werden: {reason}",
    output_reconnected: "Physischer Ausgang wieder verfügbar — Wiedergabe fortgesetzt.",
};

const FR: UiText = UiText {
    tray_status_idle: "État : correction arrêtée (audio sans traitement)",
    tray_status_running: "État : correction active",
    tray_status_error: "Erreur : {message}",
    tooltip_idle: "HeadMorph : correction arrêtée (audio sans traitement)",
    tooltip_running: "HeadMorph : correction active",
    tooltip_error: "HeadMorph : erreur — {message}",
    start: "Démarrer",
    stop: "Arrêter",
    settings_menu: "Paramètres…",
    quit: "Quitter",
    window_title: "HeadMorph — Paramètres",
    settings_status_idle: "Correction arrêtée (audio sans traitement)",
    settings_status_running: "Correction active",
    settings_status_error: "Erreur : {message}",
    language_label: "Langue de l'interface",
    output_label: "Sortie",
    volume_label: "Volume de sortie",
    taps_label: "Longueur FIR (taps)",
    taps_hint: "2048 par défaut ; 4096/8192 plus précis dans les basses fréquences mais plus gourmands en CPU. La latence du filtre reste inchangée.",
    taps_default_suffix: " (par défaut)",
    source_section: "Casque (votre modèle)",
    target_section: "Son cible (référence visée)",
    source_placeholder: "Rechercher un casque…",
    target_placeholder: "Rechercher le modèle cible…",
    picker_toggle_tooltip: "Afficher ou masquer la liste des modèles",
    current_none: "Actuel : aucune sélection",
    current_prefix: "Actuel : {model}",
    notify_open_settings: "Impossible d'ouvrir les paramètres : {error}",
    notify_same_model: "Impossible de définir le même modèle dans les deux champs : '{model}'",
    notify_load_model: "Impossible de charger le modèle '{model}' : {error}",
    notify_save_settings: "Impossible d'enregistrer les paramètres : {error}",
    notify_start_bypass: "Impossible de démarrer l'audio en bypass : {reason}",
    notify_start: "Impossible de démarrer : {reason}",
    notify_resume: "Impossible de reprendre l'audio : {reason}",
    output_reconnected: "La sortie physique est de nouveau disponible — lecture reprise.",
};

const ES: UiText = UiText {
    tray_status_idle: "Estado: corrección detenida (audio sin procesar)",
    tray_status_running: "Estado: corrección activa",
    tray_status_error: "Error: {message}",
    tooltip_idle: "HeadMorph: corrección detenida (audio sin procesar)",
    tooltip_running: "HeadMorph: corrección activa",
    tooltip_error: "HeadMorph: error — {message}",
    start: "Iniciar",
    stop: "Detener",
    settings_menu: "Ajustes…",
    quit: "Salir",
    window_title: "HeadMorph — Ajustes",
    settings_status_idle: "Corrección detenida (audio sin procesar)",
    settings_status_running: "Corrección activa",
    settings_status_error: "Error: {message}",
    language_label: "Idioma de la interfaz",
    output_label: "Salida",
    volume_label: "Volumen de salida",
    taps_label: "Longitud FIR (taps)",
    taps_hint: "2048 es el valor predeterminado; 4096/8192 son más precisos en graves pero consumen más CPU. La latencia del filtro no cambia.",
    taps_default_suffix: " (predeterminado)",
    source_section: "Auriculares (tu modelo)",
    target_section: "Sonido objetivo (a qué se ajusta)",
    source_placeholder: "Buscar modelo de auriculares…",
    target_placeholder: "Buscar modelo objetivo…",
    picker_toggle_tooltip: "Mostrar u ocultar la lista de modelos",
    current_none: "Actual: ninguna seleccionada",
    current_prefix: "Actual: {model}",
    notify_open_settings: "No se pudo abrir la configuración: {error}",
    notify_same_model: "No se puede seleccionar el mismo modelo en ambos campos: '{model}'",
    notify_load_model: "No se pudo cargar el modelo '{model}': {error}",
    notify_save_settings: "No se pudo guardar la configuración: {error}",
    notify_start_bypass: "No se pudo iniciar el audio sin corrección: {reason}",
    notify_start: "No se pudo iniciar: {reason}",
    notify_resume: "No se pudo reanudar el audio: {reason}",
    output_reconnected: "La salida física vuelve a estar disponible — reproducción reanudada.",
};

const SR: UiText = UiText {
    tray_status_idle: "Stanje: korekcija zaustavljena (zvuk bez obrade)",
    tray_status_running: "Stanje: korekcija radi",
    tray_status_error: "Greška: {message}",
    tooltip_idle: "HeadMorph: korekcija zaustavljena (zvuk bez obrade)",
    tooltip_running: "HeadMorph: korekcija radi",
    tooltip_error: "HeadMorph: greška — {message}",
    start: "Pokreni",
    stop: "Zaustavi",
    settings_menu: "Podešavanja…",
    quit: "Izlaz",
    window_title: "HeadMorph — podešavanja",
    settings_status_idle: "Korekcija zaustavljena (zvuk bez obrade)",
    settings_status_running: "Korekcija radi",
    settings_status_error: "Greška: {message}",
    language_label: "Jezik interfejsa",
    output_label: "Izlaz",
    volume_label: "Jačina izlaza",
    taps_label: "Dužina FIR (taps)",
    taps_hint: "2048 je podrazumevano; 4096/8192 su tačnije na niskim frekvencijama, ali troše više CPU. Kašnjenje filtra se ne menja.",
    taps_default_suffix: " (podrazumevano)",
    source_section: "Slušalice (model koji imate)",
    target_section: "Ciljni zvuk (čemu prilagođavamo)",
    source_placeholder: "Pretraži model slušalica…",
    target_placeholder: "Pretraži ciljni model…",
    picker_toggle_tooltip: "Prikaži ili sakrij listu modela",
    current_none: "Trenutno: nije izabrana",
    current_prefix: "Trenutno: {model}",
    notify_open_settings: "Nije moguće otvoriti podešavanja: {error}",
    notify_same_model: "Isti model ne može biti postavljen u oba polja: '{model}'",
    notify_load_model: "Nije moguće učitati model '{model}': {error}",
    notify_save_settings: "Nije moguće sačuvati podešavanja: {error}",
    notify_start_bypass: "Nije moguće pokrenuti zvuk bez korekcije: {reason}",
    notify_start: "Nije moguće pokrenuti: {reason}",
    notify_resume: "Nije moguće nastaviti zvuk: {reason}",
    output_reconnected: "Fizički izlaz je ponovo dostupan — reprodukcija nastavljena.",
};

const IT: UiText = UiText {
    tray_status_idle: "Stato: correzione arrestata (audio senza elaborazione)",
    tray_status_running: "Stato: correzione attiva",
    tray_status_error: "Errore: {message}",
    tooltip_idle: "HeadMorph: correzione arrestata (audio senza elaborazione)",
    tooltip_running: "HeadMorph: correzione attiva",
    tooltip_error: "HeadMorph: errore — {message}",
    start: "Avvia",
    stop: "Ferma",
    settings_menu: "Impostazioni…",
    quit: "Esci",
    window_title: "HeadMorph — Impostazioni",
    settings_status_idle: "Correzione arrestata (audio senza elaborazione)",
    settings_status_running: "Correzione attiva",
    settings_status_error: "Errore: {message}",
    language_label: "Lingua dell'interfaccia",
    output_label: "Uscita",
    volume_label: "Volume di uscita",
    taps_label: "Lunghezza FIR (taps)",
    taps_hint: "2048 è il valore predefinito; 4096/8192 sono più precisi sulle basse frequenze ma usano più CPU. La latenza del filtro non cambia.",
    taps_default_suffix: " (predefinito)",
    source_section: "Cuffie (il tuo modello)",
    target_section: "Suono target (a cosa si allinea)",
    source_placeholder: "Cerca modello di cuffie…",
    target_placeholder: "Cerca modello target…",
    picker_toggle_tooltip: "Mostra o nascondi l'elenco dei modelli",
    current_none: "Attuale: nessuna selezionata",
    current_prefix: "Attuale: {model}",
    notify_open_settings: "Impossibile aprire le impostazioni: {error}",
    notify_same_model: "Impossibile impostare lo stesso modello in entrambi i campi: '{model}'",
    notify_load_model: "Impossibile caricare il modello '{model}': {error}",
    notify_save_settings: "Impossibile salvare le impostazioni: {error}",
    notify_start_bypass: "Impossibile avviare l'audio senza correzione: {reason}",
    notify_start: "Impossibile avviare: {reason}",
    notify_resume: "Impossibile riprendere l'audio: {reason}",
    output_reconnected: "L'uscita fisica è di nuovo disponibile — riproduzione ripresa.",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_have_unique_codes_and_names() {
        let mut codes: Vec<&str> = Language::ALL
            .iter()
            .map(|language| language.code())
            .collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 7);
        for language in Language::ALL {
            assert!(!language.native_name().is_empty());
            assert_eq!(Language::ALL[language.index()], language);
            let text = tr(language);
            assert!(!text.settings_menu.is_empty());
            assert!(!text.source_section.is_empty());
            assert!(text.current_prefix.contains("{model}"));
            assert!(text.notify_load_model.contains("{model}"));
            assert!(text.notify_load_model.contains("{error}"));
        }
    }

    #[test]
    fn templates_keep_required_placeholders() {
        for language in Language::ALL {
            let text = tr(language);
            assert!(text.tray_status_error.contains("{message}"));
            assert!(text.tooltip_error.contains("{message}"));
            assert!(text.settings_status_error.contains("{message}"));
            assert!(text.current_prefix.contains("{model}"));
            assert!(text.notify_open_settings.contains("{error}"));
            assert!(text.notify_same_model.contains("{model}"));
            assert!(text.notify_load_model.contains("{model}"));
            assert!(text.notify_load_model.contains("{error}"));
            assert!(text.notify_save_settings.contains("{error}"));
            assert!(text.notify_start_bypass.contains("{reason}"));
            assert!(text.notify_start.contains("{reason}"));
            assert!(text.notify_resume.contains("{reason}"));
            assert!(text.taps_default_suffix.starts_with(' '));
            assert!(text.tray_status_idle != text.tray_status_running);
            assert!(text.start != text.stop);
        }
    }

    #[test]
    fn fill_substitutes_named_placeholders() {
        let text = tr(Language::English);
        assert_eq!(
            fill(text.current_prefix, &[("model", "Denon AH-D7200")]),
            "Current: Denon AH-D7200"
        );
        assert_eq!(
            fill(text.tray_status_error, &[("message", "device lost")]),
            "Error: device lost"
        );
    }

    #[test]
    fn default_language_is_russian() {
        assert_eq!(Language::default(), Language::Russian);
        assert_eq!(Language::Russian.code(), "ru");
    }
}
