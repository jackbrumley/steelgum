use super::*;

const SIZE: u32 = 10;

/// A front-facing square from `low` to `high` in device coordinates, at
/// `depth` (1 is the near plane), drawn by an orthographic camera (`w` 1).
fn square(low: [f32; 2], high: [f32; 2], depth: f32) -> Vec<ClipTriangle> {
    let corner = |x: f32, y: f32| [x, y, depth, 1.0];
    let (a, b, c, d) = (
        corner(low[0], low[1]),
        corner(high[0], low[1]),
        corner(high[0], high[1]),
        corner(low[0], high[1]),
    );
    // Counter-clockwise in device coordinates: the front.
    vec![
        ClipTriangle {
            corners: [a, b, c],
            two_sided: false,
        },
        ClipTriangle {
            corners: [a, c, d],
            two_sided: false,
        },
    ]
}

fn object(id: &str, code: u32, triangles: Vec<ClipTriangle>) -> DrawnObject {
    DrawnObject {
        id: id.into(),
        code,
        triangles,
    }
}

/// A `SIZE` × `SIZE` ID pass with `code` painted over pixel boxes
/// `[left, top, right, bottom)`, later boxes over earlier ones.
fn id_pass(boxes: &[(u32, [u32; 4])]) -> Vec<u8> {
    let mut rgba = vec![0; (SIZE * SIZE * 4) as usize];
    for (code, [left, top, right, bottom]) in boxes {
        for y in *top..*bottom {
            for x in *left..*right {
                let at = ((y * SIZE + x) * 4) as usize;
                let [red, green, blue] = object_color(*code);
                rgba[at..at + 4].copy_from_slice(&[red, green, blue, 255]);
            }
        }
    }
    rgba
}

fn frame(rgba: &[u8]) -> IdFrame<'_> {
    IdFrame {
        width: SIZE,
        height: SIZE,
        rgba,
    }
}

fn count(triangles: &[ClipTriangle]) -> u64 {
    let mut pixels = std::collections::BTreeSet::new();
    for triangle in triangles {
        raster::cover_triangle(triangle, SIZE, SIZE, &mut |x, y| {
            pixels.insert((x, y));
        });
    }
    pixels.len() as u64
}

#[test]
fn a_square_covers_the_pixel_centres_inside_it_once() {
    // -0.5 to 0.5 spans pixels 2.5 to 7.5: centres 2 to 6 on each axis.
    assert_eq!(count(&square([-0.5, -0.5], [0.5, 0.5], 0.5)), 25);
    // The whole frame, and beyond it, is the whole frame.
    assert_eq!(count(&square([-2.0, -2.0], [2.0, 2.0], 0.5)), 100);
}

#[test]
fn the_back_of_a_one_sided_face_is_not_drawn() {
    let mut back = square([-0.5, -0.5], [0.5, 0.5], 0.5);
    for triangle in &mut back {
        triangle.corners.swap(1, 2);
    }
    assert_eq!(count(&back), 0);
    for triangle in &mut back {
        triangle.two_sided = true;
    }
    assert_eq!(count(&back), 25);
}

#[test]
fn geometry_nearer_than_the_near_plane_or_behind_the_eye_is_clipped() {
    // Depth above w is nearer than the near plane.
    assert_eq!(count(&square([-0.5, -0.5], [0.5, 0.5], 1.5)), 0);
    let behind: Vec<_> = square([-0.5, -0.5], [0.5, 0.5], 0.5)
        .into_iter()
        .map(|mut triangle| {
            for corner in &mut triangle.corners {
                corner[3] = -1.0;
            }
            triangle
        })
        .collect();
    assert_eq!(raster::placement(&behind), Placement::BehindCamera);
    assert_eq!(count(&behind), 0);
}

