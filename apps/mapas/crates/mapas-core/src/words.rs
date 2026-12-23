//! Distances, durations and turn instructions, in English and Spanish.

use crate::route::{Route, Step, Turn};

/// `850 m`, `3,4 km`, `120 km`; feet and miles when `imperial`.
pub fn distance(metres: f64, imperial: bool, spanish: bool) -> String {
    let text = if imperial {
        let miles = metres / 1609.344;
        if miles < 0.19 {
            format!("{:.0} ft", (metres * 3.280_84 / 10.0).round() * 10.0)
        } else if miles < 10.0 {
            format!("{miles:.1} mi")
        } else {
            format!("{miles:.0} mi")
        }
    } else if metres < 995.0 {
        format!("{:.0} m", (metres / 10.0).round() * 10.0)
    } else if metres < 99_950.0 {
        format!("{:.1} km", metres / 1000.0)
    } else {
        format!("{:.0} km", metres / 1000.0)
    };
    if spanish {
        text.replace('.', ",")
    } else {
        text
    }
}

/// `45 min`, `2 h 05 min`.
pub fn duration(seconds: f64) -> String {
    // A route is days long at most.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let minutes = (seconds / 60.0).round().max(1.0) as u64;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    }
}

/// What to do at a step, naming the street where there is one.
pub fn instruction(step: &Step, spanish: bool) -> String {
    let say = |en: &str, es: &str| if spanish { es } else { en }.to_string();
    let what = match step.turn {
        Turn::Depart => say("Set off", "Sal"),
        Turn::Arrive => return say("You have arrived", "Has llegado"),
        Turn::Straight => say("Continue", "Continúa"),
        Turn::Left => say("Turn left", "Gira a la izquierda"),
        Turn::Right => say("Turn right", "Gira a la derecha"),
        Turn::SlightLeft => say("Bear left", "Gira ligeramente a la izquierda"),
        Turn::SlightRight => say("Bear right", "Gira ligeramente a la derecha"),
        Turn::SharpLeft => say("Turn sharply left", "Gira cerrado a la izquierda"),
        Turn::SharpRight => say("Turn sharply right", "Gira cerrado a la derecha"),
        Turn::Back => say("Turn back", "Da la vuelta"),
        Turn::Roundabout(None) => say("Go through the roundabout", "Toma la rotonda"),
        Turn::Roundabout(Some(exit)) => {
            if spanish {
                format!("En la rotonda, toma la salida {exit}")
            } else {
                format!("At the roundabout, take exit {exit}")
            }
        }
    };
    if step.street.is_empty() {
        return what;
    }
    let onto = match step.turn {
        Turn::Depart | Turn::Straight => say("on", "por"),
        Turn::Roundabout(_) => say("onto", "hacia"),
        _ => say("onto", "en"),
    };
    format!("{what} {onto} {}", step.street)
}

/// A route as lines of text, to copy or print: where from and to, how far and long, and each step.
pub fn itinerary(from: &str, to: &str, route: &Route, imperial: bool, spanish: bool) -> String {
    let ends = if spanish {
        format!("De {from} a {to}")
    } else {
        format!("From {from} to {to}")
    };
    let total = format!(
        "{} · {}",
        distance(route.distance, imperial, spanish),
        duration(route.duration)
    );
    let steps = route.steps.iter().enumerate().map(|(n, step)| {
        let what = instruction(step, spanish);
        if step.distance > 0.0 {
            let far = distance(step.distance, imperial, spanish);
            format!("{}. {what} ({far})", n + 1)
        } else {
            format!("{}. {what}", n + 1)
        }
    });
    let steps: Vec<String> = steps.collect();
    format!("{ends}\n{total}\n\n{}", steps.join("\n"))
}
