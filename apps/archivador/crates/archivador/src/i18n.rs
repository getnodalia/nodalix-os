//! Archivador's Spanish strings.

const ES: &[(&str, &str)] = &[
    (
        "Not mounted. Click to mount",
        "Sin montar. Pulsa para montarlo",
    ),
    ("Can't mount {}", "No se puede montar {}"),
    ("Copying {}…", "Copiando {}…"),
    ("Moving {}…", "Moviendo {}…"),
    ("Moving {} to the trash…", "Moviendo {} a la papelera…"),
    ("Deleting {}…", "Borrando {}…"),
    ("Extracting {}…", "Extrayendo {}…"),
    ("Compressing into “{}”…", "Comprimiendo en «{}»…"),
    ("Restoring…", "Restaurando…"),
    ("Emptying the trash…", "Vaciando la papelera…"),
    ("Undoing…", "Deshaciendo…"),
    ("Redoing…", "Rehaciendo…"),
    ("Undo", "Deshacer"),
    ("Redo", "Rehacer"),
    ("Compress…", "Comprimir…"),
    ("Compress", "Comprimir"),
    ("Extract here", "Extraer aquí"),
    ("Archive", "Archivo comprimido"),
    ("In subfolders", "En subcarpetas"),
    ("Searching…", "Buscando…"),
    ("The first {}", "Los primeros {}"),
    ("Files", "Archivos"),
    ("Home", "Carpeta personal"),
    ("Desktop", "Escritorio"),
    ("Documents", "Documentos"),
    ("Downloads", "Descargas"),
    ("Music", "Música"),
    ("Pictures", "Imágenes"),
    ("Videos", "Vídeos"),
    ("Trash", "Papelera"),
    ("Recent", "Recientes"),
    ("Customize folder…", "Personalizar carpeta…"),
    ("Customize folder", "Personalizar carpeta"),
    ("Choose image…", "Elegir imagen…"),
    ("Images", "Imágenes"),
    ("Reset", "Restablecer"),
    ("Teal", "Turquesa"),
    ("Blue", "Azul"),
    ("Violet", "Violeta"),
    ("Pink", "Rosa"),
    ("Red", "Rojo"),
    ("Orange", "Naranja"),
    ("Yellow", "Amarillo"),
    ("Green", "Verde"),
    ("Graphite", "Grafito"),
    ("No recent files", "No hay archivos recientes"),
    ("Loading…", "Cargando…"),
    ("Can't read this folder", "No se puede leer esta carpeta"),
    ("Loading recent files…", "Cargando archivos recientes…"),
    (
        "Can't read the recent files",
        "No se pueden leer los archivos recientes",
    ),
    ("Favorites", "Favoritos"),
    ("Add to Favorites", "Añadir a Favoritos"),
    ("Remove from Favorites", "Quitar de Favoritos"),
    ("Added to Favorites", "Añadida a Favoritos"),
    ("Removed from Favorites", "Quitada de Favoritos"),
    ("Network", "Red"),
    ("Connect to a server…", "Conectar con un servidor…"),
    ("Add server…", "Añadir servidor…"),
    ("Connect to a server", "Conectar con un servidor"),
    (
        "Type the address, like smb://server/share, sftp://host or ftp://host.",
        "Escribe la dirección, como smb://servidor/recurso, sftp://equipo o ftp://equipo.",
    ),
    ("Connect", "Conectar"),
    ("Can't browse {}", "No se puede explorar {}"),
    ("Devices", "Dispositivos"),
    ("Back", "Atrás"),
    ("Forward", "Adelante"),
    ("Parent folder", "Carpeta superior"),
    ("Search", "Buscar"),
    ("Search in this folder", "Buscar en esta carpeta"),
    ("Show as a grid", "Ver como cuadrícula"),
    ("Show as a list", "Ver como lista"),
    ("Show in columns", "Ver en columnas"),
    ("Cloud", "Nube"),
    ("Preferences", "Preferencias"),
    ("Style", "Estilo"),
    ("Appearance", "Apariencia"),
    ("Follow the system", "Seguir el sistema"),
    ("Light", "Claro"),
    ("Dark", "Oscuro"),
    ("Show files as", "Ver los archivos como"),
    ("List", "Lista"),
    ("Grid", "Cuadrícula"),
    ("Columns", "Columnas"),
    ("View", "Vista"),
    ("Show the file system", "Mostrar el sistema de archivos"),
    (
        "The accounts you connect show up in the sidebar with their own icon.",
        "Las cuentas que conectes aparecen en la barra lateral con su propio icono.",
    ),
    ("Connected", "Conectada"),
    ("Not connected", "Sin conexión"),
    (
        "Set up a cloud account…",
        "Configurar una cuenta en la nube…",
    ),
    ("Add or manage accounts…", "Añadir o gestionar cuentas…"),
    ("Can't open Settings", "No se puede abrir Ajustes"),
    ("Show the folders above", "Mostrar las carpetas de arriba"),
    ("Applications", "Aplicaciones"),
    (
        "Not connected. Click to connect",
        "Sin conexión. Pulsa para conectar",
    ),
    ("Can't connect {}", "No se puede conectar {}"),
    ("Can't disconnect {}", "No se puede desconectar {}"),
    ("Disconnect", "Desconectar"),
    ("New folder", "Carpeta nueva"),
    ("Untitled folder", "Carpeta sin título"),
    ("Open", "Abrir"),
    ("Copy", "Copiar"),
    ("Copy location", "Copiar ubicación"),
    ("Location copied", "Ubicación copiada"),
    ("Cut", "Cortar"),
    ("Paste", "Pegar"),
    ("Rename…", "Cambiar nombre…"),
    ("Rename", "Cambiar nombre"),
    ("Move to the trash", "Mover a la papelera"),
    ("Delete permanently…", "Eliminar para siempre…"),
    ("Delete permanently", "Eliminar para siempre"),
    ("Restore", "Restaurar"),
    ("Empty the trash…", "Vaciar la papelera…"),
    ("Empty the trash", "Vaciar la papelera"),
    ("Select all", "Seleccionar todo"),
    ("Send with LocalSend…", "Enviar con LocalSend…"),
    ("Send with LocalSend", "Enviar con LocalSend"),
    ("Refresh", "Actualizar"),
    ("New tab", "Pestaña nueva"),
    ("Close tab", "Cerrar pestaña"),
    ("Split view", "Vista dividida"),
    ("Open in new tab", "Abrir en una pestaña nueva"),
    ("Sort by", "Ordenar por"),
    ("Name", "Nombre"),
    ("Modified", "Modificado"),
    ("Size", "Tamaño"),
    ("Type", "Tipo"),
    ("Reverse order", "Orden inverso"),
    ("Show hidden files", "Mostrar archivos ocultos"),
    ("About", "Acerca de"),
    ("Cancel", "Cancelar"),
    ("Create", "Crear"),
    ("Delete", "Eliminar"),
    ("This folder is empty", "Esta carpeta está vacía"),
    ("The trash is empty", "La papelera está vacía"),
    (
        "Nothing matches your search",
        "Nada coincide con tu búsqueda",
    ),
    ("Can't open this folder", "No se puede abrir esta carpeta"),
    ("Can't open this file", "No se puede abrir este archivo"),
    ("Move to the trash?", "¿Mover a la papelera?"),
    (
        "It can't be moved to the trash",
        "No se puede mover a la papelera",
    ),
    (
        "It will be deleted for good. This can't be undone.",
        "Se eliminará para siempre. No se puede deshacer.",
    ),
    (
        "Everything in the trash will be deleted for good.",
        "Todo lo de la papelera se eliminará para siempre.",
    ),
    ("Nearby devices", "Dispositivos cercanos"),
    ("No devices nearby", "No hay dispositivos cerca"),
    (
        "Open LocalSend on the other device, or switch it on in Settings.",
        "Abre LocalSend en el otro dispositivo, o actívalo en Ajustes.",
    ),
    (
        "Switch LocalSend on in Settings.",
        "Activa LocalSend en Ajustes.",
    ),
    ("LocalSend isn't running", "LocalSend no está en ejecución"),
    (
        "Archivador, the Nodalix file manager.",
        "Archivador, el gestor de archivos de Nodalix.",
    ),
    ("Close", "Cerrar"),
    ("More information", "Más información"),
    ("Navigation", "Navegación"),
    ("Type a location", "Escribir una ubicación"),
    ("Tabs and window", "Pestañas y ventana"),
    ("Next tab", "Pestaña siguiente"),
    ("Previous tab", "Pestaña anterior"),
    ("General", "General"),
    ("Dates", "Fechas"),
    ("Created", "Creado"),
    ("Owner", "Propietario"),
    ("Group", "Grupo"),
    ("Others", "Los demás"),
    ("Read and write", "Lectura y escritura"),
    ("Read only", "Solo lectura"),
    ("Write only", "Solo escritura"),
    ("No access", "Sin acceso"),
    ("Recommended", "Recomendadas"),
    ("Other applications", "Otras aplicaciones"),
    ("Default", "Predeterminada"),
    (
        "No applications found",
        "No se ha encontrado ninguna aplicación",
    ),
    ("New text file", "Archivo de texto nuevo"),
    ("Untitled document", "Documento sin título"),
    ("Duplicate", "Duplicar"),
    ("copy", "copia"),
    ("Main menu", "Menú principal"),
    ("Open With", "Abrir con"),
    ("Password needed", "Hace falta una contraseña"),
    ("Connect anonymously", "Conectar de forma anónima"),
    ("User", "Usuario"),
    ("Domain", "Dominio"),
    ("Password", "Contraseña"),
    ("Remember password", "Recordar la contraseña"),
    ("Open in Terminal", "Abrir en la terminal"),
    ("Can't open the terminal", "No se puede abrir la terminal"),
    ("Open With…", "Abrir con…"),
    ("Preview", "Vista previa"),
    (
        "Can't open the preview",
        "No se puede abrir la vista previa",
    ),
    ("Folder", "Carpeta"),
    ("Location", "Ubicación"),
    ("Accessed", "Último acceso"),
    ("Permissions", "Permisos"),
    ("Calculating…", "Calculando…"),
    ("{} files", "{} archivos"),
    ("Eject", "Expulsar"),
    ("Can't unmount {}", "No se puede desmontar {}"),
    ("{} found", "{} encontrados"),
    ("{} selected", "{} seleccionados"),
    ("Can't open {}", "No se puede abrir {}"),
    ("Moved {} to the trash", "{} movidos a la papelera"),
    ("Deleted {}", "{} eliminados"),
    ("Restored {}", "{} restaurados"),
    ("Select a folder", "Elegir una carpeta"),
    ("Open files", "Abrir archivos"),
    ("Open a file", "Abrir un archivo"),
    ("Save a file", "Guardar un archivo"),
    ("Save files", "Guardar archivos"),
    ("Kind of file", "Tipo de archivo"),
    ("Select", "Seleccionar"),
    ("Save", "Guardar"),
    ("Replace {}?", "¿Reemplazar {}?"),
    (
        "A file with this name is already there. Its contents will be lost.",
        "Ya hay un archivo con este nombre. Se perderá su contenido.",
    ),
    ("Replace", "Reemplazar"),
    ("Sending to {}…", "Enviando a {}…"),
];

