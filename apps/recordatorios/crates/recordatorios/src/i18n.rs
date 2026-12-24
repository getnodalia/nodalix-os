//! Reminders' words: its Spanish and its shortcut list.

pub const ES: &[(&str, &str)] = &[
    ("Reminders", "Recordatorios"),
    ("Reminder", "Recordatorio"),
    (
        "Lists of things to do for Nodalix.",
        "Listas de cosas por hacer para Nodalix.",
    ),
    ("Today", "Hoy"),
    ("Tomorrow", "Mañana"),
    ("Scheduled", "Programados"),
    ("All", "Todos"),
    ("Flagged", "Marcados"),
    ("Flag", "Marcar"),
    ("Completed", "Completados"),
    ("My lists", "Mis listas"),
    ("New reminder", "Nuevo recordatorio"),
    ("New list", "Nueva lista"),
    ("Edit list", "Editar la lista"),
    ("Delete list", "Eliminar la lista"),
    ("Show completed", "Mostrar completados"),
    ("Refresh", "Actualizar"),
    (
        "New reminder. Try “Call Ana friday at 18:00”",
        "Nuevo recordatorio. Prueba «Llamar a Ana el viernes a las 18:00»",
    ),
    (
        "Can't read your reminders",
        "No se pueden leer los recordatorios",
    ),
    ("Nothing here.", "No hay nada."),
    ("Repeats", "Se repite"),
    ("Never", "Nunca"),
    ("Every day", "Cada día"),
    ("Every week", "Cada semana"),
    ("Every month", "Cada mes"),
    ("Every year", "Cada año"),
    ("Custom", "Personalizado"),
    ("Can't add a reminder", "No se puede añadir el recordatorio"),
    (
        "There is no list here that can be written to.",
        "Aquí no hay ninguna lista en la que se pueda escribir.",
    ),
    ("Create", "Crear"),
    (
        "The list and its reminders are deleted.",
        "Se eliminan la lista y sus recordatorios.",
    ),
    ("Delete", "Eliminar"),
    ("Can't save the change", "No se puede guardar el cambio"),
    ("Title", "Título"),
    ("Notes", "Notas"),
    ("Menu", "Menú"),
    ("Name", "Nombre"),
    ("On a day", "Un día concreto"),
    ("Date", "Fecha"),
    ("At a time", "A una hora"),
    ("Time", "Hora"),
    ("List", "Lista"),
    ("General", "General"),
];

pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

pub const SECTIONS: &[nodalix_base::Section] = &[(
    "General",
    &[
        ("New reminder", "<Control>n"),
        ("New list", "<Control><Shift>n"),
        ("Show completed", "<Control>h"),
        ("Refresh", "<Control>r"),
        ("Close", "<Control>w"),
    ],
)];

nodalix_base::translation_tests!(
    ES,
    include_str!("app.rs"),
    include_str!("sheets.rs"),
    include_str!("main.rs"),
);

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcuts_and_cards_are_translated() {
        let missing = nodalix_base::lacking(nodalix_base::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
        let cards = ["Today", "Scheduled", "All", "Flagged", "Completed"];
        let missing = nodalix_base::lacking(cards, super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
