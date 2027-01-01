// SPDX-License-Identifier: GPL-3.0-or-later
//! Paint each panel, dock and popup at the actual pixel density of its own
//! output. In fractional mode buffer_scale stays at 1. The viewport maps the
//! rounded EGL buffer back to the logical dimensions configured by layer-shell.
use super::{App, Connection, GlobalList, Host, QueueHandle, Screen, wl_surface};
use smithay_client_toolkit::reexports::client::{Dispatch, Proxy};
use wayland_protocols::wp::{
    fractional_scale::v1::client::{
        wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
        wp_fractional_scale_v1::{self, WpFractionalScaleV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

const UNIT: u32 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Scale(u32);

impl Scale {
    pub(super) fn integer(factor: i32) -> Self {
        Self((factor.max(1) as u32).saturating_mul(UNIT))
    }

    pub(super) fn pixels(self, logical: [u32; 2]) -> [u32; 2] {
        logical.map(|length| {
            if length == 0 {
                return 0;
            }
            let scaled = u64::from(length) * u64::from(self.0);
            let rounded = (scaled + u64::from(UNIT / 2)) / u64::from(UNIT);
            rounded.clamp(1, i32::MAX as u64) as u32
        })
    }

    pub(super) fn factor(self) -> f32 {
        self.0 as f32 / UNIT as f32
    }
}

pub(super) struct Managers {
    viewporter: WpViewporter,
    fractional: WpFractionalScaleManagerV1,
}

impl Managers {
    pub(super) fn bind<A: App>(globals: &GlobalList, queue: &QueueHandle<Host<A>>) -> Option<Self> {
        Some(Self {
            viewporter: globals.bind(queue, 1..=1, ()).ok()?,
            fractional: globals.bind(queue, 1..=1, ()).ok()?,
        })
    }

    pub(super) fn create<A: App>(
        &self,
        surface: &wl_surface::WlSurface,
        queue: &QueueHandle<Host<A>>,
        screen: Screen,
    ) -> SurfaceScale {
        SurfaceScale {
            viewport: self.viewporter.get_viewport(surface, queue, ()),
            fractional: self.fractional.get_fractional_scale(surface, queue, screen),
        }
    }
}

pub(super) struct SurfaceScale {
    viewport: WpViewport,
    fractional: WpFractionalScaleV1,
}

impl SurfaceScale {
    pub(super) fn destination(&self, size: [u32; 2]) {
        if let [Ok(w), Ok(h)] = size.map(i32::try_from)
            && w > 0
            && h > 0
        {
            self.viewport.set_destination(w, h);
        }
    }
}

impl Drop for SurfaceScale {
    fn drop(&mut self) {
        self.fractional.destroy();
        self.viewport.destroy();
    }
}

impl<A: App> Dispatch<WpFractionalScaleV1, Screen> for Host<A> {
    fn event(
        host: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        &screen: &Screen,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && scale > 0
            && let Some(view) = host.views.iter_mut().find(|view| view.screen == screen)
        {
            view.set_scale(Scale(scale));
        }
    }
}

macro_rules! requests_only {
    ($($interface:ty),*) => {$(
        impl<A: App> Dispatch<$interface, ()> for Host<A> {
            fn event(
                _: &mut Self,
                _: &$interface,
                _: <$interface as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {}
        }
    )*};
}

requests_only!(WpViewporter, WpViewport, WpFractionalScaleManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_uses_native_pixels_without_an_integer_scale_intermediate() {
        assert_eq!(Scale(150).pixels([1536, 32]), [1920, 40]);
        assert_eq!(Scale(180).pixels([1707, 33]), [2561, 50]);
        assert_eq!(Scale(210).pixels([1440, 32]), [2520, 56]);
        assert_eq!(Scale(150).factor(), 1.25);
        assert_eq!(Scale(180).factor(), 1.5);
    }

    #[test]
    fn integer_fallback_and_unconfigured_output_are_preserved() {
        assert_eq!(Scale::integer(2).pixels([960, 32]), [1920, 64]);
        assert_eq!(Scale::integer(0).pixels([1, 23]), [1, 23]);
        assert_eq!(Scale(150).pixels([0, 0]), [0, 0]);
        assert_eq!(Scale(30).pixels([1, 1]), [1, 1]);
    }
}
