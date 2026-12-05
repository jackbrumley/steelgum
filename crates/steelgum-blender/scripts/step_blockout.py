"""The blockout step: a mesh from primitives with transforms, booleans and
bevels, as named parts in a hierarchy."""

import math

import bmesh
import bpy
from mathutils import Matrix

import recipe_common as common
import recipe_render

SMOOTH_ANGLE_DEGREES = 30.0
BOOLEAN_OPERATIONS = {"difference": "DIFFERENCE", "union": "UNION", "intersect": "INTERSECT"}


def shape_mesh(name, shape):
    """A primitive centred on the origin, its round axis along Blender +Z (glTF +Y)."""
    geometry = bmesh.new()
    kind = shape["kind"]
    if kind == "box":
        bmesh.ops.create_cube(geometry, size=1.0, calc_uvs=False)
        width, height, depth = shape["size"]
        # glTF width X, height Y, depth Z is Blender X, Z and Y.
        bmesh.ops.scale(geometry, vec=(width, depth, height), verts=geometry.verts)
    elif kind in ("cylinder", "cone"):
        bottom, top = (
            (shape["radius"], shape["radius"]) if kind == "cylinder"
            else (shape["radius_bottom"], shape["radius_top"])
        )
        bmesh.ops.create_cone(
            geometry, cap_ends=True, cap_tris=False, segments=shape["segments"],
            radius1=bottom, radius2=top, depth=shape["depth"],
        )
    elif kind == "sphere":
        bmesh.ops.create_uvsphere(
            geometry, u_segments=shape["segments"], v_segments=shape["rings"],
            radius=shape["radius"],
        )
    elif kind == "torus":
        torus(geometry, shape)
    else:
        raise common.StepError(f"unknown shape {kind}")
    bmesh.ops.remove_doubles(geometry, verts=geometry.verts, dist=1e-6)
    bmesh.ops.recalc_face_normals(geometry, faces=geometry.faces)
    mesh = bpy.data.meshes.new(name)
    geometry.to_mesh(mesh)
    geometry.free()
    return mesh


def torus(geometry, shape):
    major, minor = shape["major_radius"], shape["minor_radius"]
    rings, sides = shape["major_segments"], shape["minor_segments"]
    grid = []
    for ring in range(rings):
        around = 2 * math.pi * ring / rings
        row = []
        for side in range(sides):
            tube = 2 * math.pi * side / sides
            distance = major + minor * math.cos(tube)
            row.append(geometry.verts.new((
                distance * math.cos(around), distance * math.sin(around), minor * math.sin(tube),
            )))
        grid.append(row)
    for ring in range(rings):
        for side in range(sides):
            following, next_side = (ring + 1) % rings, (side + 1) % sides
            geometry.faces.new((
                grid[ring][side], grid[following][side],
                grid[following][next_side], grid[ring][next_side],
            ))


def build_parts(step, materials):
    objects = {}
    for part in step["parts"]:
        mesh = shape_mesh(part["id"], part["shape"])
        mesh.materials.append(materials[part["material"]])
        obj = bpy.data.objects.new(part["id"], mesh)
        bpy.context.scene.collection.objects.link(obj)
        objects[part["id"]] = obj
    for part in step["parts"]:
        obj = objects[part["id"]]
        if part.get("parent") is not None:
            obj.parent = objects[part["parent"]]
            obj.matrix_parent_inverse = Matrix.Identity(4)
        obj.matrix_basis = common.to_blender(part["translation"], part["rotation_degrees"])
    return objects


def add_modifiers(step, objects):
    for part in step["parts"]:
        obj = objects[part["id"]]
        for index, cut in enumerate(part.get("booleans", [])):
            modifier = obj.modifiers.new(f"boolean-{index}", "BOOLEAN")
            modifier.object = objects[cut["part"]]
            modifier.operation = BOOLEAN_OPERATIONS[cut["operation"]]
            modifier.solver = "EXACT"
        bevel = part.get("bevel")
        if bevel is not None:
            modifier = obj.modifiers.new("bevel", "BEVEL")
            modifier.width = bevel["width"]
            modifier.segments = bevel["segments"]
            modifier.limit_method = "ANGLE"
            modifier.angle_limit = math.radians(SMOOTH_ANGLE_DEGREES)


def apply_and_remove_tools(step, objects, tools):
    """Bake every solid part's modifiers into its mesh, then delete the tools."""
    graph = bpy.context.evaluated_depsgraph_get()
    solids = [part for part in step["parts"] if part["id"] not in tools]
    finished = {
        part["id"]: bpy.data.meshes.new_from_object(objects[part["id"]].evaluated_get(graph))
        for part in solids
    }
    for part in solids:
        obj = objects[part["id"]]
        obj.modifiers.clear()
        primitive = obj.data
        obj.data = finished[part["id"]]
        bpy.data.meshes.remove(primitive)
        obj.data.name = part["id"]
        if part["shading"] == "smooth":
            common.smooth_by_angle(obj.data, SMOOTH_ANGLE_DEGREES)
        else:
            for polygon in obj.data.polygons:
                polygon.use_smooth = False
        if not obj.data.polygons:
            raise common.StepError(f"part {part['id']} has no faces left after its booleans")
    for tool in tools:
        bpy.data.objects.remove(objects[tool], do_unlink=True)


def run(step, context):
    materials = {
        entry["id"]: common.flat_material(
            entry["id"], entry["base_color"], entry["metallic"], entry["roughness"],
        )
        for entry in step["materials"]
    }
    objects = build_parts(step, materials)
    tools = {cut["part"] for part in step["parts"] for cut in part.get("booleans", [])}
    for tool in tools:
        objects[tool].hide_render = True
    add_modifiers(step, objects)
    apply_and_remove_tools(step, objects, tools)
    written = common.scene_meshes()
    triangles = common.triangle_count(written)
    path = context.path(step["output"])
    common.export_model(path)
    context.wrote(step["output"])
    context.note(f"{step['output']}: {len(written)} parts, {triangles} triangles")
    recipe_render.model_preview(context, step["output"], path)
