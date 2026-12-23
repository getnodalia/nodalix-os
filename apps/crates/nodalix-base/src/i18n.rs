//! The words every app has: written once here, so that each app's own table holds only what is
//! its own. Also the checks the apps' tests share, so that a string without a translation is a
//! failing test and not a surprise in Spanish.

/// Spanish for the texts that more than one app uses.
pub const COMMON_ES: &[(&str, &str)] = &[
    ("About", "Acerca de"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Cancel", "Cancelar"),
    ("Close", "Cerrar"),
    ("Open", "Abrir"),
    ("Save", "Guardar"),
    ("Copy", "Copiar"),
    ("Paste", "Pegar"),
    ("Select all", "Seleccionar todo"),
    ("Find", "Buscar"),
    ("Window", "Ventana"),
    ("View", "Ver"),
    ("New window", "Nueva ventana"),
    ("Zoom in", "Acercar"),
    ("Zoom out", "Alejar"),
    ("Actual size", "Tamaño real"),
    ("Full screen", "Pantalla completa"),
    ("Show in folder", "Mostrar en la carpeta"),
    ("Loading…", "Cargando…"),
    ("Save as…", "Guardar como…"),
    ("OK", "Aceptar"),
    ("Discard", "Descartar"),
    ("Save changes?", "¿Guardar los cambios?"),
    ("Can't save this file", "No se puede guardar este archivo"),
    ("Undo", "Deshacer"),
    ("Redo", "Rehacer"),
    ("Sidebar", "Barra lateral"),
    ("Print…", "Imprimir…"),
    ("Can't print", "No se puede imprimir"),
    ("Command palette", "Paleta de comandos"),
    ("Search actions…", "Buscar acciones…"),
    ("No actions found", "No se encontró ninguna acción"),
];

/// The Spanish for `text` in `common` or `es`, in that order of preference: the app's own table
/// wins.
pub(crate) fn lookup(
    text: &'static str,
    es: &[(&'static str, &'static str)],
) -> Option<&'static str> {
    es.iter()
        .chain(COMMON_ES.iter())
        .find(|(en, _)| *en == text)
        .map(|(_, es)| *es)
}

/// The texts in `sources` (the source code of an app) that are passed to `tr("…")` and have no
/// Spanish in `es` or in the common table. For the apps' tests.
pub fn untranslated(sources: &[&str], es: &[(&'static str, &'static str)]) -> Vec<String> {
    let mut missing = Vec::new();
    for source in sources {
        for call in source.split("tr(\"").skip(1) {
            let Some(end) = call.find("\")") else {
                continue;
            };
            let text = &call[..end];
            if !es.iter().chain(COMMON_ES.iter()).any(|(en, _)| *en == text) {
                missing.push(text.to_string());
            }
        }
    }
    missing
}

/// The texts of `texts` that have no Spanish. For the apps' tests, to check what is written as
/// data (the shortcut lists) rather than as `tr("…")` calls.
pub fn lacking<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    es: &[(&'static str, &'static str)],
) -> Vec<String> {
    texts
        .into_iter()
        .filter(|t| !es.iter().chain(COMMON_ES.iter()).any(|(en, _)| en == t))
        .map(str::to_string)
        .collect()
}

/// The entries of `es` that are listed twice, or that the common table already has.
pub fn redundant(es: &[(&'static str, &'static str)]) -> Vec<&'static str> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (en, _) in es {
        if !seen.insert(*en) || COMMON_ES.iter().any(|(c, _)| c == en) {
            out.push(*en);
        }
    }
    out
}

/// Adds the two tests every app's catalog needs: each `tr("…")` in the given sources has a
/// Spanish line, and nothing is listed twice or repeats the common table.
///
/// ```ignore
/// nodalix_base::translation_tests!(ES, include_str!("main.rs"), include_str!("window.rs"));
/// ```
#[macro_export]
macro_rules! translation_tests {
    ($table:ident, $($source:expr),+ $(,)?) => {
        #[cfg(test)]
        mod translation_tests {
            #[test]
            fn every_string_is_translated() {
                let missing = $crate::untranslated(&[$($source),+], super::$table);
                assert!(missing.is_empty(), "no Spanish for {missing:?}");
            }

            #[test]
            fn nothing_is_listed_twice() {
                let twice = $crate::redundant(super::$table);
                assert!(twice.is_empty(), "listed twice, or already common: {twice:?}");
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_table_has_no_repeats() {
        assert!(redundant(&[]).is_empty());
        let mut seen = std::collections::HashSet::new();
        for (en, _) in COMMON_ES {
            assert!(seen.insert(*en), "{en} is listed twice");
        }
    }

    #[test]
    fn the_app_table_wins_and_the_common_one_fills_in() {
        let es = [("Open", "Abrir archivo")];
        assert_eq!(lookup("Open", &es), Some("Abrir archivo"));
        assert_eq!(lookup("Close", &es), Some("Cerrar"));
        assert_eq!(lookup("Unheard of", &es), None);
    }

    #[test]
    fn the_checks_find_what_is_missing() {
        let es = [("Mine", "Mío")];
        assert_eq!(
            untranslated(&[r#"tr("Mine") tr("Close") tr("Nope")"#], &es),
            vec!["Nope".to_string()]
        );
        assert_eq!(
            lacking(["Mine", "Cancel", "Zip"], &es),
            vec!["Zip".to_string()]
        );
        assert_eq!(
            redundant(&[("A", "a"), ("A", "b"), ("Close", "Cerrar")]),
            vec!["A", "Close"]
        );
    }
}
