//! Clearance against closed and open shells: a box, an open cup and two nested cups.

use glam::Vec3;

use crate::clearance::{Pairs, Shells, Surface, measure};
use crate::skinning::PosedPart;

/// Box faces as outward-facing quads, corners counter-clockwise seen from outside.
const FACES: [([usize; 4], &str); 6] = [
    ([0, 1, 3, 2], "-x"),
    ([4, 6, 7, 5], "+x"),
    ([0, 4, 5, 1], "-y"),
    ([2, 3, 7, 6], "+y"),
    ([0, 2, 6, 4], "-z"),
    ([1, 5, 7, 3], "+z"),
];

/// A box of half-size `half` around `center`, without the faces named in `open`.
fn cuboid(label: &str, center: Vec3, half: f32, open: &[&str]) -> PosedPart {
    // Corner bits: x = 4, y = 2, z = 1.
    let positions: Vec<Vec3> = (0..8)
        .map(|corner: u32| {
            let sign = |bit: u32| if corner & bit == 0 { -1. } else { 1. };
            center + Vec3::new(sign(4), sign(2), sign(1)) * half
        })
        .collect();
    let mut indices = Vec::new();
    for (quad, name) in FACES {
        if open.contains(&name) {
            continue;
        }
        let [a, b, c, d] = quad.map(|corner| corner as u32);
        indices.extend([a, b, c, a, c, d]);
    }
    let count = positions.len();
    PosedPart {
        label: label.to_owned(),
        material: "test".to_owned(),
        normals: vec![Vec3::Y; count],
        colors: vec![[1.; 4]; count],
        positions,
        uvs: Vec::new(),
        tangents: None,
        indices,
        surface: steelgum::rendering::material::PbrMaterial::plain(1., 0.),
        joint_names: vec!["spine".to_owned()],
        dominant: vec![Some(0); count],
    }
}

fn points(label: &str, positions: &[Vec3]) -> PosedPart {
    let mut part = cuboid(label, Vec3::ZERO, 1., &["-x", "+x", "-y", "+y", "-z", "+z"]);
    part.positions = positions.to_vec();
    part.normals = vec![Vec3::Y; positions.len()];
    part.colors = vec![[1.; 4]; positions.len()];
    part.dominant = vec![Some(0); positions.len()];
    part
}

#[test]
fn faces_wound_outward() {
    let part = cuboid("box", Vec3::ZERO, 0.5, &[]);
    for triangle in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|corner| part.positions[triangle[corner] as usize]);
        let normal = (b - a).cross(c - a);
        assert!(normal.dot((a + b + c) / 3.) > 0., "{triangle:?}");
    }
}

#[test]
fn a_closed_box_signs_deep_points_inside() {
    let surface = Surface::new(&[cuboid("box", Vec3::ZERO, 0.2, &[])]);
    assert_eq!(
        surface.shells(),
        Shells {
            closed: 1,
            open: 0,
            inside_out: 0
        }
    );
    // Deep inside, far beyond any sign radius, is still inside a closed shell.
    let deep = surface.distance(Vec3::new(0.05, 0., 0.), 0.015).unwrap();
    assert!(
        (deep.distance + 0.15).abs() < 1e-5 && !deep.unsigned,
        "{deep:?}"
    );
    // Beside an edge and a corner the nearest point is shared, and still outside.
    for point in [Vec3::new(0.3, 0.3, 0.), Vec3::new(0.3, 0.3, 0.3)] {
        let outside = surface.distance(point, 0.015).unwrap();
        assert!(
            outside.distance > 0. && !outside.unsigned,
            "{point} {outside:?}"
        );
    }
    let report = measure(
        &[points("probe", &[Vec3::ZERO, Vec3::new(0., 0.21, 0.)])],
        &surface,
        0.005,
    );
    assert_eq!((report.through, report.unsigned), (1, 0));
    assert!(!report.inner_open);
    assert!(
        (report.min_distance.unwrap() + 0.2).abs() < 1e-4,
        "{report:?}"
    );
}

