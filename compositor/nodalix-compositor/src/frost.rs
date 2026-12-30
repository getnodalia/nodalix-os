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
#[derive(PartialEq)]
struct Sample {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    source: Rectangle<f64, Buffer>,
    transform: Transform,
    alpha: f32,
}

struct Cached {
    input: Area,
    scale: f64,
    scene: Vec<Sample>,
    filtered: Texture,
}

/// The texture is owned by the layer. Closing a menu releases its cache.
#[derive(Default)]
struct Backing(RefCell<Option<Cached>>);

fn offscreen<E: RenderElement<GlesRenderer>>(
    renderer: &mut GlesRenderer,
    size: Size<i32, Physical>,
    scale: f64,
    elements: &[E],
) -> Option<Texture> {
    let mut buffer: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .ok()?;
    {
        let mut target = renderer.bind(&mut buffer).ok()?;
        OutputDamageTracker::new(size, scale, Transform::Normal)
            .render_output(renderer, &mut target, 0, elements, BACKGROUND)
            .ok()?;
    }
    Some(TextureBuffer::from_texture(
        renderer,
        buffer,
        1,
        Transform::Normal,
        None,
    ))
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
    let mut texture = offscreen(renderer, size, scale, &local)?;
    for axis in [[1.0 / size.w as f32, 0.0], [0.0, 1.0 / size.h as f32]] {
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
        texture = offscreen(renderer, size, 1.0, &[pass])?;
    }
    Some(texture)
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
        let samples: Vec<_> = scene
            .iter()
            .filter_map(|item| {
                let geometry = item.geometry(scale.into());
                geometry.overlaps(source).then(|| Sample {
                    id: item.id().clone(),
                    commit: item.current_commit(),
                    geometry,
                    source: item.src(),
                    transform: item.transform(),
                    alpha: item.alpha(),
                })
            })
            .collect();
        if cache
            .as_ref()
            .is_none_or(|old| old.input != input || old.scale != scale || old.scene != samples)
        {
            let filtered = filter(renderer, program, input, scale, scene)?;
            *cache = Some(Cached {
                input,
                scale,
                scene: samples,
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
