//! Decode a material texture and give it a full mip chain and a tiling sampler.
//!
//! PNG files carry no mip levels, and a tiled texture without them shimmers
//! in the distance, so each level is filtered here once at load.

use std::path::Path;

use bevy::{
    asset::RenderAssetUsages,
    image::{
        CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageSampler,
        ImageSamplerDescriptor, ImageType,
    },
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use steelgum::rendering::material::{Pixels, Sampler, Wrap};
use steelgum_platform::error_chain::ErrorChain;

const ANISOTROPY: u16 = 8;

/// Read an 8-bit PNG as a repeating, mipmapped texture. Colour maps are sRGB; data maps are linear.
pub(super) fn load_texture(path: &Path, srgb: bool) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|error| ErrorChain(&error).to_string())?;
    let mut sampler = ImageSamplerDescriptor::linear();
    sampler.set_address_mode(ImageAddressMode::Repeat);
    sampler.set_anisotropic_filter(ANISOTROPY);
    let mut image = Image::from_buffer(
        &bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        srgb,
        ImageSampler::Descriptor(sampler),
        RenderAssetUsages::RENDER_WORLD,
    )
    .map_err(|error| ErrorChain(&error).to_string())?;
    add_mipmaps(&mut image)?;
    Ok(image)
}

/// Decoded pixels as a mipmapped texture sampled as `sampler` asks.
/// Colour maps are sRGB; data maps are linear.
pub(super) fn texture_image(pixels: Pixels, srgb: bool, sampler: Sampler) -> Result<Image, String> {
    let Pixels {
        width,
        height,
        rgba,
    } = pixels;
    if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
        return Err(format!(
            "{width} × {height} pixels do not match {} bytes of RGBA",
            rgba.len()
        ));
    }
    let format = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    let address = |wrap: Wrap| match wrap {
        Wrap::Repeat => ImageAddressMode::Repeat,
        Wrap::MirroredRepeat => ImageAddressMode::MirrorRepeat,
        Wrap::ClampToEdge => ImageAddressMode::ClampToEdge,
    };
    let mut descriptor = ImageSamplerDescriptor::linear();
    if sampler.nearest {
        descriptor.mag_filter = ImageFilterMode::Nearest;
    } else {
        // The GPU allows anisotropy only when every filter is linear.
        descriptor.set_anisotropic_filter(ANISOTROPY);
    }
    descriptor.address_mode_u = address(sampler.wrap[0]);
    descriptor.address_mode_v = address(sampler.wrap[1]);
    image.sampler = ImageSampler::Descriptor(descriptor);
    add_mipmaps(&mut image)?;
    Ok(image)
}

fn add_mipmaps(image: &mut Image) -> Result<(), String> {
    let srgb = match image.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb => true,
        TextureFormat::Rgba8Unorm => false,
        format => {
            return Err(format!(
                "decoded to {format:?}; save it as 8-bit RGB or RGBA"
            ));
        }
    };
    let (mut width, mut height) = (image.width() as usize, image.height() as usize);
    let base = image.data.take().ok_or("the image has no pixels")?;
    let encode = Encoder::new(srgb);
    let mut level: Vec<[f32; 4]> = base
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| encode.decode(*pixel))
        .collect();
    let mut data = base;
    let mut levels = 1;
    while width > 1 || height > 1 {
        let (next_width, next_height) = ((width / 2).max(1), (height / 2).max(1));
        let mut next = Vec::with_capacity(next_width * next_height);
        for y in 0..next_height {
            for x in 0..next_width {
                let mut sum = [0.; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(width - 1);
                    let sy = (y * 2 + dy).min(height - 1);
                    let pixel = level[sy * width + sx];
                    for channel in 0..4 {
                        sum[channel] += pixel[channel] * 0.25;
                    }
                }
                next.push(sum);
            }
        }
        data.extend(next.iter().flat_map(|pixel| encode.encode(*pixel)));
        level = next;
        (width, height) = (next_width, next_height);
        levels += 1;
    }
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    Ok(())
}

/// Converts between stored bytes and linear values, so sRGB levels average in linear light.
struct Encoder {
    decode: [f32; 256],
    srgb: bool,
}

impl Encoder {
    fn new(srgb: bool) -> Self {
        Self {
            decode: std::array::from_fn(|value| {
                let value = value as f32 / 255.;
                if !srgb {
                    value
                } else if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            }),
            srgb,
        }
    }

    fn decode(&self, [r, g, b, a]: [u8; 4]) -> [f32; 4] {
        let table = &self.decode;
        // Alpha is always linear.
        [
            table[r as usize],
            table[g as usize],
            table[b as usize],
            a as f32 / 255.,
        ]
    }

    fn encode(&self, [r, g, b, a]: [f32; 4]) -> [u8; 4] {
        let channel = |value: f32| {
            let value = if !self.srgb {
                value
            } else if value <= 0.003_130_8 {
                value * 12.92
            } else {
                1.055 * value.powf(1. / 2.4) - 0.055
            };
            (value * 255.).round().clamp(0., 255.) as u8
        };
        [
            channel(r),
            channel(g),
            channel(b),
            (a * 255.).round().clamp(0., 255.) as u8,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_chain_reaches_one_pixel_and_averages_in_linear_light() {
        // A 4 × 2 sRGB checker of black and white.
        let pixels: Vec<u8> = (0..8)
            .flat_map(|index| {
                let value = if index % 2 == 0 { 0 } else { 255 };
                [value, value, value, 255]
            })
            .collect();
        let mut image = Image::new(
            Extent3d {
                width: 4,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        add_mipmaps(&mut image).unwrap();
        assert_eq!(image.texture_descriptor.mip_level_count, 3);
        let data = image.data.as_ref().unwrap();
        // 4×2, 2×1 and 1×1 levels.
        assert_eq!(data.len(), (8 + 2 + 1) * 4);
        // Half white in linear light is about 188 in sRGB, not 128.
        assert_eq!(&data[32..36], &[188, 188, 188, 255]);
        assert_eq!(&data[40..44], &[188, 188, 188, 255]);
    }
}
