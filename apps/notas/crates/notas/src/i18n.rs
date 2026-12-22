//! Notes' words: its Spanish, its shortcut list and About.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::ICON;

pub const ES: &[(&str, &str)] = &[
    ("Notes", "Notas"),
    (
        "Notes as plain Markdown files, for Nodalix.",
        "Notas en archivos Markdown normales, para Nodalix.",
    ),
    ("New note", "Nueva nota"),
    ("Delete note", "Eliminar la nota"),
    ("Pin or unpin", "Fijar o soltar"),
    ("Pinned", "Fijada"),
    ("Checklist", "Lista de casillas"),
    ("Move to…", "Mover a…"),
    ("Move", "Mover"),
    ("New folder", "Nueva carpeta"),
    ("No folder", "Sin carpeta"),
    ("All notes", "Todas las notas"),
    ("Choose the notes folder…", "Elegir la carpeta de notas…"),
    ("Refresh", "Actualizar"),
    ("Search notes", "Buscar en las notas"),
    (
        "Choose a note, or write a new one.",
        "Elige una nota o escribe una nueva.",
    ),
    (
        "Can't read the notes folder",
        "No se puede leer la carpeta de notas",
    ),
    ("conflict", "conflicto"),
    (
        "The note was also changed elsewhere",
        "La nota también cambió en otro sitio",
    ),
    (
        "That version stays as it was. Yours is now in a copy next to it.",
        "Esa versión se queda como estaba. La tuya está ahora en una copia al lado.",
    ),
    ("Can't save the note", "No se puede guardar la nota"),
    ("Can't open this note", "No se puede abrir esta nota"),
    (
        "Delete this note for good?",
        "¿Eliminar esta nota definitivamente?",
    ),
    (
        "This folder has no trash, so it cannot be brought back.",
        "Esta carpeta no tiene papelera, así que no se podrá recuperar.",
    ),
    ("Delete", "Eliminar"),
    ("Can't delete the note", "No se puede eliminar la nota"),
    ("Create", "Crear"),
    ("Can't create the folder", "No se puede crear la carpeta"),
    ("Can't move the note", "No se puede mover la nota"),
    ("General", "General"),
    ("Writing", "Escritura"),
    ("Bold", "Negrita"),
    ("Italic", "Cursiva"),
];

pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

const SECTIONS: &[nodalix_ui::Section] = &[
    (
        "General",
        &[
            ("New note", "<Control>n"),
            ("New folder", "<Control><Shift>n"),
            ("Search notes", "<Control>f"),
            ("Save", "<Control>s"),
            ("Print…", "<Control>p"),
            ("Pin or unpin", "<Control>d"),
            ("Close", "<Control>w"),
        ],
    ),
    (
        "Writing",
        &[
            ("Bold", "<Control>b"),
            ("Italic", "<Control>i"),
            ("Checklist", "<Control><Shift>l"),
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
        ],
    ),
];

pub fn shortcuts(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::shortcuts(parent, tr, SECTIONS);
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::about(
        parent,
        ICON,
        tr("Notes"),
        tr("Notes as plain Markdown files, for Nodalix."),
        env!("CARGO_PKG_VERSION"),
    );
}

nodalix_ui::translation_tests!(ES, include_str!("window.rs"), include_str!("i18n.rs"));

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcut_list_is_translated() {
        let missing = nodalix_ui::lacking(nodalix_ui::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
