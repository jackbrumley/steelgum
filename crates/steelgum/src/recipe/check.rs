//! Rules a recipe's schema cannot state: unique IDs, references between
//! parts and materials, file kinds, outputs that never overwrite inputs,
//! and step-specific limits. Each problem carries its JSON Pointer.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Bake, BakeSource, Blockout, DecalPlacement, FileRole, Lods, PbrMap, ProceduralTexture, Recipe,
    RenderPreview, Shape, Step, Surface,
};
use crate::kinds::{KindContext, NamedFiles, Problem};
use steelgum_platform::error_chain::ErrorChain;

/// Every problem in a recipe that parsed against its schema.
pub(super) fn recipe(recipe: &Recipe, context: &KindContext<'_>) -> Vec<Problem> {
    let mut problems = Problems::default();
    files(&recipe.step, context, &mut problems);
    match &recipe.step {
        Step::Blockout(step) => blockout(step, &mut problems),
        Step::Lods(step) => lods(step, &mut problems),
        Step::Bake(step) => bake(step, &mut problems),
        Step::ProceduralTexture(step) => procedural_texture(step, &mut problems),
        Step::Decal(step) => decal(step, &mut problems),
        Step::RenderPreview(step) => render_preview(step, &mut problems),
        Step::UvUnwrap(_) | Step::Decimate(_) => {}
    }
    problems.0
}

#[derive(Default)]
struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, pointer: impl Into<String>, message: impl Into<String>) {
        self.0.push(Problem {
            pointer: pointer.into(),
            message: message.into(),
        });
    }

    fn color(&mut self, pointer: impl Into<String>, color: &[f64; 3]) {
        if !color.iter().all(|channel| (0.0..=1.0).contains(channel)) {
            self.add(pointer, "each colour channel must be from 0 to 1");
        }
    }
}

/// Paths are project-relative files of the right type; outputs are unique
/// and never an input; inputs exist when named files are checked.
fn files(step: &Step, context: &KindContext<'_>, problems: &mut Problems) {
    let files = step.files();
    let mut outputs = BTreeMap::new();
    let inputs: BTreeSet<_> = files
        .iter()
        .filter(|file| file.role == FileRole::Input)
        .map(|file| file.path.as_path())
        .collect();
    for file in &files {
        if let Err(error) = crate::project::validate_relative(&file.path) {
            problems.add(&file.pointer, ErrorChain(&error).to_string());
            continue;
        }
        if !file.format.accepts(&file.path, file.role) {
            problems.add(
                &file.pointer,
                format!(
                    "{} must be {}",
                    file.path.display(),
                    file.format.expected(file.role)
                ),
            );
        }
        match file.role {
            FileRole::Output => {
                if inputs.contains(file.path.as_path()) {
                    problems.add(
                        &file.pointer,
                        format!(
                            "{} is also an input; a recipe writes new files and never changes its inputs",
                            file.path.display()
                        ),
                    );
                } else if let Some(first) = outputs.insert(file.path.as_path(), &file.pointer) {
                    problems.add(
                        &file.pointer,
                        format!("{} is already written by {first}", file.path.display()),
                    );
                }
            }
            FileRole::Input if context.named_files == NamedFiles::Check => {
                match crate::project::resolve_project_path(context.root, &file.path) {
                    Ok(resolved) if resolved.is_file() => {}
                    Ok(_) => problems.add(
                        &file.pointer,
                        format!("{} is not a file", file.path.display()),
                    ),
                    Err(error) => problems.add(&file.pointer, ErrorChain(&error).to_string()),
                }
            }
            FileRole::Input => {}
        }
    }
}

fn blockout(step: &Blockout, problems: &mut Problems) {
    let mut materials = BTreeSet::new();
    for (index, material) in step.materials.iter().enumerate() {
        let at = |field: &str| format!("/step/materials/{index}{field}");
        if !crate::identity::valid_label(&material.id) {
            problems.add(at("/id"), format!("{:?} is not a stable ID", material.id));
        } else if !materials.insert(material.id.as_str()) {
            problems.add(at("/id"), format!("material {:?} repeats", material.id));
        }
        problems.color(at("/base_color"), &material.base_color);
    }
    let mut parts = BTreeMap::new();
    for (index, part) in step.parts.iter().enumerate() {
        if !crate::identity::valid_label(&part.id) {
            problems.add(
                format!("/step/parts/{index}/id"),
                format!("{:?} is not a stable ID", part.id),
            );
        } else if parts.insert(part.id.as_str(), index).is_some() {
            problems.add(
                format!("/step/parts/{index}/id"),
                format!("part {:?} repeats", part.id),
            );
        }
    }
    for (index, part) in step.parts.iter().enumerate() {
        let at = |field: &str| format!("/step/parts/{index}{field}");
        if !materials.contains(part.material.as_str()) {
            problems.add(
                at("/material"),
                format!("no material has the id {:?}", part.material),
            );
        }
        if let Some(parent) = &part.parent {
            if !parts.contains_key(parent.as_str()) {
                problems.add(at("/parent"), format!("no part has the id {parent:?}"));
            } else if step.is_tool(parent) && !step.is_tool(&part.id) {
                problems.add(
                    at("/parent"),
                    format!("{parent:?} is a boolean tool, which is not written, so it cannot hold a written part"),
                );
            }
        }
        for (cut_index, cut) in part.booleans.iter().enumerate() {
            let pointer = at(&format!("/booleans/{cut_index}/part"));
            if cut.part == part.id {
                problems.add(pointer, "a part cannot cut itself");
            } else if !parts.contains_key(cut.part.as_str()) {
                problems.add(pointer, format!("no part has the id {:?}", cut.part));
            }
        }
        if let Shape::Box { size } = &part.shape
            && !size.iter().all(|edge| *edge > 0.0 && *edge <= 1000.0)
        {
            problems.add(
                at("/shape/size"),
                "each edge must be above 0 and at most 1000 m",
            );
        }
        if let Shape::Cone {
            radius_bottom,
            radius_top,
            ..
        } = &part.shape
            && *radius_bottom <= 0.0
            && *radius_top <= 0.0
        {
            problems.add(at("/shape"), "a cone needs one radius above 0");
        }
    }
    if let Some(cycle) = parent_cycle(step, &parts) {
        problems.add(
            format!("/step/parts/{cycle}/parent"),
            "the parents form a loop",
        );
    }
    if step.parts.iter().all(|part| step.is_tool(&part.id)) {
        problems.add(
            "/step/parts",
            "every part is a boolean tool, so nothing would be written",
        );
    }
}

