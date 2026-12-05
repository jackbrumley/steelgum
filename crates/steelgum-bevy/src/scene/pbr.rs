//! The one place a material description becomes a Bevy `StandardMaterial`.
//!
//! Surface materials, glTF preview parts and flat-coloured objects all
//! describe their look as a [`PbrMaterial`]. [`SlotImages::resolve`] finds a
//! Bevy image for each texture slot and [`standard_material`] maps the
//! factors and slots, so every renderer draws a description the same way.

use bevy::{
    math::{Affine2, Vec2},
    mesh::UvChannel,
    prelude::*,
    render::render_resource::Face,
};
use steelgum::rendering::material::{AlphaMode as Alpha, PbrMaterial, TextureSlot};

/// A material's texture slots as Bevy images, with the UV set each reads
/// and the one UV transform Bevy applies to all of them.
#[derive(Clone, Debug, Default)]
pub struct SlotImages {
    base_color: Option<(Handle<Image>, UvChannel)>,
    metallic_roughness: Option<(Handle<Image>, UvChannel)>,
    normal: Option<(Handle<Image>, UvChannel)>,
    occlusion: Option<(Handle<Image>, UvChannel)>,
    emissive: Option<(Handle<Image>, UvChannel)>,
    uv_transform: Affine2,
}

impl SlotImages {
    /// Look up an image for every filled slot of `material`. `image` gets
    /// the slot and whether it holds colour (sRGB) rather than data.
    ///
    /// Bevy's material reads UV sets 0 and 1 and applies one UV transform,
    /// so a texture on another set, or transforms that differ between
    /// slots, are errors rather than a preview that looks wrong.
    pub fn resolve(
        material: &PbrMaterial,
        mut image: impl FnMut(&TextureSlot, bool) -> Result<Handle<Image>, String>,
    ) -> Result<Self, String> {
        let mut transform = None;
        let mut slot = |role: &str, slot: &Option<TextureSlot>, srgb: bool| {
            let Some(slot) = slot else {
                return Ok(None);
            };
            let channel = match slot.uv_set {
                0 => UvChannel::Uv0,
                1 => UvChannel::Uv1,
                set => {
                    return Err(format!(
                        "the {role} texture reads UV set {set}; previews draw UV sets 0 and 1"
                    ));
                }
            };
            match transform {
                None => transform = Some(slot.transform),
                Some(first) if first != slot.transform => {
                    return Err(format!(
                        "the {role} texture's UV transform differs from the material's other \
                         textures; previews apply one transform to every texture"
                    ));
                }
                Some(_) => {}
            }
            let handle =
                image(slot, srgb).map_err(|reason| format!("the {role} texture: {reason}"))?;
            Ok(Some((handle, channel)))
        };
        let resolved = Self {
            base_color: slot("base colour", &material.base_color_texture, true)?,
            metallic_roughness: slot(
                "metallic-roughness",
                &material.metallic_roughness_texture,
                false,
            )?,
            normal: slot("normal", &material.normal_texture, false)?,
            occlusion: slot("occlusion", &material.occlusion_texture, false)?,
            emissive: slot("emissive", &material.emissive_texture, true)?,
            uv_transform: Affine2::IDENTITY,
        };
        Ok(Self {
            uv_transform: transform.map_or(Affine2::IDENTITY, |transform| {
                // glTF rotates UVs counter-clockwise; Bevy's angle turns the image.
                Affine2::from_scale_angle_translation(
                    Vec2::from_array(transform.scale),
                    -transform.rotation,
                    Vec2::from_array(transform.offset),
                )
            }),
            ..resolved
        })
    }
}