/// The keyboard shortcuts by section, as the list shows them (`main.rs` sets them).
pub const SECTIONS: &[nodalix_base::Section] = &[
    (
        "Navigation",
        &[
            ("Back", "<Alt>Left"),
            ("Forward", "<Alt>Right"),
            ("Parent folder", "<Alt>Up"),
            ("Home", "<Alt>Home"),
            ("Type a location", "<Control>L"),
            ("Search", "<Control>F"),
            ("Refresh", "F5"),
        ],
    ),
    (
        "Files",
        &[
            ("Open", "<Control>O"),
            ("Preview", "Space"),
            ("More information", "<Alt>Enter"),
            ("New folder", "<Control><Shift>N"),
            ("Rename", "F2"),
            ("Duplicate", "<Control>D"),
            ("Copy", "<Control>C"),
            ("Cut", "<Control>X"),
            ("Paste", "<Control>V"),
            ("Undo", "<Control>Z"),
            ("Redo", "<Control><Shift>Z"),
            ("Copy location", "<Control><Shift>C"),
            ("Select all", "<Control>A"),
            ("Move to the trash", "Delete"),
            ("Delete permanently", "<Shift>Delete"),
        ],
    ),
    (
        "View",
        &[
            ("List", "<Control>1"),
            ("Grid", "<Control>2"),
            ("Columns", "<Control>3"),
            ("Show hidden files", "<Control>H"),
            ("Split view", "F3"),
        ],
    ),
    (
        "Tabs and window",
        &[
            ("New tab", "<Control>T"),
            ("Open in new tab", "<Control>Enter"),
            ("Next tab", "<Control>Tab"),
            ("Previous tab", "<Control><Shift>Tab"),
            ("Close tab", "<Control>W"),
            ("Preferences", "<Control>Comma"),
            ("Keyboard shortcuts", "<Control>Questionmark"),
        ],
    ),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

/// `Moved 3 items to the trash` and the like: the count and its noun in the user's language.
pub fn items(n: usize) -> String {
    match (nodalix_base::spanish(), n) {
        (true, 1) => "1 elemento".into(),
        (true, n) => format!("{n} elementos"),
        (false, 1) => "1 item".into(),
        (false, n) => format!("{n} items"),
    }
}

/// `3 items selected`: in Spanish the participle agrees with one or several.
pub fn chosen(n: usize) -> String {
    if nodalix_base::spanish() && n == 1 {
        "1 elemento seleccionado".into()
    } else {
        fmt("{} selected", &items(n))
    }
}

/// `3 items found`, with the same agreement.
pub fn found(n: usize) -> String {
    if nodalix_base::spanish() && n == 1 {
        "1 elemento encontrado".into()
    } else {
        fmt("{} found", &items(n))
    }
}

/// Message templates, filled by the caller. `{}` is replaced by the first argument.
pub fn fmt(text: &'static str, arg: &str) -> String {
    tr(text).replacen("{}", arg, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_is_translated() {
        let missing = nodalix_base::lacking(nodalix_base::texts(SECTIONS), ES);
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn spanish_strings_are_not_empty_or_repeated() {
        let mut seen = std::collections::HashSet::new();
        for (en, es) in ES {
            assert!(!en.is_empty() && !es.is_empty());
            assert!(seen.insert(*en), "{en} is listed twice");
        }
    }
}
