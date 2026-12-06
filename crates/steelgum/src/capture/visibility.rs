//! Visibility reports: which scene objects a captured frame actually shows.
//!
//! A screenshot alone cannot tell an agent that the door it framed is
//! hidden behind a wall, or that the frame is a flat colour. When a shot
//! asks for `visibility`, or names `focus` objects, the renderer draws an ID
//! pass beside the image: every drawn mesh in a flat colour that encodes its
//! scene object ([`object_color`]), and every other drawing, such as the
//! player's body, in [`UNLISTED_CODE`]. [`measure`] reads that pass and
//! each object's triangles in clip space and reports, by stable object ID,
//! the visible pixels, the on-screen box, the share of the projected area
//! that is visible and a [`VisibilityState`]. It needs no GPU, so its rules
//! are tested directly.

use std::collections::{BTreeMap, HashMap};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod raster;

pub use raster::{ClipTriangle, Placement};

/// The ID-pass code of a drawing that is not a scene object.
pub const UNLISTED_CODE: u32 = 0x00FF_FFFF;
/// A visible share at or above this counts as fully visible. The projected
/// area is counted on the CPU, whose pixel coverage can differ from the
/// GPU's along an object's edges.
pub const FULLY_VISIBLE_SHARE: f32 = 0.95;
/// Largest difference per colour channel across a frame that still counts
/// as one flat colour, allowing for dithering.
const FLAT_TOLERANCE: u8 = 3;

/// What one screenshot shows of the scene's objects.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VisibilityReport {
    /// The frame's size in pixels.
    pub width: u32,
    pub height: u32,
    /// Objects whose projection reaches the frame, and every focus object,
    /// by stable object ID.
    pub objects: BTreeMap<String, ObjectVisibility>,
    /// Drawn objects in front of the camera but outside the frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off_screen: Vec<String>,
    /// Drawn objects entirely behind the camera.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub behind_camera: Vec<String>,
    /// Problems with the frame or the focus objects, in plain words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// CPU time spent projecting the objects and reading the ID pass, in
    /// milliseconds. The GPU's share shows in the screenshot's frame time.
    pub cpu_ms: f64,
}

/// One object's share of a frame.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectVisibility {
    pub state: VisibilityState,
    /// Pixels of the frame that show this object.
    pub visible_pixels: u64,
    /// Pixels the object would cover if nothing stood in front of it.
    pub projected_pixels: u64,
    /// `visible_pixels` over `projected_pixels`, from 0 to 1.
    pub visible_share: f64,
    /// The box around the visible pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_box: Option<ScreenBox>,
    /// The scene object covering most of this object's hidden pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_behind: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityState {
    /// At least [`FULLY_VISIBLE_SHARE`] of its projected area shows.
    Visible,
    /// Some of it shows, the rest is covered.
    PartlyHidden,
    /// It lies in the frame, but none of it shows.
    Hidden,
    /// In front of the camera, but outside the frame.
    OffScreen,
    /// Entirely behind the camera.
    BehindCamera,
}

/// A box of pixels, from the top-left of the frame.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenBox {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

/// One scene object as drawn: its ID-pass code and its triangles in clip
/// space.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnObject {
    pub id: String,
    pub code: u32,
    pub triangles: Vec<ClipTriangle>,
}

/// An ID pass read back from the GPU: `width` × `height` RGBA bytes, rows
/// from the top.
#[derive(Clone, Copy, Debug)]
pub struct IdFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// The ID-pass code of the object at `index` in a run's object table.
/// Code 0 is the background. Fails once the codes would reach
/// [`UNLISTED_CODE`].
pub fn object_code(index: usize) -> Result<u32, String> {
    u32::try_from(index + 1)
        .ok()
        .filter(|code| *code < UNLISTED_CODE)
        .ok_or_else(|| format!("An ID pass holds at most {} objects", UNLISTED_CODE - 1))
}

/// The sRGB colour an ID pass draws `code` in.
pub fn object_color(code: u32) -> [u8; 3] {
    let [_, red, green, blue] = code.to_be_bytes();
    [red, green, blue]
}

fn code_at(rgba: &[u8]) -> u32 {
    u32::from_be_bytes([0, rgba[0], rgba[1], rgba[2]])
}