#[test]
fn a_box_in_view_is_visible_with_its_screen_box() {
    let rgba = id_pass(&[(1, [2, 2, 7, 7])]);
    let objects = [object("door", 1, square([-0.5, -0.5], [0.5, 0.5], 0.5))];
    let report = measure(frame(&rgba), &objects, &[]).unwrap();
    let door = &report.objects["door"];
    assert_eq!(door.state, VisibilityState::Visible);
    assert_eq!((door.visible_pixels, door.projected_pixels), (25, 25));
    assert_eq!(door.visible_share, 1.0);
    assert_eq!(
        door.screen_box,
        Some(ScreenBox {
            left: 2,
            top: 2,
            width: 5,
            height: 5
        })
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn an_object_behind_a_wall_is_hidden_and_names_the_wall() {
    // The wall covers the whole door; the ID pass shows only the wall.
    let rgba = id_pass(&[(2, [0, 0, 10, 10])]);
    let objects = [
        object("door-3", 1, square([-0.5, -0.5], [0.5, 0.5], 0.2)),
        object("wall-2", 2, square([-1.0, -1.0], [1.0, 1.0], 0.6)),
    ];
    let report = measure(frame(&rgba), &objects, &["door-3".into()]).unwrap();
    let door = &report.objects["door-3"];
    assert_eq!(door.state, VisibilityState::Hidden);
    assert_eq!((door.visible_pixels, door.projected_pixels), (0, 25));
    assert_eq!(door.hidden_behind.as_deref(), Some("wall-2"));
    assert_eq!(door.screen_box, None);
    assert_eq!(
        report.warnings,
        ["door-3 is hidden behind wall-2 (0 of 25 projected pixels visible)"]
    );
}

#[test]
fn a_partly_covered_object_reports_its_share() {
    // The wall covers the door's left two columns.
    let rgba = id_pass(&[(1, [2, 2, 7, 7]), (2, [0, 0, 4, 10])]);
    let objects = [
        object("door", 1, square([-0.5, -0.5], [0.5, 0.5], 0.2)),
        object("wall", 2, square([-1.0, -1.0], [-0.2, 1.0], 0.6)),
    ];
    let report = measure(frame(&rgba), &objects, &["door".into()]).unwrap();
    let door = &report.objects["door"];
    assert_eq!(door.state, VisibilityState::PartlyHidden);
    assert_eq!((door.visible_pixels, door.projected_pixels), (15, 25));
    assert_eq!(door.visible_share, 0.6);
    assert_eq!(door.hidden_behind.as_deref(), Some("wall"));
    assert_eq!(
        report.warnings,
        ["door is partly hidden behind wall (15 of 25 projected pixels visible)"]
    );
}

#[test]
fn objects_outside_the_frame_are_listed_unless_they_are_in_focus() {
    let rgba = id_pass(&[(1, [2, 2, 7, 7])]);
    let behind = square([-0.5, -0.5], [0.5, 0.5], 0.5)
        .into_iter()
        .map(|mut triangle| {
            triangle
                .corners
                .iter_mut()
                .for_each(|corner| corner[3] = -1.0);
            triangle
        })
        .collect();
    let objects = [
        object("door", 1, square([-0.5, -0.5], [0.5, 0.5], 0.5)),
        object("lamp", 2, square([3.0, 3.0], [4.0, 4.0], 0.5)),
        object("crate", 3, behind),
        object("goal", 4, square([-4.0, 3.0], [-3.0, 4.0], 0.5)),
    ];
    let report = measure(frame(&rgba), &objects, &["goal".into()]).unwrap();
    assert_eq!(report.off_screen, ["lamp"]);
    assert_eq!(report.behind_camera, ["crate"]);
    assert_eq!(report.objects["goal"].state, VisibilityState::OffScreen);
    assert_eq!(report.warnings, ["goal is outside the frame"]);
    let report = measure(frame(&rgba), &objects, &["crate".into(), "vase".into()]).unwrap();
    assert_eq!(report.objects["crate"].state, VisibilityState::BehindCamera);
    assert_eq!(
        report.warnings,
        [
            "crate is behind the camera",
            "vase is not drawn in this view: no scene object with that ID has a mesh the camera shows"
        ]
    );
}

#[test]
fn an_empty_id_pass_and_unknown_codes_are_warned_about() {
    let rgba = id_pass(&[]);
    let report = measure(frame(&rgba), &[], &[]).unwrap();
    assert_eq!(
        report.warnings,
        ["The frame shows nothing but the sky or the background: nothing drawn is on screen"]
    );
    let rgba = id_pass(&[(UNLISTED_CODE, [0, 0, 10, 5]), (9, [0, 5, 1, 6])]);
    let report = measure(frame(&rgba), &[], &[]).unwrap();
    assert_eq!(
        report.warnings,
        ["1 pixels of the ID pass match no drawn object, so the counts may be off"]
    );
    assert!(
        measure(
            IdFrame {
                width: 2,
                height: 2,
                rgba: &[0; 3]
            },
            &[],
            &[]
        )
        .is_err()
    );
}

#[test]
fn codes_round_trip_through_colours_and_stop_before_unlisted() {
    for index in [0, 254, 255, 70_000] {
        let code = object_code(index).unwrap();
        let [red, green, blue] = object_color(code);
        assert_eq!(code_at(&[red, green, blue, 255]), code);
    }
    assert!(object_code(UNLISTED_CODE as usize - 1).is_err());
}

#[test]
fn a_flat_frame_is_blank_and_a_varied_one_is_not() {
    let mut rgba = [10, 20, 30, 255].repeat(16);
    rgba[4] = 12;
    assert_eq!(
        blank_frame(&rgba).as_deref(),
        Some("The frame is blank: every pixel is close to one colour, #0a141e")
    );
    rgba[8] = 200;
    assert_eq!(blank_frame(&rgba), None);
}

#[test]
fn large_counts_carry_thousands_separators() {
    assert_eq!(thousands(5210), "5,210");
    assert_eq!(thousands(999), "999");
    assert_eq!(thousands(1_000_000), "1,000,000");
}