/// The Bevy material for a description and its resolved images. A
/// description without textures takes `SlotImages::default()`.
pub fn standard_material(material: &PbrMaterial, images: SlotImages) -> StandardMaterial {
    let split = |slot: Option<(Handle<Image>, UvChannel)>| match slot {
        Some((handle, channel)) => (Some(handle), channel),
        None => (None, UvChannel::Uv0),
    };
    let (base_color_texture, base_color_channel) = split(images.base_color);
    let (metallic_roughness_texture, metallic_roughness_channel) = split(images.metallic_roughness);
    let (normal_map_texture, normal_map_channel) = split(images.normal);
    let (occlusion_texture, occlusion_channel) = split(images.occlusion);
    let (emissive_texture, emissive_channel) = split(images.emissive);
    let [r, g, b, a] = material.base_color;
    let [er, eg, eb] = material.emissive;
    StandardMaterial {
        base_color: Color::linear_rgba(r, g, b, a),
        base_color_texture,
        base_color_channel,
        metallic: material.metallic,
        perceptual_roughness: material.roughness,
        metallic_roughness_texture,
        metallic_roughness_channel,
        normal_map_texture,
        normal_map_channel,
        occlusion_texture,
        occlusion_channel,
        emissive: LinearRgba::rgb(er, eg, eb),
        emissive_texture,
        emissive_channel,
        alpha_mode: match material.alpha {
            Alpha::Opaque => AlphaMode::Opaque,
            Alpha::Mask { cutoff } => AlphaMode::Mask(cutoff),
            Alpha::Blend => AlphaMode::Blend,
        },
        double_sided: material.double_sided,
        cull_mode: if material.double_sided {
            None
        } else {
            Some(Face::Back)
        },
        unlit: material.unlit,
        uv_transform: images.uv_transform,
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steelgum::rendering::material::{ImageRef, Sampler, UvTransform};

    fn slot(image: usize, uv_set: u32) -> Option<TextureSlot> {
        Some(TextureSlot {
            image: ImageRef::Gltf {
                model: "rifle.glb".into(),
                image,
            },
            uv_set,
            transform: UvTransform {
                scale: [2., 2.],
                ..UvTransform::IDENTITY
            },
            sampler: Sampler::default(),
        })
    }

    fn textured() -> PbrMaterial {
        let mut material = PbrMaterial::plain(0.25, 0.75);
        material.base_color = [0.5, 1., 1., 0.8];
        material.base_color_texture = slot(0, 0);
        material.metallic_roughness_texture = slot(1, 0);
        material.normal_texture = slot(2, 0);
        material.occlusion_texture = slot(3, 1);
        material.emissive = [2., 1., 0.];
        material.emissive_texture = slot(0, 0);
        material.alpha = Alpha::Mask { cutoff: 0.3 };
        material.double_sided = true;
        material
    }

    #[test]
    fn every_factor_and_slot_maps_onto_the_standard_material() {
        let mut images: Assets<Image> = Assets::default();
        let handles: Vec<Handle<Image>> = (0..4).map(|_| images.add(Image::default())).collect();
        let mut asked = Vec::new();
        let material = textured();
        let resolved = SlotImages::resolve(&material, |slot, srgb| {
            let ImageRef::Gltf { image, .. } = slot.image else {
                return Err("glTF images only".into());
            };
            asked.push((image, srgb));
            Ok(handles[image].clone())
        })
        .unwrap();
        // Colour slots are sRGB, data slots linear.
        assert_eq!(
            asked,
            [(0, true), (1, false), (2, false), (3, false), (0, true)]
        );
        let built = standard_material(&material, resolved);
        assert_eq!(built.base_color, Color::linear_rgba(0.5, 1., 1., 0.8));
        assert_eq!((built.metallic, built.perceptual_roughness), (0.75, 0.25));
        assert_eq!(built.base_color_texture, Some(handles[0].clone()));
        assert_eq!(built.metallic_roughness_texture, Some(handles[1].clone()));
        assert_eq!(built.normal_map_texture, Some(handles[2].clone()));
        assert_eq!(built.occlusion_texture, Some(handles[3].clone()));
        assert_eq!(built.occlusion_channel, UvChannel::Uv1);
        assert_eq!(built.emissive, LinearRgba::rgb(2., 1., 0.));
        assert_eq!(built.emissive_texture, Some(handles[0].clone()));
        assert_eq!(built.alpha_mode, AlphaMode::Mask(0.3));
        assert!(built.double_sided && built.cull_mode.is_none());
        assert!(!built.flip_normal_map_y);
        assert_eq!(built.uv_transform, Affine2::from_scale(Vec2::splat(2.)));
    }

    #[test]
    fn an_untextured_description_is_a_plain_material() {
        let built = standard_material(&PbrMaterial::plain(0.9, 0.), SlotImages::default());
        assert_eq!(built.base_color, Color::linear_rgba(1., 1., 1., 1.));
        assert!(built.base_color_texture.is_none());
        assert_eq!(built.cull_mode, Some(Face::Back));
        assert_eq!(built.alpha_mode, AlphaMode::Opaque);
    }

    #[test]
    fn unsupported_uv_sets_mixed_transforms_and_missing_images_are_errors() {
        let mut material = textured();
        material.occlusion_texture = slot(3, 2);
        let error = SlotImages::resolve(&material, |_, _| Ok(Handle::default())).unwrap_err();
        assert!(
            error.contains("occlusion texture reads UV set 2"),
            "{error}"
        );

        let mut material = textured();
        if let Some(normal) = &mut material.normal_texture {
            normal.transform = UvTransform::IDENTITY;
        }
        let error = SlotImages::resolve(&material, |_, _| Ok(Handle::default())).unwrap_err();
        assert!(error.contains("normal texture's UV transform"), "{error}");

        let error = SlotImages::resolve(&textured(), |_, _| Err("rifle.glb is missing".into()))
            .unwrap_err();
        assert_eq!(error, "the base colour texture: rifle.glb is missing");
    }
}
