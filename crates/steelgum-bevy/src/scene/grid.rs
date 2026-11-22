use bevy::{ecs as bevy_ecs, gizmos::config::GizmoLineConfig, prelude::*};
use steelgum::{
    Scene, SceneObject,
    rendering::{EnclosureGrid, GridBounds},
};

const INSET: f32 = 0.035;

#[derive(Component)]
pub struct EnclosureGuide;

pub fn enclosure_grid(
    scene: &Scene,
    config: &EnclosureGrid,
    assets: &mut Assets<GizmoAsset>,
) -> Result<[(EnclosureGuide, Gizmo); 2], String> {
    let bounds = config.bounds(scene)?;
    let (grid, labels) = Grid { bounds, config }.draw(scene);
    Ok([(grid, 1.25), (labels, 2.)].map(|(asset, width)| {
        (
            EnclosureGuide,
            Gizmo {
                handle: assets.add(asset),
                line_config: GizmoLineConfig { width, ..default() },
                ..default()
            },
        )
    }))
}

struct Grid<'a> {
    bounds: GridBounds,
    config: &'a EnclosureGrid,
}

impl Grid<'_> {
    fn draw(&self, scene: &Scene) -> (GizmoAsset, GizmoAsset) {
        let bounds = &self.bounds;
        let spacing = self.config.spacing;
        let mut grid = GizmoAsset::new();
        let mut labels = GizmoAsset::new();
        let thin = Color::srgb(0.18, 0.34, 0.43);
        let major = Color::srgb(0.25, 0.62, 0.67);
        let floor = bounds.floor + INSET;
        let top = bounds.ceiling - INSET;
        let left = bounds.left + INSET;
        let right = bounds.right - INSET;

        let sections = ((bounds.origin - bounds.front) / spacing).floor() as u32;
        for index in 0..=sections {
            let z = bounds.origin - index as f32 * spacing;
            let color = if index % 10 == 0 { major } else { thin };
            for y in [floor, top] {
                grid.line(Vec3::new(left, y, z), Vec3::new(right, y, z), color);
            }
            for x in [left, right] {
                grid.line(Vec3::new(x, floor, z), Vec3::new(x, top, z), color);
            }
        }

        for index in (left / spacing).ceil() as i32..=(right / spacing).floor() as i32 {
            let x = index as f32 * spacing;
            let color = if index == 0 { major } else { thin };
            for y in [floor, top] {
                grid.line(
                    Vec3::new(x, y, bounds.front),
                    Vec3::new(x, y, bounds.back),
                    color,
                );
            }
            for z in [bounds.front + INSET, bounds.back - INSET] {
                grid.line(Vec3::new(x, floor, z), Vec3::new(x, top, z), thin);
            }
        }

        for index in 1..((top - bounds.floor) / spacing).ceil() as u32 {
            let y = bounds.floor + index as f32 * spacing;
            for x in [left, right] {
                grid.line(
                    Vec3::new(x, y, bounds.front),
                    Vec3::new(x, y, bounds.back),
                    thin,
                );
            }
            for z in [bounds.front + INSET, bounds.back - INSET] {
                grid.line(Vec3::new(left, y, z), Vec3::new(right, y, z), thin);
            }
        }

        let zero = Isometry3d::new(
            Vec3::new(0., bounds.floor + 4., bounds.origin - 7.),
            Quat::IDENTITY,
        );
        labels.text(zero, &format!("{spacing} M GRID"), 0.45, Vec2::ZERO, major);
        for target in scene.objects().iter().filter(|object| {
            self.config
                .distance_label_prefix
                .as_deref()
                .is_some_and(|prefix| object.id.starts_with(prefix))
        }) {
            self.target_label(target, &mut labels);
        }
        (grid, labels)
    }

    fn target_label(&self, target: &SceneObject, labels: &mut GizmoAsset) {
        let [x, y, z] = target.center;
        let distance = (self.bounds.origin - z).round();
        let height = y + target.size[1] / 2. + (distance * 0.003).max(0.18);
        let position = Vec3::new(x, height, z + target.size[2] / 2. + INSET);
        labels.text(
            Isometry3d::new(position, Quat::IDENTITY),
            &format!("{distance:.0} M"),
            (distance * 0.005).max(0.28),
            Vec2::ZERO,
            Color::srgb(0.98, 0.72, 0.41),
        );
    }
}
