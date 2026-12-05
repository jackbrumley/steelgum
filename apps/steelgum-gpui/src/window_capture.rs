//! Read back the editor window as the person sees it, panels and viewport
//! together, for `steelgum_capture` with a `window` or panel target.
//!
//! GPUI's window renderer presents to the screen and cannot read a frame back,
//! so the image comes from the windowing system. Linux X11 is supported; other
//! platforms report that window capture is unavailable.

use anyhow::{Result, bail, ensure};
use image::RgbaImage;
use steelgum_platform::error_chain::ErrorChain;

/// A rectangle in device pixels, from the window's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PixelRect {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// The native window to read, captured on the UI thread so the read can run
/// in the background.
pub(crate) enum NativeWindow {
    #[cfg(target_os = "linux")]
    X11 {
        display: Option<String>,
        window: u32,
    },
}

impl NativeWindow {
    pub(crate) fn of(window: &gpui::Window, cx: &gpui::App) -> Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use anyhow::Context as _;
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};

            let handle = HasWindowHandle::window_handle(window)
                .map_err(|error| {
                    anyhow::anyhow!(
                        "The editor window has no native handle: {}",
                        ErrorChain(&error)
                    )
                })?
                .as_raw();
            let window = match handle {
                RawWindowHandle::Xcb(handle) => handle.window.get(),
                RawWindowHandle::Xlib(handle) => u32::try_from(handle.window)
                    .context("The X11 window ID does not fit in 32 bits")?,
                _ => bail!(
                    "Window capture needs an X11 session; this window runs on Wayland. Capture the viewport instead."
                ),
            };
            let display = cx
                .graphical_environment()
                .and_then(|environment| environment.x11_display)
                .and_then(|display| display.to_str().map(str::to_owned));
            Ok(Self::X11 { display, window })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (window, cx);
            bail!(
                "Window capture is available on Linux with X11 only. Capture the viewport on this platform."
            )
        }
    }

    /// Read the window, crop it to `crop` when given, and encode a PNG.
    pub(crate) fn capture_png(self, crop: Option<PixelRect>) -> Result<Vec<u8>> {
        let image = self.read()?;
        let image = match crop {
            Some(rect) => crop_image(&image, rect)?,
            None => image,
        };
        let mut png = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
        Ok(png)
    }
}

impl NativeWindow {
    #[cfg(target_os = "linux")]
    fn read(self) -> Result<RgbaImage> {
        match self {
            Self::X11 { display, window } => x11::read(display.as_deref(), window),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn read(self) -> Result<RgbaImage> {
        match self {}
    }
}

/// Crop to `rect`, clipped to the image. A rectangle wholly outside is an error.
pub(crate) fn crop_image(image: &RgbaImage, rect: PixelRect) -> Result<RgbaImage> {
    let right = rect.x.saturating_add(rect.width).min(image.width());
    let bottom = rect.y.saturating_add(rect.height).min(image.height());
    ensure!(
        rect.x < right && rect.y < bottom,
        "The panel at {rect:?} lies outside the {}x{} window image.",
        image.width(),
        image.height()
    );
    Ok(
        image::imageops::crop_imm(image, rect.x, rect.y, right - rect.x, bottom - rect.y)
            .to_image(),
    )
}

#[cfg(target_os = "linux")]
mod x11 {
    use anyhow::{Context as _, Result, bail, ensure};
    use image::RgbaImage;
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, MapState};

    pub(super) fn read(display: Option<&str>, window: u32) -> Result<RgbaImage> {
        let (connection, _) = x11rb::connect(display).context("Could not connect to X11")?;
        let attributes = connection.get_window_attributes(window)?.reply()?;
        ensure!(
            attributes.map_state == MapState::VIEWABLE,
            "The editor window is minimised or hidden, so X11 has no image of it."
        );
        let geometry = connection.get_geometry(window)?.reply()?;
        let reply = connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                window,
                0,
                0,
                geometry.width,
                geometry.height,
                u32::MAX,
            )?
            .reply()
            .context("X11 could not read the editor window")?;
        let setup = connection.setup();
        let bits_per_pixel = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == reply.depth)
            .map(|format| format.bits_per_pixel)
            .context("X11 reported no pixel format for the window depth")?;
        let visual = setup
            .roots
            .iter()
            .flat_map(|screen| &screen.allowed_depths)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.visual_id == attributes.visual)
            .context("X11 reported no visual for the editor window")?;
        ensure!(
            bits_per_pixel == 32
                && (visual.red_mask, visual.green_mask, visual.blue_mask)
                    == (0xff0000, 0xff00, 0xff),
            "Window capture supports 24-bit and 32-bit RGB X11 visuals, not depth {} with {bits_per_pixel} bits per pixel.",
            reply.depth
        );
        to_rgba(
            u32::from(geometry.width),
            u32::from(geometry.height),
            &reply.data,
            setup.image_byte_order == ImageOrder::MSB_FIRST,
        )
    }

    /// Convert 32-bit XRGB pixels in the server's byte order to opaque RGBA.
    pub(super) fn to_rgba(
        width: u32,
        height: u32,
        data: &[u8],
        big_endian: bool,
    ) -> Result<RgbaImage> {
        let expected = width as usize * height as usize * 4;
        if data.len() != expected {
            bail!(
                "X11 returned {} bytes for a {width}x{height} window, expected {expected}.",
                data.len()
            );
        }
        let pixels = data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&pixel| {
                let value = if big_endian {
                    u32::from_be_bytes(pixel)
                } else {
                    u32::from_le_bytes(pixel)
                };
                let [_, red, green, blue] = value.to_be_bytes();
                [red, green, blue, u8::MAX]
            })
            .collect();
        RgbaImage::from_raw(width, height, pixels).context("Could not build the window image")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_to_a_panel_and_clips_at_the_window_edge() {
        let image = RgbaImage::from_fn(8, 6, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let panel = crop_image(
            &image,
            PixelRect {
                x: 2,
                y: 1,
                width: 3,
                height: 2,
            },
        )
        .unwrap();
        assert_eq!(panel.dimensions(), (3, 2));
        assert_eq!(panel.get_pixel(0, 0).0, [2, 1, 0, 255]);
        let clipped = crop_image(
            &image,
            PixelRect {
                x: 6,
                y: 4,
                width: 10,
                height: 10,
            },
        )
        .unwrap();
        assert_eq!(clipped.dimensions(), (2, 2));
        let outside = PixelRect {
            x: 8,
            y: 0,
            width: 4,
            height: 4,
        };
        assert!(crop_image(&image, outside).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn converts_x11_pixels_in_either_byte_order() {
        // One pixel of red 0x11, green 0x22, blue 0x33.
        let little = x11::to_rgba(1, 1, &[0x33, 0x22, 0x11, 0x00], false).unwrap();
        assert_eq!(little.get_pixel(0, 0).0, [0x11, 0x22, 0x33, 0xff]);
        let big = x11::to_rgba(1, 1, &[0x00, 0x11, 0x22, 0x33], true).unwrap();
        assert_eq!(big.get_pixel(0, 0).0, [0x11, 0x22, 0x33, 0xff]);
        assert!(x11::to_rgba(2, 1, &[0; 4], false).is_err());
    }
}
