"""Still renders of models: the render_preview step and the preview images
every run reports for the models it writes.

Renders use Cycles on the CPU with an orthographic camera that fits the
model, so they come out the same with or without a GPU.
"""

import bpy
import numpy
from mathutils import Matrix, Vector

import recipe_common as common

# Where the camera sits, as a glTF-frame direction from the model, and
# which glTF direction is up in the image.
VIEWS = {
    "front": ((0, 0, -1), (0, 1, 0)),
    "back": ((0, 0, 1), (0, 1, 0)),
    "left": ((-1, 0, 0), (0, 1, 0)),
    "right": ((1, 0, 0), (0, 1, 0)),
    "top": ((0, 1, 0), (0, 0, -1)),
    "three_quarter": ((0.8, 0.6, -1.0), (0, 1, 0)),
}
MARGIN = 1.08
PREVIEW_SIZE = (512, 512)
PREVIEW_BACKGROUND = (0.18, 0.19, 0.2)


def world_corners(objects):
    graph = bpy.context.evaluated_depsgraph_get()
    points = []
    for obj in objects:
        evaluated = obj.evaluated_get(graph)
        points.extend(evaluated.matrix_world @ Vector(corner) for corner in evaluated.bound_box)
    if not points:
        raise common.StepError("there is nothing to render")
    return points


def place_camera(objects, view, size):
    """An orthographic camera looking at every object from a view, framing them."""
    toward, up_hint = (common.gltf_vector(vector).normalized() for vector in VIEWS[view])
    points = world_corners(objects)
    forward = -toward
    right = forward.cross(up_hint).normalized()
    up = right.cross(forward).normalized()
    spans = []
    for axis in (right, up, toward):
        along = [point.dot(axis) for point in points]
        spans.append((min(along), max(along)))
    # The middle of the model's extent along each camera axis, so it sits centred.
    center = sum((axis * (low + high) / 2 for axis, (low, high) in zip((right, up, toward), spans)), Vector())
    width, height = (high - low for low, high in spans[:2])
    depth = max((point - center).length for point in points)
    aspect = size[0] / size[1]
    camera = bpy.data.objects.new("preview-camera", bpy.data.cameras.new("preview-camera"))
    bpy.context.scene.collection.objects.link(camera)
    camera.data.type = "ORTHO"
    camera.data.sensor_fit = "AUTO"
    if aspect >= 1:
        camera.data.ortho_scale = max(width, height * aspect, 1e-4) * MARGIN
    else:
        camera.data.ortho_scale = max(width / aspect, height, 1e-4) * MARGIN
    camera.data.clip_start = 0.001
    camera.data.clip_end = depth * 4 + 1
    rotation = Matrix((right, up, -forward)).transposed().to_4x4()
    camera.matrix_world = Matrix.Translation(center + toward * (depth * 2 + 0.5)) @ rotation
    bpy.context.scene.camera = camera
    return camera, toward, up


def light_scene(toward, up):
    """A key light from above the camera's left shoulder, and soft grey ambient light."""
    sun = bpy.data.objects.new("preview-sun", bpy.data.lights.new("preview-sun", "SUN"))
    sun.data.energy = 3.0
    sun.data.angle = 0.3
    bpy.context.scene.collection.objects.link(sun)
    direction = (toward + up * 0.9 - toward.cross(up) * 0.5).normalized()
    sun.rotation_euler = direction.to_track_quat("Z", "Y").to_euler()
    world = bpy.data.worlds.new("preview-world")
    bpy.context.scene.world = world
    world.color = (0.35, 0.35, 0.37)
    if world.node_tree is None:
        world.use_nodes = True
    background = world.node_tree.nodes.get("Background")
    background.inputs["Color"].default_value = (0.35, 0.35, 0.37, 1.0)
    background.inputs["Strength"].default_value = 1.0


def silhouette(objects):
    """Draw every object in flat white."""
    material = common.node_material("silhouette")
    tree = material.node_tree
    tree.nodes.clear()
    emission = tree.nodes.new("ShaderNodeEmission")
    emission.inputs["Color"].default_value = (1, 1, 1, 1)
    output = tree.nodes.new("ShaderNodeOutputMaterial")
    tree.links.new(emission.outputs["Emission"], output.inputs["Surface"])
    for obj in objects:
        obj.data.materials.clear()
        obj.data.materials.append(material)
    world = bpy.data.worlds.new("black")
    bpy.context.scene.world = world
    world.color = (0, 0, 0)
    if world.node_tree is not None:
        world.node_tree.nodes.get("Background").inputs["Color"].default_value = (0, 0, 0, 1)


def render(path, size, background, samples):
    """Render the scene to a PNG; `background` is linear RGB or None for transparent."""
    scene = bpy.context.scene
    common.use_cycles(samples)
    scene.render.resolution_x, scene.render.resolution_y = size
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    if background is not None:
        flatten(path, background)


def flatten(path, background):
    """Lay a rendered PNG over a flat colour, keeping its size."""
    image = bpy.data.images.load(path)
    pixels = numpy.empty(len(image.pixels), dtype=numpy.float32)
    image.pixels.foreach_get(pixels)
    pixels = pixels.reshape(-1, 4)
    # Loaded pixels are linear; mix in linear space, then save back as sRGB.
    alpha = pixels[:, 3:4]
    pixels[:, :3] = pixels[:, :3] * alpha + numpy.array(background) * (1 - alpha)
    pixels[:, 3] = 1.0
    image.pixels.foreach_set(pixels.ravel())
    image.filepath_raw = path
    image.file_format = "PNG"
    image.save()
    bpy.data.images.remove(image)


def render_objects(objects, path, size, view, style, background, samples):
    _, toward, up = place_camera(objects, view, size)
    if style == "silhouette":
        silhouette(objects)
    else:
        light_scene(toward, up)
    render(path, size, background, samples)


def model_preview(context, label, path):
    """Render a written model in a fresh scene for the run's report."""
    common.reset_scene()
    objects = common.import_model(path)
    render_objects(
        objects, context.preview_file(label), PREVIEW_SIZE, "three_quarter", "shaded",
        PREVIEW_BACKGROUND, 24,
    )


def run_render_preview(step, context):
    objects = common.import_model(context.path(step["input"]))
    background = step["background"]
    color = background["color"] if background["kind"] == "color" else None
    render_objects(
        objects, context.path(step["output"]), tuple(step["size"]), step["view"], step["style"],
        color, 32,
    )
    context.wrote(step["output"])
    context.note(f"rendered {step['input']} from the {step['view'].replace('_', ' ')} view")
