"""The procedural_texture step: a parameterised material with wear, baked
to PBR maps on a tileable square or on a model's UVs."""

import bmesh
import bpy

import procedural_nodes
import recipe_bake
import recipe_common as common
import recipe_render

PLANE_SAMPLES = 4
MESH_SAMPLES = 16
MESH_MARGIN = 16


def plane():
    """A unit square with UVs filling the texture."""
    geometry = bmesh.new()
    geometry.loops.layers.uv.new("UVMap")
    bmesh.ops.create_grid(geometry, x_segments=1, y_segments=1, size=0.5, calc_uvs=True)
    mesh = bpy.data.meshes.new("plane")
    geometry.to_mesh(mesh)
    geometry.free()
    obj = bpy.data.objects.new("plane", mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def surface(step, context):
    """The object to bake onto, whether the maps tile, and the pattern size in metres."""
    if step["surface"]["kind"] == "plane":
        return plane(), True, 1.0
    path = step["surface"]["input"]
    obj = common.join_meshes(common.import_model(context.path(path)))
    common.require_uvs(obj, path)
    return obj, False, max(max(obj.dimensions), 1e-3)


def channel_of(channels):
    return lambda _material, map_kind: channels[map_kind]


def bake_maps(step, context, obj, channels, tiles):
    material = obj.data.materials[0]
    baked = {}
    for entry in step["maps"]:
        kind = entry["map"]
        image = recipe_bake.new_map(kind, step["size"], kind)
        normal_link = None
        if kind == "normal":
            shader = common.principled(material)
            normal_link = material.node_tree.links.new(channels["normal"], shader.inputs["Normal"])
        recipe_bake.bake(
            [obj], kind, image, channel_of(channels), 0 if tiles else MESH_MARGIN,
            PLANE_SAMPLES if tiles else MESH_SAMPLES,
        )
        if normal_link is not None:
            material.node_tree.links.remove(normal_link)
        recipe_bake.save(image, context.path(entry["output"]))
        context.wrote(entry["output"])
        baked[kind] = image
    return baked


def material_ball(context, baked, label):
    """Render the maps on a sphere, tiled twice around it, for the report."""
    files = {kind: image.filepath_raw for kind, image in baked.items()}
    common.reset_scene()
    geometry = bmesh.new()
    geometry.loops.layers.uv.new("UVMap")
    bmesh.ops.create_uvsphere(geometry, u_segments=64, v_segments=32, radius=0.5, calc_uvs=True)
    mesh = bpy.data.meshes.new("ball")
    geometry.to_mesh(mesh)
    geometry.free()
    for polygon in mesh.polygons:
        polygon.use_smooth = True
    ball = bpy.data.objects.new("ball", mesh)
    bpy.context.scene.collection.objects.link(ball)
    images = {
        kind: bpy.data.images.load(path) for kind, path in files.items()
    }
    for kind, image in images.items():
        image.colorspace_settings.name = "Non-Color" if kind in recipe_bake.DATA_MAPS else "sRGB"
    material = recipe_bake.textured_material("ball", images)
    tiling = material.node_tree.nodes.new("ShaderNodeMapping")
    tiling.inputs["Scale"].default_value = (2.0, 2.0, 1.0)
    for node in material.node_tree.nodes:
        if node.bl_idname == "ShaderNodeTexImage":
            material.node_tree.links.new(tiling.outputs["Vector"], node.inputs["Vector"])
    coordinates = material.node_tree.nodes.new("ShaderNodeTexCoord")
    material.node_tree.links.new(coordinates.outputs["UV"], tiling.inputs["Vector"])
    recipe_bake.apply_material([ball], material)
    recipe_render.render_objects(
        [ball], context.preview_file(label), recipe_render.PREVIEW_SIZE, "three_quarter",
        "shaded", recipe_render.PREVIEW_BACKGROUND, 24,
    )


def run(step, context):
    obj, tiles, size = surface(step, context)
    material = common.node_material("procedural")
    recipe_bake.apply_material([obj], material)
    channels = procedural_nodes.build(
        material.node_tree, step["material"], step.get("wear"), tiles, size, step["seed"],
    )
    baked = bake_maps(step, context, obj, channels, tiles)
    kind = step["material"]["kind"]
    context.note(f"baked {len(baked)} {step['size']} px {kind} maps")
    model = step["surface"].get("model")
    if model is not None:
        recipe_bake.apply_material([obj], recipe_bake.textured_material(kind, baked))
        path = context.path(model)
        common.export_model(path)
        context.wrote(model)
        recipe_render.model_preview(context, model, path)
    else:
        material_ball(context, baked, f"{kind} maps on a sphere")
