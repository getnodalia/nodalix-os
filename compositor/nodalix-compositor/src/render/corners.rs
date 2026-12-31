// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip the damage submitted to GLES and the occlusion reported to Smithay
//! with the same mask. No extra window texture, including while resizing.
use crate::dock;
use smithay::{
    backend::renderer::{
        RendererSuper,
        element::{Element, Id, RenderElement},
        gles::GlesRenderer,
        utils::{CommitCounter, OpaqueRegions},
    },
    utils::{Buffer, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

type Pixels = Rectangle<i32, Physical>;

#[derive(Debug)]
pub struct Rounded<E> {
    inner: E,
    strips: Vec<Pixels>,
}

impl<E> Rounded<E> {
    pub fn new(inner: E, window: Pixels, surface: Pixels, radius: i32) -> Self {
        // The window outline, not the extent of the client's transparent shadow.
        let mask = Rectangle::new(
            (window.loc.x - surface.loc.x, window.loc.y - surface.loc.y).into(),
            (window.size.w, window.size.h).into(),
        );
        let strips = dock::rounded(mask, radius)
            .into_iter()
            .map(|r| Rectangle::new((r.loc.x, r.loc.y).into(), (r.size.w, r.size.h).into()))
            .collect();
        Self { inner, strips }
    }
    fn clip(&self, regions: &[Pixels]) -> Vec<Pixels> {
        regions
            .iter()
            .flat_map(|r| self.strips.iter().filter_map(move |s| s.intersection(*r)))
            .collect()
    }
}
impl<E: Element> Element for Rounded<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn geometry(&self, scale: Scale<f64>) -> Pixels {
        self.inner.geometry(scale)
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&self.clip(&self.inner.opaque_regions(scale)))
    }
}
impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Rounded<E> {
    fn draw(
        &self,
        frame: &mut <GlesRenderer as RendererSuper>::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Pixels,
        damage: &[Pixels],
        opaque: &[Pixels],
        cache: Option<&UserDataMap>,
    ) -> Result<(), <GlesRenderer as RendererSuper>::Error> {
        let damage = self.clip(damage);
        if damage.is_empty() {
            return Ok(());
        }
        self.inner.draw(frame, src, dst, &damage, opaque, cache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clips_corners_in_surface_coordinates_without_extending_damage() {
        let surface = Pixels::new((-100, 10).into(), (180, 140).into());
        let window = Pixels::new((-90, 20).into(), (160, 120).into());
        let mask = Rounded::new((), window, surface, 16);
        let hit = |x, y| {
            !mask
                .clip(&[Pixels::new((x, y).into(), (1, 1).into())])
                .is_empty()
        };
        assert!(!hit(10, 10) && !hit(169, 129) && !hit(169, 10) && !hit(10, 129));
        assert!(hit(90, 10) && hit(10, 70) && hit(90, 70));
        assert!(!hit(9, 70));
    }
}
