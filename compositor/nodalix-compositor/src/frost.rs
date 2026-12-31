// SPDX-License-Identifier: GPL-3.0-or-later
//! Live, region-limited blur. Only the part behind a shell surface goes through
//! the two small GPU passes. The source never includes that surface or the pointer.

use std::cell::{OnceCell, RefCell};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Offscreen,
            damage::OutputDamageTracker,
            element::{
                Element, Id, Kind, RenderElement,
                texture::{TextureBuffer, TextureRenderElement},
                utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement},
            },
            gles::{
                GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
                element::TextureShaderElement,
            },
            utils::CommitCounter,
        },
    },
    desktop::LayerSurface,
    utils::{Buffer, Logical, Physical, Rectangle, Size, Transform},
};

use crate::{
    dock,
    geometry::Backdrop,
    render::{BACKGROUND, Frame},
};

type Texture = TextureBuffer<GlesTexture>;
type Area = Rectangle<i32, Logical>;

#[derive(Default)]
pub struct Frost {
    shader: OnceCell<Option<GlesTexProgram>>,
}

/// Include stacking order, sampling, opacity and movement, not only new buffers.
#[derive(Clone, Copy, PartialEq)]
struct Sample {
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    source: Rectangle<f64, Buffer>,
    transform: Transform,
    alpha: f32,
}

/// Borrow element IDs while checking a hit. Only a new filtered texture
/// needs an owned scene. Iterator equality checks order and length as well.
fn samples(
    scene: &[Frame],
    scale: f64,
    source: Rectangle<i32, Physical>,
) -> impl Iterator<Item = (&Id, Sample)> + Clone {
    scene.iter().filter_map(move |item| {
        let geometry = item.geometry(scale.into());
        geometry.overlaps(source).then(|| {
            (
                item.id(),
                Sample {
                    commit: item.current_commit(),
                    geometry,
                    source: item.src(),
                    transform: item.transform(),
                    alpha: item.alpha(),
                },
            )
        })
    })
}

fn unchanged<'a>(old: &'a [(Id, Sample)], current: impl Iterator<Item = (&'a Id, Sample)>) -> bool {
    current.eq(old.iter().map(|(id, sample)| (id, *sample)))
}

struct Cached {
    input: Area,
    scale: f64,
    scene: Vec<(Id, Sample)>,
    filtered: Texture,
}

/// The texture is owned by the layer. Closing a menu releases its cache.
#[derive(Default)]
struct Backing(RefCell<Option<Cached>>);

fn offscreen<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    buffer: &mut GlesTexture,
    size: Size<i32, Physical>,
    scale: f64,
    elements: &[E],
) -> Option<()> {
    let mut target = renderer.bind(buffer).ok()?;
    OutputDamageTracker::new(size, scale, Transform::Normal)
        .render_output(renderer, &mut target, 0, elements, BACKGROUND)
        .ok()?;
    Some(())
}

fn filter(
    renderer: &mut GlesRenderer,
    program: &GlesTexProgram,
    input: Area,
    scale: f64,
    scene: &[Frame],
) -> Option<Texture> {
    let source: Rectangle<i32, Physical> = input.to_physical_precise_round(scale);
    let size = Backdrop::working_size(input.size);
    let factor = smithay::utils::Scale {
        x: f64::from(size.w) / f64::from(source.size.w.max(1)),
        y: f64::from(size.h) / f64::from(source.size.h.max(1)),
    };
    let local: Vec<_> = scene
        .iter()
        .filter(|item| item.geometry(scale.into()).overlaps(source))
        .map(|item| {
            let at = RelocateRenderElement::from_element(
                item,
                (-source.loc.x, -source.loc.y),
                Relocate::Relative,
            );
            RescaleRenderElement::from_element(at, (0, 0).into(), factor)
        })
        .collect();
    // Capture into A, blur A into B, then B into A. Never target a texture
    // sampled by the same draw or reuse one held by an earlier cached frame.
    let mut allocate = || -> Option<GlesTexture> {
        renderer
            .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
            .ok()
    };
    let mut result = allocate()?;
    let mut scratch = allocate()?;
    offscreen(renderer, &mut result, size, scale, &local)?;
    let mut blur = |src: &GlesTexture, dst: &mut GlesTexture, axis: [f32; 2]| {
        let texture =
            TextureBuffer::from_texture(renderer, src.clone(), 1, Transform::Normal, None);
        let inner = TextureRenderElement::from_texture_buffer(
            (0.0, 0.0),
            &texture,
            None,
            None,
            None,
            Kind::Unspecified,
        );
        let pass =
            TextureShaderElement::new(inner, program.clone(), vec![Uniform::new("axis", axis)]);
        offscreen(renderer, dst, size, 1.0, &[pass])
    };
    blur(&result, &mut scratch, [1.0 / size.w as f32, 0.0])?;
    blur(&scratch, &mut result, [0.0, 1.0 / size.h as f32])?;
    Some(TextureBuffer::from_texture(
        renderer,
        result,
        1,
        Transform::Normal,
        None,
    ))
}

