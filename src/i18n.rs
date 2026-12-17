//! Every user-facing string, in English and Spanish. Later tasks add their fields to both tables.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

#[derive(Debug)]
pub struct Strings {
    pub app_title: &'static str,
    pub sim_badge: &'static str,
    pub steps_title: &'static str,
    /// "step" / "paso", used in `step_of`.
    pub step_word: &'static str,
    /// "of" / "de": "step 2 of 9", "3 of 40".
    pub of_word: &'static str,
    /// Names of the nine steps, in `StepId::ALL` order.
    pub step_names: [&'static str; 9],
    pub key_next: &'static str,
    pub key_back: &'static str,
    pub key_choose: &'static str,
    pub key_switch: &'static str,
    pub key_toggle: &'static str,
    pub key_filter: &'static str,
    pub key_type: &'static str,
    pub key_quit: &'static str,
    pub too_small_title: &'static str,
    pub too_small_hint: &'static str,
    pub welcome_title: &'static str,
    pub live_iso: &'static str,
    pub before_title: &'static str,
    pub check_uefi: &'static str,
    pub check_online: &'static str,
    pub check_offline: &'static str,
    pub check_disks_one: &'static str,
    pub check_disks_many: &'static str,
    pub check_usb_note: &'static str,
    pub disks_total_one: &'static str,
    pub disks_total_many: &'static str,
    pub bios_unsupported: &'static str,
    pub menu_start: &'static str,
    pub leave_title: &'static str,
    pub leave_body: &'static str,
    pub key_stay: &'static str,
    pub key_summary: &'static str,
    pub key_search: &'static str,
    pub key_lang_kb: &'static str,
    pub toast_incomplete: &'static str,
    pub distro_title: &'static str,
    pub distro_sub: &'static str,
    pub distro_cachyos_desc: &'static str,
    pub distro_arch_desc: &'static str,
    pub cpu_level_line: &'static str,
    pub cpu_base_line: &'static str,
    pub locale_sub: &'static str,
    pub section_language: &'static str,
    pub section_keyboard: &'static str,
    pub try_label: &'static str,
    pub try_sample: &'static str,
    pub tz_sub: &'static str,
    pub tz_suggested: &'static str,
    pub no_matches: &'static str,
    pub todo_screen: &'static str,
}

impl Strings {
    /// `"{} discos"` with `{}` replaced by `n`.
    pub fn with_n(template: &str, n: impl std::fmt::Display) -> String {
        template.replace("{}", &n.to_string())
    }

