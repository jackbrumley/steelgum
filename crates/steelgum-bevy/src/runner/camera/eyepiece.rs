//! How an overlay lens's picture is framed on the screen: a bare square,
//! or a round eyepiece with an opaque surround and an optional reticle
//! image, as the lens's `eyepiece` says. Each part is a sprite on the
//! overlay layer, sized to the window each frame.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use steelgum::camera::{Eyepiece, Reticle};

/// The side of the generated round mask, in pixels: smooth at the
/// largest eyepiece a 4K screen shows.
const MASK_SIDE: u32 = 1024;

/// One sprite of an overlay lens.
#[derive(Component)]
pub(super) struct LensOverlay {
    pub lens: String,
    pub screen_fraction: f32,
    pub part: OverlayPart,
}

/// What a sprite of an overlay lens shows, back to front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverlayPart {
    /// The opaque surround over the whole window.
    Surround,
    /// The lens's picture.
    Picture,
    /// The surround's colour over the picture's corners, leaving a disc.
    Mask,
    /// The reticle image over the picture.
    Reticle,
}

impl OverlayPart {
    fn depth(self) -> f32 {
        match self {
            Self::Surround => 0.,
            Self::Picture => 1.,
            Self::Mask => 2.,
            Self::Reticle => 3.,
        }
    }

    /// The sprite's size in a window of `window` with an eyepiece `side`
    /// pixels across.
    pub(super) fn size(self, window: Vec2, side: f32) -> Vec2 {
        match self {
            Self::Surround => window,
            Self::Picture | Self::Mask | Self::Reticle => Vec2::splat(side),
        }
    }
}

/// A reticle image the runner asked the asset server for.
#[derive(Component)]
pub(super) struct ReticleImage(pub String);

/// Spawn the sprites that frame `picture`, hidden until the lens shows.
pub(super) fn spawn(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    assets: Option<&AssetServer>,
    (lens, screen_fraction): (&str, f32),
    eyepiece: &Eyepiece,
    picture: Handle<Image>,
    layer: usize,
) {
    let mut part = |part: OverlayPart, sprite: Sprite| {
        commands
            .spawn((
                LensOverlay {
                    lens: lens.to_owned(),
                    screen_fraction,
                    part,
                },
                sprite,
                Transform::from_xyz(0., 0., part.depth()),
                Visibility::Hidden,
                RenderLayers::layer(layer),
            ))
            .id()
    };
    part(OverlayPart::Picture, Sprite::from_image(picture));
    let Eyepiece::Round {
        surround_color,
        reticle,
    } = eyepiece
    else {
        return;
    };
    let [red, green, blue] = *surround_color;
    part(
        OverlayPart::Surround,
        Sprite::from_color(Color::srgb_u8(red, green, blue), Vec2::ONE),
    );
    let mask = images.add(round_mask(MASK_SIDE, *surround_color));
    part(OverlayPart::Mask, Sprite::from_image(mask));
    match (reticle, assets) {
        (Reticle::None, _) => {}
        (Reticle::Image { path }, Some(assets)) => {
            let reticle = part(OverlayPart::Reticle, Sprite::from_image(assets.load(path)));
            commands.entity(reticle).insert(ReticleImage(path.clone()));
        }
        (Reticle::Image { path }, None) => steelgum_platform::log::error(format_args!(
            "Steelgum runner: lens {lens:?} has the reticle {path:?}, but this run loads no assets"
        )),
    }
}

/// A square image of `color` with a clear disc touching its sides, edged
/// over one pixel so the eyepiece's rim is smooth.
pub(super) fn round_mask(side: u32, [red, green, blue]: [u8; 3]) -> Image {
    let radius = side as f32 / 2.;
    let mut data = Vec::with_capacity((side * side * 4) as usize);
    for row in 0..side {
        for column in 0..side {
            let from_center =
                Vec2::new(column as f32 + 0.5, row as f32 + 0.5) - Vec2::splat(radius);
            let coverage = (from_center.length() - radius + 0.5).clamp(0., 1.);
            data.extend([red, green, blue, (coverage * 255.).round() as u8]);
        }
    }
    Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_mask_is_clear_inside_its_disc_and_opaque_in_its_corners() {
        let side = 64;
        let mask = round_mask(side, [10, 20, 30]);
        let data = mask.data.as_ref().expect("the mask's pixels");
        let pixel = |column: u32, row: u32| {
            let start = ((row * side + column) * 4) as usize;
            &data[start..start + 4]
        };
        assert_eq!(pixel(32, 32), [10, 20, 30, 0]);
        assert_eq!(pixel(0, 0), [10, 20, 30, 255]);
        assert_eq!(pixel(63, 63)[3], 255);
        // The middle of each side is just inside the disc.
        assert!(pixel(0, 32)[3] < 255 && pixel(32, 0)[3] < 255);
        assert_eq!(pixel(4, 32)[3], 0);
    }
}
