use bevy::{ecs as bevy_ecs, gizmos::config::GizmoLineConfig, prelude::*};

use super::{View, camera};

const TILE: f32 = 100.;
const GRID_HEIGHT: f32 = 0.025;

#[derive(Component)]
struct EditorGrid;

pub(super) fn tile(view: &View, orbit: super::Orbit, size: [u32; 2]) -> Option<[i32; 2]> {
    if !view.quality.show_grid || view.focus || view.quality.hide_editor_overlays {
        return None;
    }
    let eye = camera::camera_position(view, orbit, size);
    Some([eye.x, eye.z].map(|coordinate| (coordinate / TILE).round() as i32))
}

pub(super) fn rebuild(world: &mut World, view: &View, tile: Option<[i32; 2]>) {
    let previous: Vec<_> = world
        .query_filtered::<Entity, With<EditorGrid>>()
        .iter(world)
        .collect();
    for entity in previous {
        world.despawn(entity);
    }
    let Some(tile) = tile else {
        return;
    };

    let center = tile.map(|coordinate| coordinate as f32 * TILE);
    let enclosure = view
        .scene_rendering()
        .and_then(|profile| profile.enclosure_grid.as_ref())
        .and_then(|grid| grid.bounds(view.scene()).ok())
        .map(|bounds| [[bounds.left, bounds.right], [bounds.front, bounds.back]]);
    let mut lines = GizmoAsset::new();
    draw_grid(&mut lines, center, enclosure, 100., 2_000.);
    draw_grid(&mut lines, center, enclosure, 10., 220.);
    let handle = world.resource_mut::<Assets<GizmoAsset>>().add(lines);
    world.spawn((
        EditorGrid,
        Gizmo {
            handle,
            line_config: GizmoLineConfig {
                width: 1.25,
                ..default()
            },
            ..default()
        },
    ));
}

fn draw_grid(
    lines: &mut GizmoAsset,
    center: [f32; 2],
    enclosure: Option<[[f32; 2]; 2]>,
    spacing: f32,
    reach: f32,
) {
    for axis in 0..2 {
        let along = 1 - axis;
        let first = ((center[axis] - reach) / spacing).ceil() as i64;
        let last = ((center[axis] + reach) / spacing).floor() as i64;
        let start = center[along] - reach;
        let end = center[along] + reach;
        for index in first..=last {
            let coordinate = index as f32 * spacing;
            let major = spacing == TILE;
            if !major && index % 10 == 0 {
                continue;
            }
            let point = |value| {
                let mut position = [coordinate; 2];
                position[along] = value;
                Vec3::new(position[0], GRID_HEIGHT, position[1])
            };
            let color = |value: f32| {
                let across = (coordinate - center[axis]).abs();
                let along = (value - center[along]).abs();
                let fade = |distance: f32| ((1. - distance / reach) * 2.).clamp(0., 1.);
                let alpha = fade(across) * fade(along);
                if major {
                    Color::srgba(0.28, 0.65, 0.68, alpha * 0.85)
                } else {
                    Color::srgba(0.21, 0.40, 0.49, alpha * 0.8)
                }
            };
            // Break at the fade boundaries and clip each segment against the
            // authored floor so the two grids never compete on that surface.
            let fade_start = center[along] - reach * 0.5;
            let fade_end = center[along] + reach * 0.5;
            let gap = enclosure.and_then(|bounds| {
                let [min, max] = bounds[axis];
                (min..=max).contains(&coordinate).then_some(bounds[along])
            });
            for [from, to] in [[start, fade_start], [fade_start, fade_end], [fade_end, end]] {
                for [a, b] in visible_segments([from, to], gap) {
                    if a < b {
                        lines.line_gradient(point(a), point(b), color(a), color(b));
                    }
                }
            }
        }
    }
}

fn visible_segments([start, end]: [f32; 2], gap: Option<[f32; 2]>) -> [[f32; 2]; 2] {
    match gap {
        Some([min, max]) => [[start, end.min(min)], [start.max(max), end]],
        None => [[start, end], [end, end]],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enclosure_clipping_preserves_only_the_exterior_grid() {
        let visible = |span, gap| {
            visible_segments(span, Some(gap))
                .into_iter()
                .filter(|[a, b]| a < b)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            visible([-100., 100.], [-30., 40.]),
            [[-100., -30.], [40., 100.]]
        );
        assert_eq!(visible([0., 50.], [-30., 40.]), [[40., 50.]]);
        assert!(visible([0., 20.], [-30., 40.]).is_empty());
        assert_eq!(visible([50., 60.], [-30., 40.]), [[50., 60.]]);
    }
}
