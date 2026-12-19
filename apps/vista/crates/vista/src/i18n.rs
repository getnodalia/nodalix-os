//! Vista's Spanish strings.

const ES: &[(&str, &str)] = &[
    ("Preview", "Vista previa"),
    ("Previous", "Anterior"),
    ("Next", "Siguiente"),
    ("Open", "Abrir"),
    ("Open with…", "Abrir con…"),
    ("Open file…", "Abrir archivo…"),
    ("Show in folder", "Mostrar en la carpeta"),
    ("Zoom in", "Acercar"),
    ("Zoom out", "Alejar"),
    ("Fit to window", "Ajustar a la ventana"),
    ("Actual size", "Tamaño real"),
    ("Full screen", "Pantalla completa"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("About", "Acerca de"),
    ("Nothing to preview", "Nada que ver"),
    (
        "Choose a file, or drop one here.",
        "Elige un archivo o suéltalo aquí.",
    ),
    ("Loading…", "Cargando…"),
    ("Can't show this file", "No se puede mostrar este archivo"),
    (
        "There is no preview for this kind of file.",
        "No hay vista previa para este tipo de archivo.",
    ),
    (
        "This PDF is protected with a password.",
        "Este PDF está protegido con contraseña.",
    ),
    (
        "This file could not be read.",
        "No se ha podido leer este archivo.",
    ),
    ("Folder", "Carpeta"),
    ("Page", "Página"),
    ("of", "de"),
    ("items", "elementos"),
    ("item", "elemento"),
    (
        "Only the start of the file is shown.",
        "Solo se muestra el principio del archivo.",
    ),
    (
        "A file previewer for Nodalix.",
        "Un visor de archivos para Nodalix.",
    ),
    ("Navigation", "Navegación"),
    ("Close", "Cerrar"),
    ("Image and PDF", "Imagen y PDF"),
    ("Window", "Ventana"),
    ("Modified", "Modificado"),
    ("Size", "Tamaño"),
    ("Page up", "Página arriba"),
    ("Page down", "Página abajo"),
    ("First file", "Primer archivo"),
    ("Last file", "Último archivo"),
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
            include_str!("image.rs"),
            include_str!("pdf.rs"),
            include_str!("media.rs"),
            include_str!("text.rs"),
            include_str!("card.rs"),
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
