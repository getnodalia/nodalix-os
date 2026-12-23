//! Maps' words: its Spanish, its shortcut list and About.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::ICON;

pub const ES: &[(&str, &str)] = &[
    ("Maps", "Mapas"),
    (
        "Places and routes on OpenStreetMap.",
        "Lugares y rutas sobre OpenStreetMap.",
    ),
    ("Search places", "Buscar lugares"),
    ("Saved places", "Lugares guardados"),
    ("Recent", "Recientes"),
    ("Clear list", "Vaciar la lista"),
    ("Copy directions", "Copiar la ruta"),
    (
        "Search for a place, or right-click the map to see what is there.",
        "Busca un lugar o haz clic derecho en el mapa para ver qué hay ahí.",
    ),
    ("Results", "Resultados"),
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
    ("The map is switched off.", "El mapa está desactivado."),
    ("Dropped pin", "Punto marcado"),
    ("Back", "Atrás"),
    ("Directions", "Cómo llegar"),
    ("Save place", "Guardar lugar"),
    ("Remove from saved", "Quitar de guardados"),
    ("Copy link", "Copiar enlace"),
    ("From", "Desde"),
    ("To", "Hasta"),
    ("My location", "Mi ubicación"),
    ("Swap", "Intercambiar"),
    ("By car", "En coche"),
    ("By bike", "En bici"),
    ("On foot", "A pie"),
    ("Choose the start", "Elige el origen"),
    ("Choose the destination", "Elige el destino"),
    (
        "Write where to go and press Enter.",
        "Escribe adónde ir y pulsa Intro.",
    ),
    ("Working out the route…", "Calculando la ruta…"),
    ("There is no route between these places.", "No hay ruta entre estos lugares."),
    (
        "Routes are switched off.",
        "Las rutas están desactivadas.",
    ),
    (
        "The route service can't be reached.",
        "No se puede contactar con el servicio de rutas.",
    ),
    ("Finding where you are…", "Buscando dónde estás…"),
    (
        "Your location is not available. Turn on location services in Settings, under Privacy.",
        "Tu ubicación no está disponible. Activa los servicios de ubicación en Ajustes, en Privacidad.",
    ),
    ("Routes: OSRM, FOSSGIS", "Rutas: OSRM, FOSSGIS"),
    ("Show my location", "Mostrar mi ubicación"),
    ("General", "General"),
];

pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

const SECTIONS: &[nodalix_ui::Section] = &[(
    "General",
    &[
        ("Search places", "<Control>f"),
        ("Show my location", "<Control>l"),
        ("Directions", "<Control>d"),
        ("Print…", "<Control>p"),
        ("Zoom in", "<Control>plus"),
        ("Zoom out", "<Control>minus"),
        ("Back", "Escape"),
        ("Close", "<Control>w"),
    ],
)];

pub fn shortcuts(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::shortcuts(parent, tr, SECTIONS);
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::about(
        parent,
        ICON,
        tr("Maps"),
        tr("Places and routes on OpenStreetMap."),
        env!("CARGO_PKG_VERSION"),
    );
}

nodalix_ui::translation_tests!(
    ES,
    include_str!("window.rs"),
    include_str!("map.rs"),
    include_str!("i18n.rs"),
);

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcuts_are_translated() {
        let missing = nodalix_ui::lacking(nodalix_ui::texts(super::SECTIONS), super::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
