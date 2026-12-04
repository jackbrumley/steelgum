//! Join an animation strip's frames into one labelled grid: a row per view,
//! a column per time, the view's name before each row and the time on each frame.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use image::imageops::overlay;
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

use super::font;

const GAP: u32 = 4;
const PADDING: u32 = 6;
const SCALE: u32 = 2;
const BACKGROUND: Rgba<u8> = Rgba([24, 24, 28, 255]);
const LABEL: Rgba<u8> = Rgba([236, 236, 240, 255]);
const LABEL_BACK: Rgba<u8> = Rgba([16, 16, 20, 200]);

/// The image file for one view at one time, by the time's position in the strip.
pub(crate) fn frame_path(directory: &Path, view: &str, index: usize) -> PathBuf {
    directory.join(format!("{view}-{index:03}.png"))
}

/// The label printed for a time.
pub(crate) fn time_label(time: f32) -> String {
    format!("{time:.2} s")
}

/// Where each frame sits in the grid, in pixels: left, top.
pub(crate) fn cell_origin(row: usize, column: usize, cell: [u32; 2], header: u32) -> (u32, u32) {
    (
        header + column as u32 * (cell[0] + GAP),
        row as u32 * (cell[1] + GAP),
    )
}

/// The width of the row headers holding the view names.
pub(crate) fn header_width(views: &[String]) -> u32 {
    views
        .iter()
        .map(|view| font::text_width(view, SCALE))
        .max()
        .unwrap_or(0)
        + 2 * PADDING
}

/// Arrange frames read from `directory` into `<directory>/strip.png` and describe the layout.
pub(crate) fn join(
    directory: &Path,
    views: &[String],
    times: &[f32],
    cell: [u32; 2],
) -> Result<Value> {
    let mut frames = Vec::with_capacity(views.len());
    for view in views {
        let row = (0..times.len())
            .map(|index| {
                let path = frame_path(directory, view, index);
                image::open(&path)
                    .with_context(|| format!("Strip frame {} was not saved", path.display()))
                    .map(|image| image.to_rgba8())
            })
            .collect::<Result<Vec<_>>>()?;
        frames.push(row);
    }
    let sheet = arrange(views, times, &frames, cell)?;
    let path = directory.join("strip.png");
    sheet
        .save(&path)
        .with_context(|| format!("Could not save strip {}", path.display()))?;
    Ok(json!({
        "png_path": path,
        "size": [sheet.width(), sheet.height()],
        "rows": views,
        "columns": times.iter().map(|time| time_label(*time)).collect::<Vec<_>>(),
        "cell": cell,
        "reading": "A row per view, named on the left; a column per time, left to right, labelled in each frame's top left corner.",
    }))
}

/// Lay out `frames[view][time]` with labels.
pub(crate) fn arrange(
    views: &[String],
    times: &[f32],
    frames: &[Vec<RgbaImage>],
    cell: [u32; 2],
) -> Result<RgbaImage> {
    ensure!(
        frames.len() == views.len() && frames.iter().all(|row| row.len() == times.len()),
        "The strip needs one frame per view and time"
    );
    let header = header_width(views);
    let columns = times.len() as u32;
    let rows = views.len() as u32;
    let mut sheet = RgbaImage::from_pixel(
        header + columns * cell[0] + columns.saturating_sub(1) * GAP,
        rows * cell[1] + rows.saturating_sub(1) * GAP,
        BACKGROUND,
    );
    let text_height = font::HEIGHT * SCALE;
    for (row, (view, images)) in views.iter().zip(frames).enumerate() {
        let (_, top) = cell_origin(row, 0, cell, header);
        let middle = top + cell[1].saturating_sub(text_height) / 2;
        font::draw(&mut sheet, PADDING, middle, view, SCALE, LABEL)?;
        for (column, (time, image)) in times.iter().zip(images).enumerate() {
            ensure!(
                image.dimensions() == (cell[0], cell[1]),
                "Frame {view} at {time} s is {:?}, not {cell:?}",
                image.dimensions()
            );
            let (left, top) = cell_origin(row, column, cell, header);
            overlay(&mut sheet, image, i64::from(left), i64::from(top));
            let label = time_label(*time);
            let back = RgbaImage::from_pixel(
                font::text_width(&label, SCALE) + 2 * PADDING,
                text_height + 2 * PADDING,
                LABEL_BACK,
            );
            overlay(&mut sheet, &back, i64::from(left), i64::from(top));
            font::draw(
                &mut sheet,
                left + PADDING,
                top + PADDING,
                &label,
                SCALE,
                LABEL,
            )?;
        }
    }
    Ok(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_views_and_columns_are_times() -> Result<()> {
        let views = vec!["front".to_owned(), "side".to_owned()];
        let times = [0., 0.5, 1.];
        let cell = [64, 48];
        let colour = |row: usize, column: usize| Rgba([row as u8 * 100, column as u8 * 80, 0, 255]);
        let frames: Vec<Vec<RgbaImage>> = (0..2)
            .map(|row| {
                (0..3)
                    .map(|column| RgbaImage::from_pixel(64, 48, colour(row, column)))
                    .collect()
            })
            .collect();
        let sheet = arrange(&views, &times, &frames, cell)?;
        let header = header_width(&views);
        assert_eq!(sheet.width(), header + 3 * 64 + 2 * GAP);
        assert_eq!(sheet.height(), 2 * 48 + GAP);
        for row in 0..2 {
            for column in 0..3 {
                let (left, top) = cell_origin(row, column, cell, header);
                // The bottom right of each cell is clear of its label.
                assert_eq!(
                    sheet.get_pixel(left + 60, top + 44),
                    &colour(row, column),
                    "row {row}, column {column}"
                );
            }
        }
        // The view name is drawn in the header.
        let header_pixels = (0..header)
            .flat_map(|x| (0..48).map(move |y| (x, y)))
            .filter(|&(x, y)| *sheet.get_pixel(x, y) == LABEL)
            .count();
        assert!(header_pixels > 20);
        assert!(arrange(&views, &times, &frames[..1], cell).is_err());
        Ok(())
    }

    #[test]
    fn labels_times_and_names_frames() {
        assert_eq!(time_label(0.5), "0.50 s");
        assert_eq!(
            frame_path(Path::new("/tmp/x"), "side", 7),
            Path::new("/tmp/x/side-007.png")
        );
    }
}
