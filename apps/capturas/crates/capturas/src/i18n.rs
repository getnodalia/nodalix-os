//! Screenshot's words: its Spanish and its shortcut list.

pub(crate) const ES: &[(&str, &str)] = &[
    ("Screenshot", "Capturas"),
    ("Menu", "Menú"),
    ("General", "General"),
    ("Copy the picture", "Copiar la imagen"),
    ("Take a screenshot", "Hacer una captura"),
    ("Entire screen", "Toda la pantalla"),
    ("Area or window…", "Zona o ventana…"),
    ("Delay", "Espera"),
    ("No delay", "Sin espera"),
    ("3 seconds", "3 segundos"),
    ("5 seconds", "5 segundos"),
    ("10 seconds", "10 segundos"),
    ("Capturing in", "Capturando en"),
    ("Copied", "Copiada"),
    ("Open in Preview", "Abrir en Vista previa"),
    ("Move to trash", "Mover a la papelera"),
    ("New screenshot", "Nueva captura"),
    ("Saved in", "Guardada en"),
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
    nodalix_base::translate(text, ES)
}

pub const SECTIONS: &[nodalix_base::Section] = &[(
    "General",
    &[
        ("Copy the picture", "<Control>c"),
        ("Move to trash", "Delete"),
        ("New screenshot", "<Control>n"),
        ("Close", "<Control>w"),
    ],
)];

nodalix_base::translation_tests!(ES, include_str!("main.rs"), include_str!("app.rs"));

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcuts_are_translated() {
        let missing = nodalix_base::lacking(nodalix_base::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
