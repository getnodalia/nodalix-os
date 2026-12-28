//! Weather's words: its Spanish and its shortcut list.

pub const ES: &[(&str, &str)] = &[
    ("Weather", "Tiempo"),
    ("Saved forecast", "Previsión guardada"),
    ("Last known location", "Última ubicación conocida"),
    (
        "The forecast for your places, from MET Norway.",
        "La previsión de tus lugares, de MET Norway.",
    ),
    ("My location", "Mi ubicación"),
    ("Add a place", "Añadir un lugar"),
    ("Search a town or city", "Busca un pueblo o ciudad"),
    ("Press Enter to search", "Pulsa Intro para buscar"),
    ("Searching…", "Buscando…"),
    ("Nothing found.", "No se ha encontrado nada."),
    (
        "The place search is switched off.",
        "La búsqueda de lugares está desactivada.",
    ),
    (
        "The place search can't be reached.",
        "No se puede contactar con la búsqueda de lugares.",
    ),
    ("Use my location", "Usar mi ubicación"),
    ("Remove this place", "Quitar este lugar"),
    ("Refresh", "Actualizar"),
    ("Fahrenheit and miles", "Fahrenheit y millas"),
    (
        "Add a town or use your location to see the weather.",
        "Añade un pueblo o usa tu ubicación para ver el tiempo.",
    ),
    ("No places yet", "Aún no hay lugares"),
    ("Finding where you are…", "Buscando dónde estás…"),
    (
        "Your location is not available. Turn on location services in Settings, under Privacy.",
        "Tu ubicación no está disponible. Activa los servicios de ubicación en Ajustes, en Privacidad.",
    ),
    (
        "The weather service is switched off.",
        "El servicio del tiempo está desactivado.",
    ),
    (
        "Can't get the forecast. Check your connection.",
        "No se puede obtener la previsión. Comprueba la conexión.",
    ),
    (
        "No connection: this is the forecast from before.",
        "Sin conexión: esta es la previsión de antes.",
    ),
    ("Updated", "Actualizado"),
    ("Local time", "Hora local"),
    ("Now", "Ahora"),
    ("Today", "Hoy"),
    ("High", "Máx."),
    ("Low", "Mín."),
    ("Next hours", "Próximas horas"),
    ("Coming days", "Próximos días"),
    ("Wind", "Viento"),
    ("Gusts", "Rachas"),
    ("Humidity", "Humedad"),
    ("Pressure", "Presión"),
    ("UV index", "Índice UV"),
    ("With clear sky", "Con cielo despejado"),
    ("Dew point", "Punto de rocío"),
    ("Sunrise", "Amanecer"),
    ("Sunset", "Atardecer"),
    ("Rain today", "Lluvia hoy"),
    ("Feels like", "Sensación térmica"),
    ("Rain from", "Lluvia a partir de las"),
    ("Snow from", "Nieve a partir de las"),
    ("Rain until", "Lluvia hasta las"),
    ("Snow until", "Nieve hasta las"),
    ("Rain for the next hours", "Lluvia en las próximas horas"),
    ("Snow for the next hours", "Nieve en las próximas horas"),
    ("Clear", "Despejado"),
    ("Mostly clear", "Poco nuboso"),
    ("Partly cloudy", "Parcialmente nuboso"),
    ("Cloudy", "Nublado"),
    ("Fog", "Niebla"),
    ("Light rain", "Lluvia débil"),
    ("Rain", "Lluvia"),
    ("Heavy rain", "Lluvia fuerte"),
    ("Sleet", "Aguanieve"),
    ("Snow", "Nieve"),
    ("Thunderstorm", "Tormenta"),
    ("N", "N"),
    ("NE", "NE"),
    ("E", "E"),
    ("SE", "SE"),
    ("S", "S"),
    ("SW", "SO"),
    ("W", "O"),
    ("NW", "NO"),
    ("Menu", "Menú"),
    ("General", "General"),
];

pub fn tr(text: &'static str) -> &'static str {
    nodalix_base::translate(text, ES)
}

pub const SECTIONS: &[nodalix_base::Section] = &[(
    "General",
    &[
        ("Add a place", "<Control>n"),
        ("Use my location", "<Control>l"),
        ("Refresh", "<Control>r"),
        ("Close", "<Control>w"),
    ],
)];

nodalix_base::translation_tests!(
    ES,
    include_str!("app.rs"),
    include_str!("page.rs"),
    include_str!("panel.rs"),
    include_str!("picture.rs"),
    include_str!("search.rs"),
    include_str!("net.rs"),
    include_str!("main.rs"),
);

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcuts_and_compass_are_translated() {
        let mut shown = nodalix_base::texts(super::SECTIONS);
        shown.extend(crate::page::WINDS);
        let missing = nodalix_base::lacking(shown, super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