/// The index of a part whose parent chain loops back on itself.
fn parent_cycle(step: &Blockout, parts: &BTreeMap<&str, usize>) -> Option<usize> {
    (0..step.parts.len()).find(|&start| {
        let mut current = start;
        for _ in 0..=step.parts.len() {
            match step.parts[current]
                .parent
                .as_deref()
                .and_then(|parent| parts.get(parent))
            {
                Some(&next) if next == start => return true,
                Some(&next) => current = next,
                None => return false,
            }
        }
        false
    })
}

fn lods(step: &Lods, problems: &mut Problems) {
    for (index, pair) in step.levels.windows(2).enumerate() {
        if pair[1].ratio >= pair[0].ratio {
            problems.add(
                format!("/step/levels/{}/ratio", index + 1),
                "each level must keep fewer triangles than the one before",
            );
        }
    }
}

fn unique_maps(maps: &[super::MapOutput], problems: &mut Problems) {
    let mut seen = BTreeSet::new();
    for (index, map) in maps.iter().enumerate() {
        if !seen.insert(map.map) {
            problems.add(
                format!("/step/maps/{index}/map"),
                "this map is already baked by an earlier entry",
            );
        }
    }
}

fn bake(step: &Bake, problems: &mut Problems) {
    unique_maps(&step.maps, problems);
    if let BakeSource::HighPoly { .. } = step.source {
        for (index, map) in step.maps.iter().enumerate() {
            if matches!(map.map, PbrMap::Roughness | PbrMap::Metallic) {
                problems.add(
                    format!("/step/maps/{index}/map"),
                    "a high_poly bake makes normal, ambient_occlusion and base_color maps only",
                );
            }
        }
    }
}

fn procedural_texture(step: &ProceduralTexture, problems: &mut Problems) {
    use super::ProceduralMaterial::{Camo, Fabric, Metal, Rubber};
    unique_maps(&step.maps, problems);
    match &step.material {
        Camo { colors, .. } => {
            for (index, color) in colors.iter().enumerate() {
                problems.color(format!("/step/material/colors/{index}"), color);
            }
        }
        Metal { color, .. } | Fabric { color, .. } | Rubber { color, .. } => {
            problems.color("/step/material/color", color);
        }
    }
    if let Some(wear) = &step.wear {
        problems.color("/step/wear/scuff_color", &wear.scuff_color);
        problems.color("/step/wear/dirt_color", &wear.dirt_color);
        if wear.edge_scuffs > 0.0 && step.surface == Surface::Plane {
            problems.add(
                "/step/wear/edge_scuffs",
                "a plane has no edges to scuff; use a mesh surface or set edge_scuffs to 0",
            );
        }
    }
    if step.surface == Surface::Plane {
        for (index, map) in step.maps.iter().enumerate() {
            if map.map == PbrMap::AmbientOcclusion {
                problems.add(
                    format!("/step/maps/{index}/map"),
                    "a flat plane has no occlusion; bake ambient_occlusion on a mesh surface",
                );
            }
        }
    }
}

fn decal(step: &super::Decal, problems: &mut Problems) {
    for (index, layer) in step.decals.iter().enumerate() {
        let at = |field: &str| format!("/step/decals/{index}{field}");
        if let super::DecalContent::Text { color, .. } = &layer.content {
            problems.color(at("/content/color"), color);
        }
        let size = match &layer.placement {
            DecalPlacement::Uv { size, .. } | DecalPlacement::Projector { size, .. } => size,
        };
        if !size.iter().all(|edge| *edge > 0.0 && *edge <= 1000.0) {
            problems.add(
                at("/placement/size"),
                "width and height must be above 0 and at most 1000",
            );
        }
    }
}

fn render_preview(step: &RenderPreview, problems: &mut Problems) {
    let limit = super::texture_steps::MAX_TEXTURE_SIZE;
    if !step.size.iter().all(|edge| (16..=limit).contains(edge)) {
        problems.add(
            "/step/size",
            format!("width and height must be from 16 to {limit} pixels"),
        );
    }
    if let super::Background::Color { color } = &step.background {
        problems.color("/step/background/color", color);
    }
}
