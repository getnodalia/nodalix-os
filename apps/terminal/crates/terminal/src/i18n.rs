//! Terminal's Spanish strings.

const ES: &[(&str, &str)] = &[
    ("Terminal", "Terminal"),
    ("New tab", "Pestaña nueva"),
    ("New window", "Ventana nueva"),
    ("Close tab", "Cerrar pestaña"),
    ("Copy", "Copiar"),
    ("Paste", "Pegar"),
    ("Select all", "Seleccionar todo"),
    ("Find", "Buscar"),
    ("Find in the terminal", "Buscar en la terminal"),
    ("Previous match", "Coincidencia anterior"),
    ("Next match", "Coincidencia siguiente"),
    ("Zoom in", "Acercar"),
    ("Zoom out", "Alejar"),
    ("Reset zoom", "Restablecer zoom"),
    ("Preferences", "Preferencias"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("About", "Acerca de"),
    ("Open link", "Abrir enlace"),
    ("Copy link", "Copiar enlace"),
    ("Look", "Aspecto"),
    ("Appearance", "Apariencia"),
    ("Follow the system", "Seguir al sistema"),
    ("Light", "Claro"),
    ("Dark", "Oscuro"),
    ("Font size", "Tamaño de la letra"),
    ("Cursor", "Cursor"),
    ("Block", "Bloque"),
    ("Beam", "Barra"),
    ("Underline", "Subrayado"),
    ("Blinking cursor", "Cursor parpadeante"),
    ("Behaviour", "Comportamiento"),
    ("Scrollback", "Historial"),
    (
        "Lines kept above the screen",
        "Líneas que se conservan sobre la pantalla",
    ),
    ("Copy when selecting", "Copiar al seleccionar"),
    (
        "Selecting text copies it, without Ctrl+Shift+C",
        "Seleccionar texto lo copia, sin Ctrl+Mayús+C",
    ),
    ("Close this tab?", "¿Cerrar esta pestaña?"),
    ("Close this window?", "¿Cerrar esta ventana?"),
    (
        "A program is still running in it. Closing ends it.",
        "Todavía hay un programa en marcha. Al cerrar termina.",
    ),
    (
        "A program is still running in a tab. Closing ends it.",
        "Todavía hay un programa en marcha en una pestaña. Al cerrar termina.",
    ),
    ("Cancel", "Cancelar"),
    ("Close", "Cerrar"),
    ("Can't start the shell", "No se puede iniciar la shell"),
    (
        "The command line is not valid",
        "La línea de órdenes no es válida",
    ),
    ("The program ended", "El programa terminó"),
    ("A terminal for Nodalix.", "Una terminal para Nodalix."),
    ("Tabs", "Pestañas"),
    ("Go to tab", "Ir a la pestaña"),
    ("Next tab", "Pestaña siguiente"),
    ("Previous tab", "Pestaña anterior"),
    ("Window", "Ventana"),
    ("Edit", "Edición"),
    ("View", "Ver"),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `tr("…")` in the app's source has a Spanish line.
    #[test]
    fn every_string_is_translated() {
        let sources = [
            include_str!("main.rs"),
            include_str!("window.rs"),
            include_str!("tab.rs"),
            include_str!("prefs.rs"),
        ];
        let mut missing = Vec::new();
        for source in sources {
            for call in source.split("tr(\"").skip(1) {
                let Some(end) = call.find("\")") else {
                    continue;
                };
                let text = &call[..end];
                if !ES.iter().any(|(en, _)| *en == text) {
                    missing.push(text.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }

    #[test]
    fn no_string_is_translated_twice() {
        let mut seen = std::collections::HashSet::new();
        for (en, _) in ES {
            assert!(seen.insert(*en), "{en} is listed twice");
        }
    }
}
