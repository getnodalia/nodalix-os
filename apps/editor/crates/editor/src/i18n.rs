//! The editor's words: its Spanish and its shortcut list.

use nodalix_base::Section;

pub const ES: &[(&str, &str)] = &[
    ("Text Editor", "Editor de texto"),
    ("Open…", "Abrir…"),
    ("New tab", "Pestaña nueva"),
    ("Close tab", "Cerrar pestaña"),
    ("Reopen closed tab", "Recuperar la pestaña cerrada"),
    ("Next tab", "Pestaña siguiente"),
    ("Previous tab", "Pestaña anterior"),
    ("Tabs", "Pestañas"),
    ("Quit", "Salir"),
    ("Reopen files on start", "Reabrir archivos al iniciar"),
    ("Find and replace", "Buscar y reemplazar"),
    ("Replace", "Reemplazar"),
    ("Replace all", "Reemplazar todo"),
    ("Replace with", "Reemplazar por"),
    ("Match case", "Distinguir mayúsculas"),
    ("Previous match", "Coincidencia anterior"),
    ("Next match", "Coincidencia siguiente"),
    ("Close find", "Cerrar la búsqueda"),
    ("No matches", "Sin coincidencias"),
    ("Wrap lines", "Ajustar líneas"),
    ("Line numbers", "Números de línea"),
    ("Untitled", "Sin título"),
    ("Plain text", "Texto sin formato"),
    ("Language…", "Lenguaje…"),
    ("Text", "Texto"),
    ("Search", "Buscar"),
    ("Opening…", "Abriendo…"),
    ("Overwrite", "Sobrescribir"),
    ("Menu", "Menú"),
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
    ("Something went wrong", "Algo ha fallado"),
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

pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

pub const SECTIONS: &[Section] = &[
    (
        "File",
        &[
            ("Open…", "<Control>o"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
            ("Print…", "<Control>p"),
            ("New window", "<Control>n"),
            ("Quit", "<Control>q"),
        ],
    ),
    (
        "Tabs",
        &[
            ("New tab", "<Control>t"),
            ("Close tab", "<Control>w"),
            ("Reopen closed tab", "<Control><Shift>t"),
            ("Next tab", "<Control>PageDown"),
            ("Previous tab", "<Control>PageUp"),
        ],
    ),
    (
        "Editing",
        &[
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
            ("Find", "<Control>f"),
            ("Find and replace", "<Control>h"),
            ("Next match", "<Control>g"),
            ("Previous match", "<Control><Shift>g"),
            ("Go to line", "<Control>l"),
        ],
    ),
    (
        "View",
        &[
            ("Command palette", "<Control><Shift>p"),
            ("Zoom in", "<Control>Plus"),
            ("Zoom out", "<Control>Minus"),
            ("Actual size", "<Control>0"),
        ],
    ),
];

nodalix_base::translation_tests!(
    ES,
    include_str!("app.rs"),
    include_str!("view.rs"),
    include_str!("main.rs"),
);

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcuts_and_commands_are_translated() {
        let missing = nodalix_base::lacking(nodalix_base::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
        let commands = crate::app::COMMANDS.iter().map(|(name, _)| *name);
        let missing = nodalix_base::lacking(commands, super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
