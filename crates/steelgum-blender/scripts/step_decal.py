"""The decal step: text or images laid over a model's base colour through
its UVs, baked into a new base colour map."""

import math

import bpy
from mathutils import Vector

import recipe_bake
import recipe_common as common
import recipe_render
from procedural_nodes import Graph

TEXT_HEIGHT_PIXELS = 256
SAMPLES = 8
MARGIN = 16


def text_image(text, aspect, name):
    """Render one line of white text on a clear background, fitted to an
    image of the given width-to-height ratio."""
    scene = bpy.context.scene
    curve = bpy.data.curves.new(name, "FONT")
    curve.body = text
    curve.align_x, curve.align_y = "CENTER", "CENTER"
    label = bpy.data.objects.new(name, curve)
    scene.collection.objects.link(label)
    material = common.node_material(f"text-{name}")
    tree = material.node_tree
    tree.nodes.clear()
    emission = tree.nodes.new("ShaderNodeEmission")
    output = tree.nodes.new("ShaderNodeOutputMaterial")
    tree.links.new(emission.outputs["Emission"], output.inputs["Surface"])
    curve.materials.append(material)
    camera = bpy.data.objects.new("text-camera", bpy.data.cameras.new("text-camera"))
    scene.collection.objects.link(camera)
    camera.data.type = "ORTHO"
    graph = bpy.context.evaluated_depsgraph_get()
    corners = [Vector(corner) for corner in label.evaluated_get(graph).bound_box]
    low = Vector([min(corner[axis] for corner in corners) for axis in range(3)])
    high = Vector([max(corner[axis] for corner in corners) for axis in range(3)])
    width, height = high.x - low.x, high.y - low.y
    if aspect >= 1:
        camera.data.ortho_scale = max(width * 1.05, height * 1.15 * aspect)
    else:
        camera.data.ortho_scale = max(width * 1.05 / aspect, height * 1.15)
    # Centre on the glyphs' own box: a line's box sits off its origin.
    camera.location = ((low.x + high.x) / 2, (low.y + high.y) / 2, 10)
    scene.camera = camera
    pixels_high = TEXT_HEIGHT_PIXELS
    scene.render.resolution_x = max(16, round(pixels_high * aspect))
    scene.render.resolution_y = pixels_high
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 16
    scene.render.film_transparent = True
    scene.view_settings.view_transform = "Standard"
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    path = f"{bpy.app.tempdir}{name}.png"
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    bpy.data.objects.remove(label, do_unlink=True)
    bpy.data.objects.remove(camera, do_unlink=True)
    return bpy.data.images.load(path)


def uv_coordinates(graph, uv, placement):
    """Decal coordinates from UVs: (0, 0) to (1, 1) across the decal."""
    center = (*placement["center"], 0.0)
    size = (*placement["size"], 1.0)
    offset = graph.vector("SUBTRACT", uv, center)
    turn = graph.node("ShaderNodeVectorRotate", rotation_type="Z_AXIS")
    graph.feed(turn.inputs["Vector"], offset)
    turn.inputs["Angle"].default_value = -math.radians(placement["rotation_degrees"])
    local = graph.vector("DIVIDE", turn.outputs["Vector"], size)
    return graph.vector("ADD", local, (0.5, 0.5, 0.0)), 1.0


def projector_coordinates(graph, placement, name):
    """Decal coordinates from a projector empty, and a mask for its depth."""
    projector = bpy.data.objects.new(name, None)
    bpy.context.scene.collection.objects.link(projector)
    projector.matrix_world = common.to_blender(placement["origin"], placement["rotation_degrees"])
    texture = graph.node("ShaderNodeTexCoord", object=projector)
    x, y, z = graph.separate(texture.outputs["Object"])
    # Blender local (x, y, z) is the projector's glTF (x, z, -y).
    width, height = placement["size"]
    u = graph.math("ADD", graph.math("DIVIDE", x, width), 0.5)
    v = graph.math("ADD", graph.math("DIVIDE", z, height), 0.5)
    inside = graph.math("LESS_THAN", graph.math("ABSOLUTE", y), placement["depth"])
    return graph.combine(u, v, 0.0), inside


def layer(graph, base, decal, index, uv, images):
    """Lay one decal over `base` and return the new colour socket."""
    placement = decal["placement"]
    if placement["kind"] == "uv":
        coordinates, inside = uv_coordinates(graph, uv, placement)
    else:
        coordinates, inside = projector_coordinates(graph, placement, f"projector-{index}")
    sample = graph.node("ShaderNodeTexImage", extension="CLIP", image=images[index])
    graph.feed(sample.inputs["Vector"], coordinates)
    cover = graph.math("MULTIPLY", sample.outputs["Alpha"], inside)
    content = decal["content"]
    color = content["color"] if content["kind"] == "text" else sample.outputs["Color"]
    return graph.mix(cover, base, color)


def decal_images(step, context):
    images = []
    for index, decal in enumerate(step["decals"]):
        content = decal["content"]
        if content["kind"] == "image":
            images.append(bpy.data.images.load(context.path(content["image"])))
            continue
        placement = decal["placement"]
        width, height = placement["size"]
        images.append(text_image(content["text"], width / height, f"decal-{index}"))
    return images


def run(step, context):
    images = decal_images(step, context)
    target = common.join_meshes(common.import_model(context.path(step["input"])))
    common.require_uvs(target, step["input"])
    colors = {}
    for material in recipe_bake.materials_of([target]):
        graph = Graph(material.node_tree)
        uv = graph.node("ShaderNodeTexCoord").outputs["UV"]
        color = recipe_bake.principled_channel(material, "base_color")
        if not hasattr(color, "is_linked"):
            color = tuple(color)[:3]
        for index, decal in enumerate(step["decals"]):
            color = layer(graph, color, decal, index, uv, images)
        colors[material.name] = color
    image = recipe_bake.new_map("base_color", step["size"], "base_color")
    recipe_bake.bake(
        [target], "base_color", image, lambda material, _kind: colors[material.name],
        MARGIN, SAMPLES,
    )
    recipe_bake.save(image, context.path(step["base_color_output"]))
    context.wrote(step["base_color_output"])
    for material in recipe_bake.materials_of([target]):
        tree = material.node_tree
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = image
        tree.links.new(node.outputs["Color"], common.principled(material).inputs["Base Color"])
    path = context.path(step["output"])
    common.export_model(path)
    context.wrote(step["output"])
    context.note(f"laid {len(step['decals'])} decals on {step['input']}")
    recipe_render.model_preview(context, step["output"], path)
