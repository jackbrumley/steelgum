//! Overlay lines and markers for an animation strip, and the ground plane,
//! in the same space as the posed geometry.

use glam::{Vec2, Vec3};
use steelgum::animation::Skeleton;
use steelgum::rendering::model::MeshPart;

use super::super::camera::Bounds;

/// sRGB colour components from 0 to 1.
pub(crate) type Colour = [f32; 3];

const BONE: Colour = [1., 0.85, 0.2];
const CONTACT: Colour = [0.2, 0.95, 0.35];
const LIFTED: Colour = [0.55, 0.57, 0.6];
/// A joint picked in the Asset Studio.
const SELECTED: Colour = [0.2, 0.9, 1.];
/// Trail colours, one per traced joint in turn.
const TRAILS: [Colour; 6] = [
    [0.95, 0.35, 0.3],
    [0.3, 0.6, 1.],
    [0.95, 0.55, 0.95],
    [0.3, 0.9, 0.9],
    [1., 0.6, 0.2],
    [0.7, 0.95, 0.3],
];
/// Linear tile colours of the checked ground.
const GROUND: [[f32; 4]; 2] = [[0.3, 0.31, 0.33, 1.], [0.2, 0.21, 0.23, 1.]];
/// Tile sizes to choose from, in metres.
const TILES: [f32; 7] = [0.05, 0.1, 0.25, 0.5, 1., 2., 5.];
const MAX_TILES: f32 = 64.;

pub(crate) struct Line {
    pub(crate) from: Vec3,
    pub(crate) to: Vec3,
    pub(crate) colour: Colour,
}

/// A small sphere.
pub(crate) struct Dot {
    pub(crate) center: Vec3,
    pub(crate) radius: f32,
    pub(crate) colour: Colour,
}

/// A flat circle on the ground.
pub(crate) struct Ring {
    pub(crate) center: Vec3,
    pub(crate) radius: f32,
    pub(crate) colour: Colour,
}

/// What one frame draws over the geometry.
#[derive(Default)]
pub(crate) struct Overlay {
    pub(crate) lines: Vec<Line>,
    pub(crate) dots: Vec<Dot>,
    pub(crate) rings: Vec<Ring>,
}

impl Overlay {
    /// A line from each joint to its parent and a dot at each joint.
    /// `scale` is the subject's size, so markers suit any model.
    pub(crate) fn skeleton(&mut self, skeleton: &Skeleton, world: &[glam::Mat4], scale: f32) {
        for (index, joint) in skeleton.joints().iter().enumerate() {
            let head = world[index].w_axis.truncate();
            if let Some(parent) = joint.parent {
                self.lines.push(Line {
                    from: world[parent].w_axis.truncate(),
                    to: head,
                    colour: BONE,
                });
            }
            self.dots.push(Dot {
                center: head,
                radius: scale * 0.006,
                colour: BONE,
            });
        }
    }

    /// Mark one joint: a large dot, its bone to the parent and the bones to
    /// its children, so a joint picked in a list stands out in the view.
    pub(crate) fn highlight(
        &mut self,
        skeleton: &Skeleton,
        world: &[glam::Mat4],
        joint: usize,
        scale: f32,
    ) {
        let head = world[joint].w_axis.truncate();
        for (index, other) in skeleton.joints().iter().enumerate() {
            let parent_bone = Some(index) == skeleton.joints()[joint].parent;
            if parent_bone || other.parent == Some(joint) {
                self.lines.push(Line {
                    from: head,
                    to: world[index].w_axis.truncate(),
                    colour: SELECTED,
                });
            }
        }
        self.dots.push(Dot {
            center: head,
            radius: scale * 0.015,
            colour: SELECTED,
        });
    }

    /// The `number`th traced joint's path, and where it is now.
    pub(crate) fn trail(&mut self, number: usize, path: &[Vec3], here: Vec3, scale: f32) {
        let colour = TRAILS[number % TRAILS.len()];
        for pair in path.windows(2) {
            self.lines.push(Line {
                from: pair[0],
                to: pair[1],
                colour,
            });
        }
        self.dots.push(Dot {
            center: here,
            radius: scale * 0.01,
            colour,
        });
    }

    /// A ring on the ground under a contact joint: bright while it touches the ground.
    pub(crate) fn contact(&mut self, joint: Vec3, ground: f32, touching: bool, scale: f32) {
        let foot = Vec3::new(joint.x, ground + scale * 0.002, joint.z);
        if touching {
            self.rings.push(Ring {
                center: foot,
                radius: scale * 0.04,
                colour: CONTACT,
            });
            self.lines.push(Line {
                from: foot,
                to: joint,
                colour: CONTACT,
            });
            self.dots.push(Dot {
                center: joint,
                radius: scale * 0.012,
                colour: CONTACT,
            });
        } else {
            self.rings.push(Ring {
                center: foot,
                radius: scale * 0.02,
                colour: LIFTED,
            });
        }
    }
}

