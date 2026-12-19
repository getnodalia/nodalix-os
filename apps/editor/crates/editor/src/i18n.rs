//! The editor's Spanish strings.

const ES: &[(&str, &str)] = &[
    ("Text Editor", "Editor de texto"),
    ("Open", "Abrir"),
    ("Open…", "Abrir…"),
    ("Save", "Guardar"),
    ("Save as…", "Guardar como…"),
    ("New window", "Nueva ventana"),
    ("Find", "Buscar"),
    ("Find and replace", "Buscar y reemplazar"),
    ("Replace", "Reemplazar"),
    ("Replace all", "Reemplazar todo"),
    ("Replace with", "Reemplazar por"),
    ("Match case", "Distinguir mayúsculas"),
    ("Previous match", "Coincidencia anterior"),
    ("Next match", "Coincidencia siguiente"),
    ("No matches", "Sin coincidencias"),
    ("Wrap lines", "Ajustar líneas"),
    ("Line numbers", "Números de línea"),
    ("Zoom in", "Acercar"),
    ("Zoom out", "Alejar"),
    ("Actual size", "Tamaño real"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("About", "Acerca de"),
    ("Untitled", "Sin título"),
    ("Plain text", "Texto sin formato"),
    ("Cancel", "Cancelar"),
    ("OK", "Aceptar"),
    ("Discard", "Descartar"),
    ("Overwrite", "Sobrescribir"),
    ("Save changes?", "¿Guardar los cambios?"),
    (
        "Your changes will be lost if you close without saving.",
        "Si cierras sin guardar, se perderán los cambios.",
    ),
    (
        "The file changed on disk",
        "El archivo ha cambiado en el disco",
    ),
    (
        "Another program changed it after it was opened here. Saving replaces what it wrote.",
        "Otro programa lo cambió después de abrirlo aquí. Al guardar se sustituye lo que escribió.",
    ),
    ("Can't open this file", "No se puede abrir este archivo"),
    ("Can't save this file", "No se puede guardar este archivo"),
    (
        "It is bigger than the editor can hold.",
        "Es más grande de lo que el editor puede abrir.",
    ),
    (
        "It is not text in UTF-8, so editing it here could damage it.",
        "No es texto en UTF-8, así que editarlo aquí podría estropearlo.",
    ),
    ("Window", "Ventana"),
    ("File", "Archivo"),
    ("Editing", "Edición"),
    ("View", "Vista"),
    ("Undo", "Deshacer"),
    ("Redo", "Rehacer"),
    ("Go to line", "Ir a la línea"),
    (
        "A plain text and code editor for Nodalix.",
        "Un editor de texto y de código para Nodalix.",
    ),
    ("Line", "Línea"),
    ("Column", "Columna"),
    ("matches", "coincidencias"),
    ("match", "coincidencia"),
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
            include_str!("search.rs"),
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
    fn no_string_is_listed_twice() {
        let mut seen = std::collections::HashSet::new();
        for (en, _) in ES {
            assert!(seen.insert(*en), "{en} is listed twice");
        }
    }
}
