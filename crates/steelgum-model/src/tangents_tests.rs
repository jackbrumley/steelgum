//! MikkTSpace tangents, pinned to the values the bevy_mikktspace 1.0.0 crate
//! produced, which `tangents/mikktspace.rs` now carries as Steelgum's own
//! copy.

use glam::Vec3;

use super::generate;

/// A curved, irregularly mapped patch: its U coordinate mirrors at x = 0.6,
/// so MikkTSpace splits the seam into two orientations, and one extra vertex
/// sits only on a degenerate triangle. Polynomials and square roots only, so
/// every platform builds the same input bits.
struct Surface {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

const CELLS: u32 = 5;

fn surface() -> Surface {
    let mut surface = Surface {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
    };
    for row in 0..=CELLS {
        for column in 0..=CELLS {
            let x = column as f32 / CELLS as f32;
            let y = row as f32 / CELLS as f32;
            let height = 0.3 * x * x - 0.2 * x * y + 0.1 * y * y * y;
            let slope_x = 0.6 * x - 0.2 * y;
            let slope_y = -0.2 * x + 0.3 * y * y;
            surface.positions.push(Vec3::new(x, y, height));
            surface
                .normals
                .push(Vec3::new(-slope_x, -slope_y, 1.).normalize());
            let mirrored = if x <= 0.6 { x } else { 1.2 - x };
            surface
                .uvs
                .push([mirrored + 0.15 * y, 0.5 * y * y + 0.5 * y]);
        }
    }
    let corner = |column: u32, row: u32| row * (CELLS + 1) + column;
    for row in 0..CELLS {
        for column in 0..CELLS {
            let (a, b) = (corner(column, row), corner(column + 1, row));
            let (c, d) = (corner(column, row + 1), corner(column + 1, row + 1));
            surface.indices.extend([a, b, c, b, d, c]);
        }
    }
    // Same place as vertex 0, but its own UV so MikkTSpace does not weld it.
    let lonely = surface.positions.len() as u32;
    surface.positions.push(surface.positions[0]);
    surface.normals.push(Vec3::Z);
    surface.uvs.push([0.9, 0.9]);
    surface.indices.extend([0, lonely, 1]);
    surface
}

/// glTF tangents (bitangent sign in `w`, right-handed) from bevy_mikktspace
/// 1.0, printed with `{:?}` so each literal is the exact f32.
const EXPECTED: [[f32; 4]; 37] = [
    [1.0, 0.0, 0.0, -1.0],
    [0.9928787, 0.00040664032, 0.11912917, -1.0],
    [0.97240084, 0.00076306163, 0.23331515, -1.0],
    [-0.94064903, 0.0058104647, -0.33933094, 1.0],
    [-0.9015903, -0.0010842883, -0.43258983, 1.0],
    [-0.8583579, -0.010337924, -0.51294714, 1.0],
    [0.99920106, 0.00084016024, -0.039957955, -1.0],
    [0.9968153, 1.1788252e-5, 0.07974489, -1.0],
    [0.9805815, 6.582354e-5, 0.19611183, -1.0],
    [-0.952206, 0.00634198, -0.3053909, 1.0],
    [-0.9153272, -0.0002230814, -0.40271097, 1.0],
    [-0.87317574, -0.008788412, -0.48732623, 1.0],
    [0.99682236, 0.0033387844, -0.07958554, -1.0],
    [0.99920094, -1.7453262e-6, 0.039968025, -1.0],
    [0.98744076, 2.7928918e-5, 0.15798964, -1.0],
    [-0.96287227, 0.004407222, -0.2699215, 1.0],
    [-0.9284838, -0.00018299713, -0.37137297, 1.0],
    [-0.8876599, -0.0075347265, -0.46043795, 1.0],
    [0.9929437, 0.007373583, -0.118356906, -1.0],
    [0.99999994, 3.965648e-6, 2.696654e-7, -1.0],
    [0.99287695, -1.9385296e-5, 0.1191447, -1.0],
    [-0.972385, 0.000762589, -0.23338152, 1.0],
    [-0.9408888, -8.8978326e-5, -0.33871537, 1.0],
    [-0.9016862, -0.0048405556, -0.43236405, 1.0],
    [0.98773694, 0.012607735, -0.15561722, -1.0],
    [0.9992013, 5.9811515e-5, -0.03995897, -1.0],
    [0.99681574, -4.6662284e-5, 0.07974003, -1.0],
    [-0.980505, -0.0046875454, -0.19643848, 1.0],
    [-0.9524246, 5.4350025e-5, -0.30477414, 1.0],
    [-0.91531616, -0.00044361813, -0.4027356, 1.0],
    [0.9815613, 0.021113671, -0.18997817, -1.0],
    [0.9968604, 0.0023215532, -0.07914522, -1.0],
    [0.9991801, 0.0021110773, 0.040431645, -1.0],
    [-0.9869761, -0.013323059, -0.16031434, 1.0],
    [-0.96291834, -0.0012361994, -0.26979023, 1.0],
    [-0.9286332, 0.004861946, -0.3709671, 1.0],
    [1.0, 0.0, 0.0, 1.0],
];

/// MikkTSpace takes acos in f64 and rounds to f32 (see
/// `vector::angle_from_cosine`). The copy gives the same bits as
/// bevy_mikktspace 1.0.0 on Linux x86-64 (checked side by side on this
/// surface, the steelgum-model fixtures and the Groundsector models); another
/// platform's libm may move the last bit of the angle weights, so directions
/// allow one part in a million.
const TOLERANCE: f32 = 1e-6;

#[test]
fn tangents_match_the_reference_mikktspace_output() {
    let surface = surface();
    let tangents = generate(
        &surface.positions,
        &surface.normals,
        &surface.uvs,
        &surface.indices,
    )
    .expect("tangents");
    assert_eq!(tangents.len(), EXPECTED.len());
    for (vertex, (tangent, expected)) in tangents.iter().zip(&EXPECTED).enumerate() {
        for axis in 0..3 {
            assert!(
                (tangent[axis] - expected[axis]).abs() <= TOLERANCE,
                "vertex {vertex}: {tangent:?}, expected {expected:?}"
            );
        }
        assert_eq!(tangent[3], expected[3], "vertex {vertex}'s bitangent sign");
    }
}

#[test]
fn a_mirrored_uv_seam_flips_the_bitangent_sign() {
    let surface = surface();
    let tangents = generate(
        &surface.positions,
        &surface.normals,
        &surface.uvs,
        &surface.indices,
    )
    .expect("tangents");
    // Column 1 is on the unmirrored side, column 5 on the mirrored side.
    assert_eq!(tangents[1][3], -1.);
    assert_eq!(tangents[5][3], 1.);
}

#[test]
fn a_vertex_only_on_a_degenerate_triangle_keeps_the_default_tangent() {
    let surface = surface();
    let lonely = surface.positions.len() - 1;
    let tangents = generate(
        &surface.positions,
        &surface.normals,
        &surface.uvs,
        &surface.indices,
    )
    .expect("tangents");
    assert_eq!(tangents[lonely], [1., 0., 0., 1.]);
}

#[test]
fn no_triangles_is_an_error() {
    let error = generate(&[], &[], &[], &[]).expect_err("nothing to generate from");
    assert!(error.to_string().contains("no triangles"), "{error}");
}