/// Read an ID pass against the drawn objects and build the report.
/// `focus` names the objects the capture is about: each one gets an entry
/// whatever its state, and a warning unless it is visible.
pub fn measure(
    frame: IdFrame<'_>,
    objects: &[DrawnObject],
    focus: &[String],
) -> Result<VisibilityReport, String> {
    let pixels = (frame.width as usize) * (frame.height as usize);
    if frame.rgba.len() != pixels * 4 {
        return Err(format!(
            "The ID pass holds {} bytes, not the {} of a {}×{} RGBA frame",
            frame.rgba.len(),
            pixels * 4,
            frame.width,
            frame.height
        ));
    }
    let codes: Vec<u32> = frame
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| code_at(pixel))
        .collect();
    let shown = Shown::count(&codes, frame.width);
    let by_code: HashMap<u32, &str> = objects
        .iter()
        .map(|object| (object.code, object.id.as_str()))
        .collect();
    let mut report = VisibilityReport {
        width: frame.width,
        height: frame.height,
        objects: BTreeMap::new(),
        off_screen: Vec::new(),
        behind_camera: Vec::new(),
        warnings: Vec::new(),
        cpu_ms: 0.0,
    };
    let mut stamp = vec![0_u32; pixels];
    for (index, object) in objects.iter().enumerate() {
        let projection = project(object, &codes, frame.width, frame.height, &mut stamp, index);
        let entry = shown.entry(object, projection, &by_code);
        let focused = focus.contains(&object.id);
        match entry.state {
            VisibilityState::OffScreen if !focused => report.off_screen.push(object.id.clone()),
            VisibilityState::BehindCamera if !focused => {
                report.behind_camera.push(object.id.clone());
            }
            _ => {
                report.objects.insert(object.id.clone(), entry);
            }
        }
    }
    report.warnings = warnings(&report, &shown, &by_code, focus);
    Ok(report)
}

/// What the ID pass shows, per code.
struct Shown {
    pixels: HashMap<u32, (u64, ScreenBox)>,
    /// Pixels drawn by anything, scene object or not.
    drawn: u64,
}

