//! The calculator's Spanish strings.

const ES: &[(&str, &str)] = &[
    ("Calculator", "Calculadora"),
    ("History", "Historial"),
    ("Scientific", "Científica"),
    ("Degrees", "Grados"),
    ("Radians", "Radianes"),
    ("Clear history", "Borrar el historial"),
    ("No calculations yet", "Todavía no hay cálculos"),
    ("Copy result", "Copiar resultado"),
    ("About", "Acerca de"),
    ("Keyboard shortcuts", "Atajos de teclado"),
    ("Clear", "Borrar"),
    ("Delete", "Suprimir"),
    ("Not a valid expression", "Expresión no válida"),
    ("Cannot divide by zero", "No se puede dividir entre cero"),
    ("Not defined for this value", "No definido para este valor"),
    (
        "The result is too large",
        "El resultado es demasiado grande",
    ),
    (
        "The expression is too long",
        "La expresión es demasiado larga",
    ),
    (
        "Too many nested parentheses",
        "Demasiados paréntesis anidados",
    ),
    ("A calculator for Nodalix.", "Una calculadora para Nodalix."),
    ("Calculate", "Calcular"),
    ("Last answer", "Última respuesta"),
    ("Copied", "Copiado"),
    ("Show or hide the history", "Mostrar u ocultar el historial"),
    ("Editing", "Edición"),
    ("Window", "Ventana"),
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `tr("…")` in the app's source has a Spanish line.
    #[test]
    fn every_string_is_translated() {
        let mut missing = Vec::new();
        for call in include_str!("main.rs").split("tr(\"").skip(1) {
            let Some(end) = call.find("\")") else {
                continue;
            };
            let text = &call[..end];
            if !ES.iter().any(|(en, _)| *en == text) {
                missing.push(text.to_string());
            }
        }
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }

    #[test]
    fn no_string_is_listed_twice() {
        let mut seen = std::collections::HashSet::new();
        for (en, _) in ES {
            assert!(seen.insert(*en), "{en} is listed twice");
        }
    }
}
