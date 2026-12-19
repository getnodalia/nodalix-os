//! Vista's Spanish strings.

pub(crate) const ES: &[(&str, &str)] = &[
    ("Preview", "Vista previa"),
    ("Previous", "Anterior"),
    ("Next", "Siguiente"),
    ("Open with…", "Abrir con…"),
    ("Open file…", "Abrir archivo…"),
    ("Fit to window", "Ajustar a la ventana"),
    ("Nothing to preview", "Nada que ver"),
    (
        "Choose a file, or drop one here.",
        "Elige un archivo o suéltalo aquí.",
    ),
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
    ("Image and PDF", "Imagen y PDF"),
    ("Modified", "Modificado"),
    ("Size", "Tamaño"),
    ("Page up", "Página arriba"),
    ("Page down", "Página abajo"),
    ("First file", "Primer archivo"),
    ("Last file", "Último archivo"),
    ("Find in document", "Buscar en el documento"),
    ("Previous result", "Resultado anterior"),
    ("Next result", "Resultado siguiente"),
    ("No results", "Sin resultados"),
    ("Highlight", "Resaltar"),
    ("Underline", "Subrayar"),
    ("Strikethrough", "Tachar"),
    ("Add note", "Añadir nota"),
    ("Edited", "Editado"),
    (
        "Your marks and notes will be lost if you leave without saving.",
        "Tus marcas y notas se perderán si sales sin guardar.",
    ),
    ("PDF", "PDF"),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

nodalix_ui::translation_tests!(
    ES,
    include_str!("main.rs"),
    include_str!("window.rs"),
    include_str!("image.rs"),
    include_str!("pdf.rs"),
    include_str!("pdf_find.rs"),
    include_str!("pdf_select.rs"),
    include_str!("thumbs.rs"),
    include_str!("markup.rs"),
    include_str!("media.rs"),
    include_str!("text.rs"),
    include_str!("card.rs")
);