impl Shown {
    fn count(codes: &[u32], width: u32) -> Self {
        let mut pixels: HashMap<u32, (u64, [u32; 4])> = HashMap::new();
        let mut drawn = 0;
        for (index, code) in codes.iter().enumerate() {
            if *code == 0 {
                continue;
            }
            drawn += 1;
            let (x, y) = pixel_of(index, width);
            let (count, bounds) = pixels.entry(*code).or_insert((0, [x, y, x, y]));
            *count += 1;
            *bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
        let pixels = pixels
            .into_iter()
            .map(|(code, (count, [left, top, right, bottom]))| {
                let screen_box = ScreenBox {
                    left,
                    top,
                    width: right - left + 1,
                    height: bottom - top + 1,
                };
                (code, (count, screen_box))
            })
            .collect();
        Self { pixels, drawn }
    }

    fn entry(
        &self,
        object: &DrawnObject,
        projection: Projection,
        by_code: &HashMap<u32, &str>,
    ) -> ObjectVisibility {
        let (visible, screen_box) = match self.pixels.get(&object.code) {
            Some((count, screen_box)) => (*count, Some(*screen_box)),
            None => (0, None),
        };
        let projected = projection.pixels;
        let share = match (visible, projected) {
            (0, _) => 0.0,
            (_, 0) => 1.0,
            _ => (visible as f64 / projected as f64).min(1.0),
        };
        let state = match (projection.placement, visible, projected) {
            (Placement::BehindCamera, 0, _) => VisibilityState::BehindCamera,
            (_, 0, 0) => VisibilityState::OffScreen,
            (_, 0, _) => VisibilityState::Hidden,
            _ if share >= f64::from(FULLY_VISIBLE_SHARE) => VisibilityState::Visible,
            _ => VisibilityState::PartlyHidden,
        };
        let hidden_behind = match state {
            VisibilityState::Hidden | VisibilityState::PartlyHidden => projection
                .covered_by
                .iter()
                .filter_map(|(code, count)| by_code.get(code).map(|id| (*count, *id)))
                .max()
                .map(|(_, id)| id.to_owned()),
            _ => None,
        };
        ObjectVisibility {
            state,
            visible_pixels: visible,
            projected_pixels: projected,
            visible_share: (share * 1000.0).round() / 1000.0,
            screen_box,
            hidden_behind,
        }
    }
}

fn pixel_of(index: usize, width: u32) -> (u32, u32) {
    let width = width as usize;
    // An index into a frame of u32 width and height fits in u32 per axis.
    ((index % width) as u32, (index / width) as u32)
}

/// Where one object's triangles fall, if nothing covered them.
struct Projection {
    placement: Placement,
    pixels: u64,
    /// Pixels of the projection the ID pass gives to another code, by code.
    covered_by: HashMap<u32, u64>,
}

/// Count the pixels `object` covers. `stamp` marks the pixels already
/// counted for this object, so triangles that overlap count once; it is
/// reused across objects without clearing by stamping `index + 1`.
fn project(
    object: &DrawnObject,
    codes: &[u32],
    width: u32,
    height: u32,
    stamp: &mut [u32],
    index: usize,
) -> Projection {
    // Object indexes come from codes below UNLISTED_CODE, so they fit.
    let mark = index as u32 + 1;
    let mut pixels = 0;
    let mut covered_by = HashMap::new();
    for triangle in &object.triangles {
        raster::cover_triangle(triangle, width, height, &mut |x, y| {
            let at = y as usize * width as usize + x as usize;
            if stamp[at] == mark {
                return;
            }
            stamp[at] = mark;
            pixels += 1;
            let code = codes[at];
            if code != object.code && code != 0 {
                *covered_by.entry(code).or_insert(0) += 1;
            }
        });
    }
    Projection {
        placement: raster::placement(&object.triangles),
        pixels,
        covered_by,
    }
}

/// The frame's own warnings, then one for each focus object not fully shown.
fn warnings(
    report: &VisibilityReport,
    shown: &Shown,
    by_code: &HashMap<u32, &str>,
    focus: &[String],
) -> Vec<String> {
    let mut warnings = Vec::new();
    if shown.drawn == 0 {
        warnings.push(
            "The frame shows nothing but the sky or the background: nothing drawn is on screen"
                .to_owned(),
        );
    }
    let unknown: u64 = (shown.pixels.iter())
        .filter(|(code, _)| **code != UNLISTED_CODE && !by_code.contains_key(code))
        .map(|(_, (count, _))| *count)
        .sum();
    if unknown > 0 {
        warnings.push(format!(
            "{unknown} pixels of the ID pass match no drawn object, so the counts may be off"
        ));
    }
    for id in focus {
        if let Some(warning) = focus_warning(id, report.objects.get(id)) {
            warnings.push(warning);
        }
    }
    warnings
}

fn focus_warning(id: &str, entry: Option<&ObjectVisibility>) -> Option<String> {
    let Some(entry) = entry else {
        return Some(format!(
            "{id} is not drawn in this view: no scene object with that ID has a mesh the camera shows"
        ));
    };
    let counts = format!(
        "{} of {} projected pixels visible",
        thousands(entry.visible_pixels),
        thousands(entry.projected_pixels)
    );
    // Covered by drawings that are no scene object, it names nothing.
    let behind = match entry.hidden_behind.as_deref() {
        Some(other) => format!(" behind {other}"),
        None => String::new(),
    };
    match entry.state {
        VisibilityState::Visible => None,
        VisibilityState::PartlyHidden => Some(format!("{id} is partly hidden{behind} ({counts})")),
        VisibilityState::Hidden => Some(format!("{id} is hidden{behind} ({counts})")),
        VisibilityState::OffScreen => Some(format!("{id} is outside the frame")),
        VisibilityState::BehindCamera => Some(format!("{id} is behind the camera")),
    }
}

/// A count with thousands separators, as in "5,210".
fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// A warning when every pixel of an RGBA frame is close to one colour.
pub fn blank_frame(rgba: &[u8]) -> Option<String> {
    let mut pixels = rgba.as_chunks::<4>().0.iter();
    let first = pixels.next()?;
    let (mut low, mut high) = (
        [first[0], first[1], first[2]],
        [first[0], first[1], first[2]],
    );
    for pixel in pixels {
        for channel in 0..3 {
            low[channel] = low[channel].min(pixel[channel]);
            high[channel] = high[channel].max(pixel[channel]);
        }
        if (0..3).any(|channel| high[channel] - low[channel] > FLAT_TOLERANCE) {
            return None;
        }
    }
    Some(format!(
        "The frame is blank: every pixel is close to one colour, #{:02x}{:02x}{:02x}",
        first[0], first[1], first[2]
    ))
}

#[cfg(test)]
#[path = "visibility_tests.rs"]
mod tests;
