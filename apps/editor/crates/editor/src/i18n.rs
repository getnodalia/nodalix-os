//! The editor's Spanish strings.

pub(crate) const ES: &[(&str, &str)] = &[
    ("Text Editor", "Editor de texto"),
    ("Open…", "Abrir…"),
    ("New tab", "Pestaña nueva"),
    ("Close tab", "Cerrar pestaña"),
    ("Reopen closed tab", "Recuperar la pestaña cerrada"),
    ("Next tab", "Pestaña siguiente"),
    ("Previous tab", "Pestaña anterior"),
    ("Tabs", "Pestañas"),
    ("Go to tab", "Ir a la pestaña"),
    ("Quit", "Salir"),
    ("Reopen files on start", "Reabrir archivos al iniciar"),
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
    ("Untitled", "Sin título"),
    ("Plain text", "Texto sin formato"),
    ("Overwrite", "Sobrescribir"),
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
    (
        "It is bigger than the editor can hold.",
        "Es más grande de lo que el editor puede abrir.",
    ),
    (
        "It is not text in UTF-8, so editing it here could damage it.",
        "No es texto en UTF-8, así que editarlo aquí podría estropearlo.",
    ),
    ("File", "Archivo"),
    ("Editing", "Edición"),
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

nodalix_ui::translation_tests!(
    ES,
    include_str!("main.rs"),
    include_str!("window.rs"),
    include_str!("document.rs"),
    include_str!("search.rs"),
    include_str!("prefs.rs")
);
