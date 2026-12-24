//! Preview's words: its Spanish and its shortcut list.

use nodalix_base::Section;

pub const ES: &[(&str, &str)] = &[
    ("Preview", "Vista previa"),
    ("Previous", "Anterior"),
    ("Next", "Siguiente"),
    ("Menu", "Menú"),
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
    ("Information", "Información"),
    ("Slideshow", "Pase de diapositivas"),
    ("Name", "Nombre"),
    ("Kind", "Tipo"),
    ("Dimensions", "Dimensiones"),
    ("Pages", "Páginas"),
    ("Title", "Título"),
    ("Author", "Autor"),
    ("Duration", "Duración"),
    ("Size", "Tamaño"),
    ("Page up", "Página arriba"),
    ("Page down", "Página abajo"),
    ("Find in document", "Buscar en el documento"),
    ("Previous result", "Resultado anterior"),
    ("Next result", "Resultado siguiente"),
    ("Close search", "Cerrar la búsqueda"),
    ("No results", "Sin resultados"),
    ("Highlight", "Resaltar"),
    ("Underline", "Subrayar"),
    ("Strikethrough", "Tachar"),
    ("Add note", "Añadir nota"),
    ("Edited", "Editado"),
    ("Edit", "Editar"),
    ("Note", "Nota"),
    ("PDF", "PDF"),
    ("Rotate page left", "Girar la página a la izquierda"),
    ("Rotate page right", "Girar la página a la derecha"),
    ("Insert pages from file…", "Insertar páginas de un archivo…"),
    ("Delete page", "Eliminar página"),
    ("Can't play this file", "No se puede reproducir este archivo"),
    ("Play", "Reproducir"),
    ("Pause", "Pausa"),
    ("Mute", "Silenciar"),
    ("Turn the sound on", "Activar el sonido"),
    ("Position", "Posición"),
    ("Volume", "Volumen"),
    ("Start", "Inicio"),
    ("End", "Fin"),
    ("Keeps", "Conserva"),
    ("Saved", "Guardado"),
    ("Saving…", "Guardando…"),
    ("Save trimmed copy…", "Guardar copia recortada…"),
    ("Use the time being shown", "Usar el momento que se ve"),
    ("Exact cut (slower)", "Corte exacto (más lento)"),
    (
        "Without it, the video is copied as it is, so it begins on the nearest key frame before the start.",
        "Sin marcarlo, el vídeo se copia tal cual y empieza en el fotograma clave más cercano anterior al inicio.",
    ),
    (
        "Move the handles to choose what to keep.",
        "Mueve los controles para elegir qué conservar.",
    ),
    (
        "Trimming needs ffmpeg, which is not installed.",
        "Para recortar hace falta ffmpeg, que no está instalado.",
    ),
    (
        "Choose another name: a copy can't replace the original.",
        "Elige otro nombre: la copia no puede sustituir al original.",
    ),
    (
        "The video could not be trimmed",
        "No se ha podido recortar el vídeo",
    ),
    ("Can't change the pages", "No se pueden cambiar las páginas"),
    ("Something went wrong", "Algo ha fallado"),
    (
        "Your changes will be lost if you leave without saving.",
        "Tus cambios se perderán si sales sin guardar.",
    ),
    ("Editing pictures", "Edición de imágenes"),
    ("Picture", "Imagen"),
    ("Colour", "Color"),
    ("Apply crop", "Aplicar recorte"),
    ("Rotate left", "Girar a la izquierda"),
    ("Rotate right", "Girar a la derecha"),
    ("Flip horizontally", "Voltear horizontalmente"),
    ("Flip vertically", "Voltear verticalmente"),
    ("Crop", "Recortar"),
    ("Pen", "Lápiz"),
    ("Arrow", "Flecha"),
    ("Box", "Recuadro"),
    ("Oval", "Óvalo"),
    ("Text", "Texto"),
    ("Adjust", "Ajustar"),
    ("Resize", "Cambiar tamaño"),
    ("Brightness", "Brillo"),
    ("Contrast", "Contraste"),
    ("Saturation", "Saturación"),
    ("Reset", "Restablecer"),
    ("Apply", "Aplicar"),
    ("Width", "Ancho"),
    ("Height", "Alto"),
    ("Keep the proportions", "Mantener las proporciones"),
    (
        "This kind of picture can't be written.",
        "Este tipo de imagen no se puede guardar.",
    ),
    ("Nothing to save.", "No hay nada que guardar."),
];

pub const SECTIONS: &[Section] = &[
    (
        "Navigation",
        &[
            ("Previous", "Left"),
            ("Next", "Right"),
            ("Open", "Enter"),
            ("Open file…", "<Control>o"),
            ("Information", "<Control>i"),
            ("Print…", "<Control>p"),
            ("Close", "Space"),
        ],
    ),
    (
        "Image and PDF",
        &[
            ("Zoom in", "Plus"),
            ("Zoom out", "Minus"),
            ("Fit to window", "0"),
            ("Actual size", "1"),
            ("Page down", "PageDown"),
            ("Page up", "PageUp"),
        ],
    ),
    (
        "PDF",
        &[
            ("Find", "<Control>f"),
            ("Sidebar", "F9"),
            ("Copy", "<Control>c"),
            ("Undo", "<Control>z"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
        ],
    ),
    (
        "Editing pictures",
        &[
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
        ],
    ),
    ("Window", &[("Full screen", "F"), ("Slideshow", "F5")]),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

nodalix_base::translation_tests!(
    ES,
    include_str!("main.rs"),
    include_str!("app.rs"),
    include_str!("app/draw.rs"),
    include_str!("document.rs"),
    include_str!("pixels.rs"),
    include_str!("picture.rs"),
    include_str!("photo.rs"),
    include_str!("pdf.rs"),
    include_str!("thumbs.rs"),
    include_str!("media.rs"),
    include_str!("markup.rs"),
    include_str!("fsutil.rs")
);

#[cfg(test)]
mod listed {
    #[test]
    fn what_is_shown_from_a_table_has_spanish_too() {
        let missing = nodalix_base::lacking(nodalix_base::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
        let actions = crate::pdf::PAGE_ACTIONS.iter().map(|(label, ..)| *label);
        let missing = nodalix_base::lacking(actions, super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
