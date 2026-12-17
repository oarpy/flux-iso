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
    pub key_quit: &'static str,
    pub too_small_title: &'static str,
    pub too_small_hint: &'static str,
}

impl Strings {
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
    key_quit: "Quit",
    too_small_title: "Make the terminal bigger",
    too_small_hint: "Flux needs at least 80×24",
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
    key_quit: "Salir",
    too_small_title: "Agrandá la terminal",
    too_small_hint: "Flux necesita al menos 80×24",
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
