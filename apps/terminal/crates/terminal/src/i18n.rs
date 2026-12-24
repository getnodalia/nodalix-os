// SPDX-License-Identifier: GPL-3.0-or-later
//! Terminal's words: its Spanish and its shortcut list.

use nodalix_base::Section;

pub const ES: &[(&str, &str)] = &[
    ("Terminal", "Terminal"),
    ("New tab", "Pestaña nueva"),
    ("Close tab", "Cerrar pestaña"),
    ("Find in the terminal", "Buscar en la terminal"),
    ("Previous match", "Coincidencia anterior"),
    ("Next match", "Coincidencia siguiente"),
    ("Close find", "Cerrar la búsqueda"),
    ("Reset zoom", "Restablecer zoom"),
    ("Preferences", "Preferencias"),
    ("Menu", "Menú"),
    ("Open link", "Abrir enlace"),
    ("Copy link", "Copiar enlace"),
    ("Look", "Aspecto"),
    ("Appearance", "Apariencia"),
    ("Follow the system", "Seguir al sistema"),
    ("Light", "Claro"),
    ("Dark", "Oscuro"),
    ("Font size", "Tamaño de la letra"),
    ("Larger letters", "Letra más grande"),
    ("Smaller letters", "Letra más pequeña"),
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
    ("Close this split?", "¿Cerrar esta división?"),
    ("Close this window?", "¿Cerrar esta ventana?"),
    (
        "A program is still running in it. Closing ends it.",
        "Todavía hay un programa en marcha. Al cerrar termina.",
    ),
    (
        "A program is still running in a tab. Closing ends it.",
        "Todavía hay un programa en marcha en una pestaña. Al cerrar termina.",
    ),
    ("Split right", "Dividir a la derecha"),
    ("Split down", "Dividir hacia abajo"),
    ("Splits", "Divisiones"),
    ("Go to split", "Ir a otra división"),
    ("Enlarge split", "Ampliar la división"),
    ("Close split or tab", "Cerrar la división o la pestaña"),
    ("Fullscreen", "Pantalla completa"),
    ("The program ended", "El programa terminó"),
    ("A terminal for Nodalix.", "Una terminal para Nodalix."),
    ("Tabs", "Pestañas"),
    ("Go to tab", "Ir a la pestaña"),
    ("Next tab", "Pestaña siguiente"),
    ("Previous tab", "Pestaña anterior"),
    ("Edit", "Edición"),
    ("Search commands", "Buscar órdenes"),
];

pub const SECTIONS: &[Section] = &[
    (
        "Tabs",
        &[
            ("New tab", "<Control><Shift>t"),
            ("New window", "<Control><Shift>n"),
            ("Next tab", "<Control>PageDown"),
            ("Previous tab", "<Control>PageUp"),
            ("Go to tab", "<Alt>1"),
        ],
    ),
    (
        "Splits",
        &[
            ("Split right", "<Control><Shift>o"),
            ("Split down", "<Control><Shift>e"),
            ("Go to split", "<Control><Shift>ArrowRight"),
            ("Enlarge split", "<Control><Shift>Enter"),
            ("Close split or tab", "<Control><Shift>w"),
        ],
    ),
    (
        "Edit",
        &[
            ("Copy", "<Control><Shift>c"),
            ("Paste", "<Control><Shift>v"),
            ("Select all", "<Control><Shift>a"),
            ("Find", "<Control><Shift>f"),
        ],
    ),
    (
        "View",
        &[
            ("Fullscreen", "F11"),
            ("Zoom in", "<Control>Plus"),
            ("Zoom out", "<Control>Minus"),
            ("Reset zoom", "<Control>0"),
        ],
    ),
    (
        "Window",
        &[
            ("Command palette", "<Control><Shift>p"),
            ("Preferences", "<Control>Comma"),
            ("Keyboard shortcuts", "<Control>Questionmark"),
        ],
    ),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

nodalix_base::translation_tests!(
    ES,
    include_str!("app.rs"),
    include_str!("app/draw.rs"),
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
