//! The monitor's Spanish strings.

const ES: &[(&str, &str)] = &[
    ("System Monitor", "Monitor del sistema"),
    ("Processes", "Procesos"),
    ("Resources", "Recursos"),
    ("File systems", "Sistemas de archivos"),
    ("Search processes", "Buscar procesos"),
    ("End process", "Terminar proceso"),
    ("Force quit", "Forzar cierre"),
    (
        "Close search or selection",
        "Cerrar la búsqueda o la selección",
    ),
    (
        "This system has no swap",
        "Este sistema no tiene intercambio",
    ),
    ("Copy ID", "Copiar ID"),
    ("Copy command", "Copiar comando"),
    ("Stop", "Detener"),
    ("Continue", "Continuar"),
    ("Name", "Nombre"),
    ("User", "Usuario"),
    ("% CPU", "% CPU"),
    ("Memory", "Memoria"),
    ("ID", "ID"),
    ("Threads", "Hilos"),
    ("State", "Estado"),
    ("CPU", "CPU"),
    ("Swap", "Intercambio"),
    ("Network", "Red"),
    ("Download", "Descarga"),
    ("Upload", "Subida"),
    ("Disk", "Disco"),
    ("Read", "Lectura"),
    ("Write", "Escritura"),
    ("Cores", "Núcleos"),
    ("of", "de"),
    ("Used", "Usado"),
    ("Free", "Libre"),
    ("No size limit", "Sin límite de tamaño"),
    ("Running", "En ejecución"),
    ("Sleeping", "Durmiendo"),
    ("Waiting for disk", "Esperando al disco"),
    ("Zombie", "Zombi"),
    ("Stopped", "Detenido"),
    ("Idle", "Inactivo"),
    ("Unknown", "Desconocido"),
    (
        "No mounted file systems",
        "No hay sistemas de archivos montados",
    ),
    (
        "A system monitor for Nodalix.",
        "Un monitor del sistema para Nodalix.",
    ),
    ("More actions", "Más acciones"),
    ("Column width", "Ancho de columna"),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

nodalix_base::translation_tests!(
    ES,
    include_str!("app.rs"),
    include_str!("disks.rs"),
    include_str!("processes.rs"),
    include_str!("resources.rs"),
    include_str!("main.rs"),
);
