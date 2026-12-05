"""The mesh steps: UV unwrap, decimate and levels of detail."""

import math

import bmesh
import bpy

import recipe_common as common
import recipe_render



def mark_seams(obj, angle_degrees):
    """Mark seams on edges sharper than the angle and on open borders."""
    geometry = bmesh.new()
    geometry.from_mesh(obj.data)
    limit = math.radians(angle_degrees)
    count = 0
    for edge in geometry.edges:
        sharp = not edge.is_manifold or edge.calc_face_angle(0.0) > limit
        edge.seam = sharp
        count += sharp
    geometry.to_mesh(obj.data)
    geometry.free()
    return count


def run_uv_unwrap(step, context):
    objects = common.import_model(context.path(step["input"]))
    method = step["method"]
    for obj in objects:
        if not obj.data.uv_layers:
            obj.data.uv_layers.new(name="UVMap")
        # Unwrap into the first map, the one glTF exports as TEXCOORD_0.
        obj.data.uv_layers.active_index = 0
        if method["kind"] == "seams":
            seams = mark_seams(obj, method["seam_angle_degrees"])
            context.note(f"{obj.name}: {seams} seam edges")
    # Every part is edited at once, so all their islands share one texture
    # without overlapping and a later bake can cover the whole model.
    common.select_only(objects, objects[0])
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_mode(type="FACE")
    bpy.ops.mesh.select_all(action="SELECT")
    if method["kind"] == "smart_project":
        bpy.ops.uv.smart_project(
            angle_limit=math.radians(method["angle_limit_degrees"]),
            island_margin=method["island_margin"],
            scale_to_bounds=False,
        )
    else:
        bpy.ops.uv.unwrap(method="ANGLE_BASED", margin=method["island_margin"])
    bpy.ops.object.mode_set(mode="OBJECT")
    context.note(f"unwrapped {len(objects)} parts into one UV layout")
    path = context.path(step["output"])
    common.export_model(path)
    context.wrote(step["output"])
    recipe_render.model_preview(context, step["output"], path)


def decimate(objects, ratio):
    for obj in objects:
        modifier = obj.modifiers.new("decimate", "DECIMATE")
        modifier.decimate_type = "COLLAPSE"
        modifier.ratio = ratio
        modifier.use_collapse_triangulate = True


def write_reduced(context, input_path, ratio, output):
    """Load the input fresh, reduce it, and write it to one output."""
    common.reset_scene()
    objects = common.import_model(context.path(input_path))
    before = common.triangle_count(objects)
    decimate(objects, ratio)
    after = common.triangle_count(objects)
    path = context.path(output)
    common.export_model(path)
    context.wrote(output)
    context.note(f"{output}: {after} of {before} triangles")
    return path


def run_decimate(step, context):
    path = write_reduced(context, step["input"], step["ratio"], step["output"])
    recipe_render.model_preview(context, step["output"], path)


def run_lods(step, context):
    written = [
        (level["output"], write_reduced(context, step["input"], level["ratio"], level["output"]))
        for level in step["levels"]
    ]
    for output, path in written:
        recipe_render.model_preview(context, output, path)