/// A checked floor at height `y` around the subject's `bounds`, its tiles
/// shifted by `scroll` so a treadmill view shows the ground moving.
pub(crate) fn ground(bounds: &Bounds, y: f32, scroll: Vec3) -> MeshPart {
    let size = Vec3::from_array(bounds.size());
    let tile = tile_size(size.y.max(size.x).max(size.z));
    let margin = size.max_element() * 0.5 + tile;
    let min = Vec2::new(bounds.min[0], bounds.min[2]) - Vec2::splat(margin);
    let max = Vec2::new(bounds.max[0], bounds.max[2]) + Vec2::splat(margin);
    let tile = tile.max((max - min).max_element() / MAX_TILES);
    let offset = Vec2::new(scroll.x, scroll.z);
    // The first tile edge at or before the floor's edge, on the scrolled grid.
    let first = |low: f32, shift: f32| ((low - shift) / tile).floor();
    let (first_x, first_z) = (first(min.x, offset.x), first(min.y, offset.y));
    let mut part = MeshPart {
        positions: Vec::new(),
        normals: Vec::new(),
        colors: Vec::new(),
        indices: Vec::new(),
        roughness: 1.,
        metallic: 0.,
        uvs: Vec::new(),
        tangents: None,
        material: None,
    };
    let mut column = first_x;
    while offset.x + column * tile < max.x {
        let mut row = first_z;
        while offset.y + row * tile < max.y {
            let low = Vec2::new(offset.x + column * tile, offset.y + row * tile).max(min);
            let high = Vec2::new(
                offset.x + (column + 1.) * tile,
                offset.y + (row + 1.) * tile,
            )
            .min(max);
            if high.x > low.x && high.y > low.y {
                let shade = GROUND[(column + row).rem_euclid(2.) as usize];
                quad(&mut part, low, high, y, shade);
            }
            row += 1.;
        }
        column += 1.;
    }
    part
}

/// A tile about a quarter of the subject's size, from a set of round sizes.
fn tile_size(subject: f32) -> f32 {
    let wanted = subject / 4.;
    TILES
        .into_iter()
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
        .unwrap_or(1.)
}

fn quad(part: &mut MeshPart, low: Vec2, high: Vec2, y: f32, colour: [f32; 4]) {
    let start = part.positions.len() as u32;
    for (x, z) in [
        (low.x, low.y),
        (high.x, low.y),
        (high.x, high.y),
        (low.x, high.y),
    ] {
        part.positions.push([x, y, z]);
        part.normals.push([0., 1., 0.]);
        part.colors.push(colour);
    }
    // Counter-clockwise seen from above, so the face points up.
    part.indices
        .extend([0, 2, 1, 0, 3, 2].map(|corner| start + corner));
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Bounds = Bounds {
        min: [-0.3, 0., -0.2],
        max: [0.3, 1.8, 0.2],
    };

    fn tiles(part: &MeshPart) -> usize {
        part.indices.len() / 6
    }

    #[test]
    fn the_ground_covers_the_subject_and_faces_up() {
        let part = ground(&BODY, 0., Vec3::ZERO);
        assert!(tiles(&part) > 4);
        let xs: Vec<f32> = part.positions.iter().map(|p| p[0]).collect();
        let lowest = xs.iter().copied().fold(f32::INFINITY, f32::min);
        let highest = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(lowest < -0.3 && highest > 0.3);
        assert!(part.positions.iter().all(|p| p[1] == 0.));
        // The first triangle's winding gives an upward normal.
        let [a, b, c] =
            [0, 1, 2].map(|i| Vec3::from_array(part.positions[part.indices[i] as usize]));
        assert!((b - a).cross(c - a).y > 0.);
    }

    #[test]
    fn scrolling_moves_the_tiles_but_not_the_edges() {
        let still = ground(&BODY, 0., Vec3::ZERO);
        let moved = ground(&BODY, 0., Vec3::new(0., 0., 0.2));
        let edge = |part: &MeshPart| {
            part.positions
                .iter()
                .map(|p| p[2])
                .fold(f32::INFINITY, f32::min)
        };
        assert!((edge(&still) - edge(&moved)).abs() < 1e-5);
        assert_ne!(still.positions, moved.positions);
        // A full two-tile scroll looks the same again.
        let tile = tile_size(1.8);
        let around = ground(&BODY, 0., Vec3::new(2. * tile, 0., 0.));
        assert_eq!(still.colors, around.colors);
    }

    #[test]
    fn contacts_light_up_only_while_touching() {
        let mut overlay = Overlay::default();
        overlay.contact(Vec3::new(0.1, 0.05, 0.), 0., true, 1.8);
        overlay.contact(Vec3::new(0.1, 0.4, 0.), 0., false, 1.8);
        assert_eq!(overlay.rings[0].colour, CONTACT);
        assert_eq!(overlay.rings[1].colour, LIFTED);
        assert_eq!(overlay.dots.len(), 1);
    }
}
