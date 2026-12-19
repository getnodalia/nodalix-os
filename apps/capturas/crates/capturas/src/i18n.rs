//! Screenshot's Spanish strings.

const ES: &[(&str, &str)] = &[
    ("Screenshot", "Capturas"),
    ("Take a screenshot", "Hacer una captura"),
    ("Entire screen", "Toda la pantalla"),
    ("Area or window…", "Zona o ventana…"),
    ("Delay", "Espera"),
    ("No delay", "Sin espera"),
    ("3 seconds", "3 segundos"),
    ("5 seconds", "5 segundos"),
    ("10 seconds", "10 segundos"),
    ("Capturing in", "Capturando en"),
    ("Copy", "Copiar"),
    ("Copied", "Copiada"),
    ("Open in Preview", "Abrir en Vista previa"),
    ("Show in folder", "Mostrar en la carpeta"),
    ("Move to trash", "Mover a la papelera"),
    ("New screenshot", "Nueva captura"),
    ("Saved in", "Guardada en"),
    ("About", "Acerca de"),
    (
        "The screenshot could not be taken.",
        "No se ha podido hacer la captura.",
    ),
    (
        "The screenshot could not be saved.",
        "No se ha podido guardar la captura.",
    ),
    (
        "Screenshots are kept in Pictures, in the Screenshots folder.",
        "Las capturas se guardan en Imágenes, en la carpeta Screenshots.",
    ),
    (
        "Take pictures of the screen, an area or a window.",
        "Haz capturas de la pantalla, de una zona o de una ventana.",
    ),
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
        let sources = [include_str!("main.rs"), include_str!("window.rs")];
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
