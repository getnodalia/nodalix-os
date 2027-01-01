//! What the person chose for the whole desktop, as the settings portal tells it.

use nodalix_accent::Tone;

/// The desktop's appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct System {
    pub dark: bool,
    pub accent: Tone,
    pub high_contrast: bool,
    pub reduced_motion: bool,
    /// The system's text size factor.
    pub text_scale: f32,
}

impl Default for System {
    fn default() -> Self {
        Self {
            dark: false,
            accent: Tone::default(),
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
            ("org.freedesktop.appearance", "accent-color") => {
                if let Some((r, g, b)) = value.get::<(f64, f64, f64)>() {
                    self.accent = Tone::from_rgb([r, g, b]).unwrap_or_default();
                }
            }
            ("org.gnome.desktop.interface", "accent-color") => {
                if let Some(tone) = value.str().and_then(Tone::from_key) {
                    self.accent = tone;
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
    fn both_portal_encodings_update_the_same_accent() {
        let mut desktop = System::default();
        let tuple = (145.0 / 255., 65.0 / 255., 172.0 / 255.)
            .to_variant()
            .to_variant();
        let key = "accent-color";
        assert!(desktop.take(NAMESPACES[0], key, &tuple));
        assert_eq!(desktop.accent.key(), "purple");
        assert!(!desktop.take(NAMESPACES[1], key, &"purple".to_variant()));
        assert!(!desktop.take(NAMESPACES[1], key, &"unknown".to_variant()));
        assert!(!desktop.take(NAMESPACES[0], key, &1u32.to_variant()));
        assert!(desktop.take(NAMESPACES[1], key, &"green".to_variant()));
        assert!(desktop.take(NAMESPACES[0], key, &(-1., -1., -1.).to_variant()));
        assert_eq!(desktop, System::default());
    }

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
