//! What the person chose for the whole desktop, as the settings portal tells it.

/// The desktop's appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct System {
    pub dark: bool,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    /// The system's text size factor.
    pub text_scale: f32,
}

impl Default for System {
    fn default() -> Self {
        Self {
            dark: false,
            high_contrast: false,
            reduced_motion: false,
            text_scale: 1.0,
        }
    }
}

/// The namespaces to ask the portal for.
pub const NAMESPACES: [&str; 2] = ["org.freedesktop.appearance", "org.gnome.desktop.interface"];

impl System {
    /// Takes one setting of the portal. `true` when it changed something.
    pub fn take(&mut self, namespace: &str, key: &str, value: &glib::Variant) -> bool {
        // The portal wraps values in one variant, sometimes two.
        let mut value = value.clone();
        while value.type_() == glib::VariantTy::VARIANT {
            value = value.child_value(0);
        }
        let before = *self;
        match (namespace, key) {
            ("org.freedesktop.appearance", "color-scheme") => {
                if let Some(scheme) = value.get::<u32>() {
                    self.dark = scheme == 1;
                }
            }
            ("org.freedesktop.appearance", "contrast") => {
                if let Some(contrast) = value.get::<u32>() {
                    self.high_contrast = contrast == 1;
                }
            }
            ("org.gnome.desktop.interface", "enable-animations") => {
                if let Some(on) = value.get::<bool>() {
                    self.reduced_motion = !on;
                }
            }
            ("org.gnome.desktop.interface", "text-scaling-factor") => {
                if let Some(factor) = value.get::<f64>() {
                    if factor.is_finite() {
                        self.text_scale = factor.clamp(0.5, 3.0) as f32;
                    }
                }
            }
            _ => {}
        }
        before != *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::prelude::*;

    #[test]
    fn the_portal_settings_are_read_through_their_wrapping() {
        let mut system = System::default();
        let wrapped = 1u32.to_variant().to_variant().to_variant();
        assert!(system.take("org.freedesktop.appearance", "color-scheme", &wrapped));
        assert!(system.dark);
        assert!(!system.take("org.freedesktop.appearance", "color-scheme", &wrapped));
        assert!(system.take(
            "org.gnome.desktop.interface",
            "enable-animations",
            &false.to_variant()
        ));
        assert!(system.reduced_motion);
        assert!(system.take(
            "org.gnome.desktop.interface",
            "text-scaling-factor",
            &9.0f64.to_variant()
        ));
        assert_eq!(system.text_scale, 3.0);
        assert!(!system.take("org.gnome.desktop.interface", "gtk-theme", &wrapped));
    }
}