#[test]
fn a_closed_box_wound_inside_out_keeps_its_inside() {
    let mut part = cuboid("box", Vec3::ZERO, 0.2, &[]);
    for triangle in part.indices.as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    let surface = Surface::new(std::slice::from_ref(&part));
    assert_eq!(
        surface.shells(),
        Shells {
            closed: 1,
            open: 0,
            inside_out: 1
        }
    );
    let deep = surface.distance(Vec3::new(0.05, 0., 0.), 0.015).unwrap();
    assert!((deep.distance + 0.15).abs() < 1e-5, "{deep:?}");
    let outside = surface.distance(Vec3::new(0.3, 0., 0.), 0.015).unwrap();
    assert!((outside.distance - 0.1).abs() < 1e-5, "{outside:?}");

    // With one face flipped the winding disagrees, so the shell has no reliable inside.
    let mut part = cuboid("box", Vec3::ZERO, 0.2, &[]);
    part.indices[..6].reverse();
    let surface = Surface::new(&[part]);
    assert_eq!(
        surface.shells(),
        Shells {
            closed: 0,
            open: 1,
            inside_out: 0
        }
    );
    assert!(
        surface
            .distance(Vec3::new(0.05, 0., 0.), 0.015)
            .unwrap()
            .unsigned
    );
}

#[test]
fn an_open_shell_signs_only_nearby_points() {
    // A cup open at the top: no inside, so only points near a face take its side.
    let cup = Surface::new(&[cuboid("cup", Vec3::ZERO, 0.2, &["+y"])]);
    assert_eq!(
        cup.shells(),
        Shells {
            closed: 0,
            open: 1,
            inside_out: 0
        }
    );
    let near = cup.distance(Vec3::new(0.19, 0., 0.), 0.015).unwrap();
    assert!(
        (near.distance + 0.01).abs() < 1e-5 && !near.unsigned,
        "{near:?}"
    );
    let far = cup.distance(Vec3::new(0.05, 0., 0.), 0.015).unwrap();
    assert!(
        (far.distance - 0.15).abs() < 1e-5 && far.unsigned,
        "{far:?}"
    );
    // Beside the open rim a point is outside, however near.
    let rim = cup.distance(Vec3::new(0.19, 0.205, 0.), 0.015).unwrap();
    assert!(rim.distance > 0. && !rim.unsigned, "{rim:?}");
    let report = measure(
        &[points(
            "probe",
            &[Vec3::new(0.19, 0., 0.), Vec3::new(0.05, 0., 0.)],
        )],
        &cup,
        0.005,
    );
    assert!(report.inner_open);
    assert_eq!((report.through, report.unsigned), (1, 1));
    assert!((report.min_distance.unwrap() + 0.01).abs() < 1e-4);
}

#[test]
fn nested_open_shells_are_not_reported_through_each_other() {
    // Two cups, one 5 cm inside the other, like a shirt under a jacket.
    let small = cuboid("small", Vec3::ZERO, 0.15, &["+y"]);
    let large = cuboid("large", Vec3::ZERO, 0.2, &["+y"]);
    // The small cup sits behind the large one's faces, but 5 cm away: unsigned, not through.
    let report = measure(
        std::slice::from_ref(&small),
        &Surface::new(std::slice::from_ref(&large)),
        0.005,
    );
    assert_eq!(report.through, 0, "{report:?}");
    assert_eq!(report.unsigned, report.vertices);
    assert!((report.min_distance.unwrap() - 0.05).abs() < 1e-4);
    assert!(report.closest.as_ref().unwrap().unsigned);
    // With a gap whose sign radius reaches it, the facing counts again.
    let wide = measure(
        std::slice::from_ref(&small),
        &Surface::new(std::slice::from_ref(&large)),
        0.02,
    );
    assert_eq!((wide.through, wide.unsigned), (wide.vertices, 0));
    // The large cup measured against the small one stays outside.
    let outer = measure(&[large], &Surface::new(&[small]), 0.005);
    assert_eq!(outer.through, 0);
}

#[test]
fn a_closed_body_with_an_open_garment_keeps_both_rules() {
    let body = cuboid("body", Vec3::ZERO, 0.2, &[]);
    let briefs = cuboid("briefs", Vec3::new(0., -0.1, 0.), 0.21, &["+y", "-y"]);
    let surface = Surface::new(&[body, briefs]);
    assert_eq!(
        surface.shells(),
        Shells {
            closed: 1,
            open: 1,
            inside_out: 0
        }
    );
    // Deep in the body's upper half, nearest the body: inside.
    let inside = surface.distance(Vec3::new(0., 0.15, 0.), 0.015).unwrap();
    assert!(inside.distance < 0. && !inside.unsigned, "{inside:?}");
}

#[test]
fn pairs_default_to_the_first_asset() {
    assert_eq!(Pairs::default().resolve(3), vec![(1, 0), (2, 0)]);
    assert_eq!(Pairs::All.resolve(3), vec![(1, 0), (2, 0), (2, 1)]);
    assert!(Pairs::First.resolve(1).is_empty());
    assert_eq!(Pairs::List(vec![(2, 1)]).resolve(3), vec![(2, 1)]);
}
