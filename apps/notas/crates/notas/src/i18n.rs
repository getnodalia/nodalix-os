//! Notes' words: its Spanish and its shortcut list.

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
    ("Title", "Título"),
    ("Heading", "Encabezado"),
    ("Subheading", "Subencabezado"),
    ("Bulleted list", "Lista con viñetas"),
    ("Numbered list", "Lista numerada"),
    ("Quote", "Cita"),
    ("Code block", "Bloque de código"),
    ("Table", "Tabla"),
    ("Picture", "Imagen"),
    ("Link to a note", "Enlace a una nota"),
    (
        "Write, or type / to add a block",
        "Escribe, o pulsa / para añadir un bloque",
    ),
    ("Move to…", "Mover a…"),
    ("Move", "Mover"),
    ("New folder", "Nueva carpeta"),
    ("No folder", "Sin carpeta"),
    ("All notes", "Todas las notas"),
    ("Choose the notes folder…", "Elegir la carpeta de notas…"),
    ("Refresh", "Actualizar"),
    ("Menu", "Menú"),
    ("Search notes", "Buscar en las notas"),
    ("Note", "Nota"),
    ("Add a drawing", "Añadir un dibujo"),
    ("drawing", "dibujo"),
    ("Drawing", "Dibujo"),
    ("Draw on it", "Dibujar en él"),
    ("Click to draw", "Haz clic para dibujar"),
    ("Pen", "Bolígrafo"),
    ("Red pen", "Bolígrafo rojo"),
    ("Green pen", "Bolígrafo verde"),
    ("Blue pen", "Bolígrafo azul"),
    ("Highlighter", "Rotulador fluorescente"),
    ("Eraser", "Goma de borrar"),
    ("Undo stroke", "Deshacer trazo"),
    ("Done", "Listo"),
    ("Can't save the drawing", "No se puede guardar el dibujo"),
    ("Insert a table", "Insertar una tabla"),
    ("Column 1", "Columna 1"),
    ("Column 2", "Columna 2"),
    ("Insert a picture…", "Insertar una imagen…"),
    ("Pictures", "Imágenes"),
    ("Can't add the picture", "No se puede añadir la imagen"),
    ("Back", "Atrás"),
    ("Linked from", "Enlazan aquí"),
    ("Can't update a link", "No se puede actualizar un enlace"),
    (
        "Can't open this address",
        "No se puede abrir esta dirección",
    ),
    ("No notes here yet.", "Aquí todavía no hay notas."),
    (
        "No note has those words.",
        "Ninguna nota tiene esas palabras.",
    ),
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
    ("Can't choose a folder", "No se puede elegir una carpeta"),
    ("Cut", "Cortar"),
    ("General", "General"),
    ("Writing", "Escritura"),
    ("Bold", "Negrita"),
    ("Italic", "Cursiva"),
];

pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

pub const SECTIONS: &[nodalix_base::Section] = &[
    (
        "General",
        &[
            ("New note", "<Control>n"),
            ("New folder", "<Control><Shift>n"),
            ("Back", "<Alt>ArrowLeft"),
            ("Search notes", "<Control>f"),
            ("Save", "<Control>s"),
            ("Print…", "<Control>p"),
            ("Pin or unpin", "<Control>d"),
            ("Sidebar", "F9"),
            ("Refresh", "<Control>r"),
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

nodalix_base::translation_tests!(
    ES,
    include_str!("app.rs"),
    include_str!("panes.rs"),
    include_str!("editor.rs"),
    include_str!("main.rs"),
);

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcut_list_is_translated() {
        let missing = nodalix_base::lacking(nodalix_base::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