impl Frost {
    pub fn draw(
        &self,
        renderer: &mut GlesRenderer,
        surface: &LayerSurface,
        region: Backdrop,
        scale: f64,
        scene: &[Frame],
        alpha: f32,
    ) -> Option<Vec<Frame>> {
        let program = self
            .shader
            .get_or_init(|| {
                if std::env::var("NODALIX_BLUR").as_deref() == Ok("0") {
                    return None;
                }
                renderer
                    .compile_custom_texture_shader(
                        include_str!("frost.frag"),
                        &[UniformName::new("axis", UniformType::_2f)],
                    )
                    .map_err(
                        |error| tracing::warn!(%error, "using soft wallpaper instead of live blur"),
                    )
                    .ok()
            })
            .as_ref()?;
        let data = surface.user_data();
        data.insert_if_missing(Backing::default);
        let mut cache = data.get::<Backing>()?.0.borrow_mut();
        let input = region.input;
        let source: Rectangle<i32, Physical> = input.to_physical_precise_round(scale);
        let current = samples(scene, scale, source);
        if cache.as_ref().is_none_or(|old| {
            old.input != input || old.scale != scale || !unchanged(&old.scene, current.clone())
        }) {
            let filtered = filter(renderer, program, input, scale, scene)?;
            *cache = Some(Cached {
                input,
                scale,
                scene: current.map(|(id, sample)| (id.clone(), sample)).collect(),
                filtered,
            });
            tracing::debug!("filtered {} backdrop", surface.namespace());
        }
        let texture = &cache.as_ref()?.filtered;
        let strips = dock::rounded(region.body, region.radius);
        Some(
            strips
                .into_iter()
                .filter_map(|strip| {
                    let element = TextureRenderElement::from_texture_buffer(
                        input.loc.to_f64().to_physical(scale),
                        texture,
                        Some(alpha),
                        None,
                        Some(input.size),
                        Kind::Unspecified,
                    );
                    CropRenderElement::from_element(
                        element,
                        scale,
                        strip.to_physical_precise_round(scale),
                    )
                    .map(Frame::Glass)
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};

    #[test]
    fn paired_shader_weights_reproduce_the_normalized_gaussian() {
        let source = include_str!("frost.frag");
        let taps: Vec<_> = (0..=12).map(|i| (-f64::from(i * i) / 40.5).exp()).collect();
        let norm = 2.0 * taps.iter().sum::<f64>() - taps[0];
        let number = |s: &str| s.trim_end_matches(';').parse::<f64>().unwrap();
        let center = source
            .lines()
            .find(|line| line.contains("vec4 result ="))
            .unwrap();
        assert!((number(center.split_once(" * ").unwrap().1) - 1.0 / norm).abs() < 1e-8);
        let mut pairs = source
            .lines()
            .filter_map(|s| s.trim().strip_prefix("result += pairAt("));
        for i in (1..=11).step_by(2) {
            let (distance, weight) = pairs.next().unwrap().split_once(") * ").unwrap();
            let fraction = number(distance) - i as f64;
            assert!((number(weight) * (1.0 - fraction) - taps[i] / norm).abs() < 1e-8);
            assert!((number(weight) * fraction - taps[i + 1] / norm).abs() < 1e-8);
        }
        assert!(pairs.next().is_none());
    }

    #[test]
    fn only_overlapping_elements_matter_but_their_order_and_state_must_match() {
        let area = Rectangle::new((10, 10).into(), (30, 30).into());
        let mut a = SolidColorBuffer::new((20, 20), [0.0, 0.0, 0.0, 1.0]);
        let b = SolidColorBuffer::new((20, 20), [0.0, 0.0, 0.0, 1.0]);
        let element = |buffer: &SolidColorBuffer, x, alpha| {
            Frame::Solid(SolidColorRenderElement::from_buffer(
                buffer,
                (x, 12),
                1.0,
                alpha,
                Kind::Unspecified,
            ))
        };
        let scene = [element(&a, 11, 1.0), element(&b, 12, 1.0)];
        let old: Vec<_> = samples(&scene, 1.0, area)
            .map(|(id, sample)| (id.clone(), sample))
            .collect();
        let same = |scene: &[Frame]| unchanged(&old, samples(scene, 1.0, area));
        assert!(same(&scene));
        assert!(same(&[
            element(&a, 11, 1.0),
            element(&b, 12, 1.0),
            element(&a, 60, 1.0)
        ]));
        assert!(!same(&scene[..1]));
        assert!(!same(&[element(&b, 12, 1.0), element(&a, 11, 1.0)]));
        assert!(!same(&[element(&a, 11, 0.5), element(&b, 12, 1.0)]));
        assert!(!same(&[element(&a, 15, 1.0), element(&b, 12, 1.0)]));
        assert!(!same(&[element(&a, 11, 1.0), element(&a, 12, 1.0)]));
        a.update((20, 20), [0.5, 0.5, 0.5, 1.0]);
        assert!(!same(&[element(&a, 11, 1.0), element(&b, 12, 1.0)]));
    }
}
