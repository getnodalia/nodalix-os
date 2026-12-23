//! Calendar's words: its Spanish, its shortcut list and About.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::ICON;

pub const ES: &[(&str, &str)] = &[
    ("Calendar", "Calendario"),
    (
        "Your events and appointments for Nodalix.",
        "Tus eventos y citas para Nodalix.",
    ),
    ("Calendars", "Calendarios"),
    ("Today", "Hoy"),
    ("Previous", "Anterior"),
    ("Previous month", "Mes anterior"),
    ("Next month", "Mes siguiente"),
    ("Next", "Siguiente"),
    ("Day", "Día"),
    ("Week", "Semana"),
    ("Month", "Mes"),
    ("New event", "Nuevo evento"),
    ("Event", "Evento"),
    ("Search", "Buscar"),
    (
        "New event. Try “Lunch with Ana friday at 14:00”",
        "Evento nuevo. Prueba «Comida con Ana el viernes a las 14:00»",
    ),
    ("Quick event", "Evento rápido"),
    ("Search events", "Buscar eventos"),
    ("No events found.", "No se han encontrado eventos."),
    ("New calendar", "Nuevo calendario"),
    ("Edit calendar", "Editar el calendario"),
    ("Delete calendar", "Eliminar el calendario"),
    ("Week starts on Monday", "La semana empieza el lunes"),
    ("Refresh", "Actualizar"),
    ("Import", "Importar"),
    ("Untitled event", "Evento sin título"),
    ("more", "más"),
    (
        "Can't read your calendars",
        "No se pueden leer los calendarios",
    ),
    ("Can't save the change", "No se puede guardar el cambio"),
    ("Can't add an event", "No se puede añadir el evento"),
    (
        "There is no calendar here that can be written to.",
        "Aquí no hay ningún calendario en el que se pueda escribir.",
    ),
    (
        "This calendar can only be read.",
        "Este calendario es de solo lectura.",
    ),
    ("Create", "Crear"),
    ("Delete", "Eliminar"),
    (
        "The calendar and its events are deleted.",
        "Se eliminan el calendario y sus eventos.",
    ),
    ("This event repeats", "Este evento se repite"),
    (
        "Change only this one, or every one?",
        "¿Cambiar solo este o todos?",
    ),
    (
        "Delete only this one, or every one?",
        "¿Eliminar solo este o todos?",
    ),
    ("Only this one", "Solo este"),
    ("All events", "Todos"),
    ("Can't read this file", "No se puede leer este archivo"),
    ("It has no events.", "No tiene eventos."),
    (
        "Add its events to the calendar?",
        "¿Añadir sus eventos al calendario?",
    ),
    ("Events in the file:", "Eventos en el archivo:"),
    ("Title", "Título"),
    ("Location", "Lugar"),
    ("All day", "Todo el día"),
    ("Starts", "Empieza"),
    ("Ends", "Termina"),
    ("Repeats", "Se repite"),
    ("Never", "Nunca"),
    ("Every day", "Cada día"),
    ("Every week", "Cada semana"),
    ("Every month", "Cada mes"),
    ("Every year", "Cada año"),
    ("Custom", "Personalizado"),
    ("Alert", "Aviso"),
    ("None", "Ninguno"),
    ("At the time of the event", "A la hora del evento"),
    ("5 minutes before", "5 minutos antes"),
    ("10 minutes before", "10 minutos antes"),
    ("30 minutes before", "30 minutos antes"),
    ("1 hour before", "1 hora antes"),
    ("1 day before", "1 día antes"),
    ("minutes before", "minutos antes"),
    ("Notes", "Notas"),
    ("Add", "Añadir"),
    ("General", "General"),
    ("Go", "Ir"),
    ("Day view", "Vista de día"),
    ("Week view", "Vista de semana"),
    ("Month view", "Vista de mes"),
];

pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

const SECTIONS: &[nodalix_ui::Section] = &[
    (
        "General",
        &[
            ("New event", "<Control>n"),
            ("Quick event", "<Control><Shift>n"),
            ("Search", "<Control>f"),
            ("Refresh", "<Control>r"),
            ("Sidebar", "F9"),
            ("Close", "<Control>w"),
        ],
    ),
    (
        "Go",
        &[
            ("Today", "<Control>t"),
            ("Previous", "<Alt>Left"),
            ("Next", "<Alt>Right"),
            ("Day view", "<Control>1"),
            ("Week view", "<Control>2"),
            ("Month view", "<Control>3"),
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
        tr("Calendar"),
        tr("Your events and appointments for Nodalix."),
        env!("CARGO_PKG_VERSION"),
    );
}

nodalix_ui::translation_tests!(
    ES,
    include_str!("window.rs"),
    include_str!("editor.rs"),
    include_str!("month.rs"),
    include_str!("week.rs"),
    include_str!("mini.rs"),
    include_str!("i18n.rs"),
);

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcut_list_is_translated() {
        let missing = nodalix_ui::lacking(nodalix_ui::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
