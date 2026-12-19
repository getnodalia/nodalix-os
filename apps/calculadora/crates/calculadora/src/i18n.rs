//! The calculator's Spanish strings.

pub(crate) const ES: &[(&str, &str)] = &[
    ("Calculator", "Calculadora"),
    ("History", "Historial"),
    ("Scientific", "Científica"),
    ("Degrees", "Grados"),
    ("Radians", "Radianes"),
    ("Clear history", "Borrar el historial"),
    ("No calculations yet", "Todavía no hay cálculos"),
    ("Copy result", "Copiar resultado"),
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
];

/// The text in the user's language.
pub fn tr(text: &'static str) -> &'static str {
    nodalix_ui::translate(text, ES)
}

nodalix_ui::translation_tests!(ES, include_str!("main.rs"));
