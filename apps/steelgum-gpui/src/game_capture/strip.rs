//! Join an animation strip's frames into one image, so an agent can judge a
//! cycle at a glance.

use std::path::Path;

use anyhow::{Context as _, Result};
use image::imageops::{FilterType, overlay, resize};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

/// Frames per row. Rows read left to right, then top to bottom.
const COLUMNS: usize = 4;
/// Frame width in the strip: small enough that a full strip stays inline.
const CELL_WIDTH: u32 = 400;
const GAP: u32 = 4;
const BACKGROUND: Rgba<u8> = Rgba([24, 24, 28, 255]);

/// Join `<frame>.png` files in `directory` into `<name>.png` and describe it.
pub(super) fn join(directory: &Path, name: &str, frames: &[String]) -> Result<Value> {
    let images = frames
        .iter()
        .map(|frame| {
            let path = directory.join(format!("{frame}.png"));
            image::open(&path)
                .with_context(|| format!("Strip frame {} was not saved", path.display()))
                .map(|image| image.to_rgba8())
        })
        .collect::<Result<Vec<_>>>()?;
    let sheet = arrange(&images);
    let path = directory.join(format!("{name}.png"));
    sheet
        .save(&path)
        .with_context(|| format!("Could not save strip {}", path.display()))?;
    let frame_paths: Vec<_> = frames
        .iter()
        .map(|frame| directory.join(format!("{frame}.png")))
        .collect();
    Ok(json!({
        "name": name,
        "png_path": path,
        "saved": true,
        "frames": frame_paths,
        "layout": format!("{} frames, {COLUMNS} to a row, left to right then down, in phase order", frames.len()),
    }))
}

fn arrange(images: &[RgbaImage]) -> RgbaImage {
    let cell = |image: &RgbaImage| {
        let height =
            (image.height() as u64 * CELL_WIDTH as u64 / image.width().max(1) as u64).max(1) as u32;
        resize(image, CELL_WIDTH, height, FilterType::Triangle)
    };
    let cells: Vec<_> = images.iter().map(cell).collect();
    let columns = cells.len().clamp(1, COLUMNS) as u32;
    let rows = cells.len().div_ceil(COLUMNS) as u32;
    let height = cells.iter().map(RgbaImage::height).max().unwrap_or(1);
    let mut sheet = RgbaImage::from_pixel(
        columns * CELL_WIDTH + (columns - 1) * GAP,
        rows * height + rows.saturating_sub(1) * GAP,
        BACKGROUND,
    );
    for (index, cell) in cells.iter().enumerate() {
        let (column, row) = (index as u32 % columns, index as u32 / columns);
        overlay(
            &mut sheet,
            cell,
            (column * (CELL_WIDTH + GAP)) as i64,
            (row * (height + GAP)) as i64,
        );
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_frames_out_in_rows_of_four() {
        let frames: Vec<_> = (0..6)
            .map(|shade| RgbaImage::from_pixel(800, 450, Rgba([shade * 40, 0, 0, 255])))
            .collect();
        let sheet = arrange(&frames);
        assert_eq!(sheet.dimensions(), (4 * 400 + 3 * GAP, 2 * 225 + GAP));
        // The sixth frame is second in the second row.
        assert_eq!(sheet.get_pixel(404 + 10, 225 + GAP + 10)[0], 200);
        assert_eq!(*sheet.get_pixel(3 * 404 + 10, 225 + GAP + 10), BACKGROUND);
    }
}