    /// "paso 2 de 9"
    pub fn step_of(&self, n: usize, total: usize) -> String {
        format!("{} {n} {} {total}", self.step_word, self.of_word)
    }
}

static EN: Strings = Strings {
    app_title: "Flux OS installer",
    sim_badge: "◆ Simulation · no changes",
    steps_title: "Steps",
    step_word: "step",
    of_word: "of",
    step_names: [
        "Distribution",
        "Language & keyboard",
        "Time zone",
        "Disk",
        "Storage",
        "User",
        "Compositor",
        "Apps & agents",
        "Summary",
    ],
    key_next: "Next",
    key_back: "Back",
    key_choose: "Choose",
    key_switch: "Switch",
    key_toggle: "Toggle",
    key_filter: "Type to filter",
    key_type: "Type",
    key_quit: "Quit",
    too_small_title: "Make the terminal bigger",
    too_small_hint: "Flux needs at least 80×24",
    welcome_title: "System installer",
    live_iso: "Live ISO",
    before_title: "Before you start",
    check_uefi: "UEFI boot",
    check_online: "Connected to the internet",
    check_offline: "No internet connection",
    check_disks_one: "{} disk available",
    check_disks_many: "{} disks available",
    check_usb_note: "the install USB can't be chosen",
    disks_total_one: "{} disk",
    disks_total_many: "{} disks",
    bios_unsupported: "Legacy BIOS boot is not supported. Restart in UEFI mode.",
    menu_start: "Start",
    leave_title: "Quit the installer?",
    leave_body: "Nothing has been changed on your disks.",
    key_stay: "Keep going",
    key_summary: "Go to summary",
    key_search: "Search",
    key_lang_kb: "Language/Keyboard",
    toast_incomplete: "Complete the required steps",
    distro_title: "Which distribution should we install?",
    distro_sub: "Both come with Flux on top.",
    distro_cachyos_desc: "Arch with optimized repos and kernel (linux-cachyos)",
    distro_arch_desc: "Plain Arch, linux kernel, official mirrors",
    cpu_level_line: "Your CPU supports {}: those packages are used",
    cpu_base_line: "Your CPU is baseline x86-64: standard packages are used",
    locale_sub: "System language and keyboard. Try typing below.",
    section_language: "Language",
    section_keyboard: "Keyboard",
    try_label: "Try:",
    try_sample: "Quick brown fox? áéíóú ñ @ # ~",
    tz_sub: "We suggest one based on your language. Type to search for another.",
    tz_suggested: "suggested",
    no_matches: "No matches",
    todo_screen: "This step is not built yet.",
};

static ES: Strings = Strings {
    app_title: "Instalador Flux OS",
    sim_badge: "◆ Simulación · sin cambios",
    steps_title: "Pasos",
    step_word: "paso",
    of_word: "de",
    step_names: [
        "Distribución",
        "Idioma y teclado",
        "Zona horaria",
        "Disco",
        "Almacenamiento",
        "Usuario",
        "Compositor",
        "Apps y agentes",
        "Resumen",
    ],
    key_next: "Siguiente",
    key_back: "Atrás",
    key_choose: "Elegir",
    key_switch: "Cambiar",
    key_toggle: "Marcar",
    key_filter: "Escribí para filtrar",
    key_type: "Escribí",
    key_quit: "Salir",
    too_small_title: "Agrandá la terminal",
    too_small_hint: "Flux necesita al menos 80×24",
    welcome_title: "Instalador del sistema",
    live_iso: "Live ISO",
    before_title: "Antes de empezar",
    check_uefi: "Arranque UEFI",
    check_online: "Conectado a internet",
    check_offline: "Sin conexión a internet",
    check_disks_one: "{} disco disponible",
    check_disks_many: "{} discos disponibles",
    check_usb_note: "el USB de instalación no se puede elegir",
    disks_total_one: "{} disco",
    disks_total_many: "{} discos",
    bios_unsupported: "El arranque BIOS/legacy no está soportado. Reiniciá en modo UEFI.",
    menu_start: "Empezar",
    leave_title: "¿Salir del instalador?",
    leave_body: "No se tocó ningún disco.",
    key_stay: "Seguir",
    key_summary: "Ir al resumen",
    key_search: "Buscar",
    key_lang_kb: "Idioma/Teclado",
    toast_incomplete: "Completá los pasos obligatorios",
    distro_title: "¿Qué distribución instalamos?",
    distro_sub: "Las dos quedan con Flux encima.",
    distro_cachyos_desc: "Arch con repos y kernel optimizados (linux-cachyos)",
    distro_arch_desc: "Arch puro, kernel linux, mirrors oficiales",
    cpu_level_line: "Tu CPU soporta {}: se usan esos paquetes",
    cpu_base_line: "Tu CPU es x86-64 base: se usan los paquetes estándar",
    locale_sub: "Idioma del sistema y teclado. Probá escribir abajo.",
    section_language: "Idioma",
    section_keyboard: "Teclado",
    try_label: "Probar:",
    try_sample: "¿Ñandú? áéíóú @ # ~",
    tz_sub: "Te proponemos una según el idioma. Escribí para buscar otra.",
    tz_suggested: "propuesta",
    no_matches: "Sin resultados",
    todo_screen: "Este paso todavía no está.",
};

pub fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &EN,
        Lang::Es => &ES,
    }
}

/// `es_AR.UTF-8` → `Es`, anything else → `En`.
pub fn lang_for(locale: &str) -> Lang {
    if locale.starts_with("es_") || locale == "es" || locale.starts_with("es.") { Lang::Es } else { Lang::En }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_picks_language() {
        assert_eq!(lang_for("es_AR.UTF-8"), Lang::Es);
        assert_eq!(lang_for("en_US.UTF-8"), Lang::En);
        assert_eq!(lang_for("C"), Lang::En);
        assert_eq!(strings(Lang::Es).step_of(2, 9), "paso 2 de 9");
    }
}
