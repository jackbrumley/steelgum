"""Shared helpers for Steelgum's recipe step scripts.

Recipes use the glTF frame Steelgum uses everywhere: metres, +Y up, -Z
forward. Blender is Z-up, and its glTF importer and exporter convert
(x, y, z) in glTF to (x, -z, y) in Blender. Steps that place things from
recipe numbers convert with `to_blender`.
"""

import math

import bmesh
import bpy
from mathutils import Euler, Matrix, Vector

# glTF (x, y, z) -> Blender (x, -z, y), and back.
GLTF_TO_BLENDER = Matrix(((1, 0, 0, 0), (0, 0, -1, 0), (0, 1, 0, 0), (0, 0, 0, 1)))
BLENDER_TO_GLTF = GLTF_TO_BLENDER.inverted()


class StepError(Exception):
    """A problem with the recipe's inputs that the step reports as its failure."""


class Context:
    """What a step reads from its job, and what it reports back."""

    def __init__(self, job):
        self.files = job["files"]
        self.previews_folder = job["previews"]
        self.outputs = []
        self.previews = []
        self.notes = []

    def path(self, project_path):
        """The absolute file for a project-relative path the recipe names."""
        try:
            return self.files[project_path]
        except KeyError as missing:
            raise StepError(f"the job does not map {project_path}") from missing

    def wrote(self, project_path):
        self.outputs.append(project_path)

    def preview_file(self, label):
        """A new file in the previews folder for an image of `label`."""
        name = f"{len(self.previews)}.png"
        self.previews.append({"label": label, "file": name})
        return f"{self.previews_folder}/{name}"

    def note(self, text):
        self.notes.append(text)


def to_blender(translation, rotation_degrees):
    """A glTF-frame translation and XYZ Euler rotation as a Blender matrix."""
    rotation = Euler([math.radians(angle) for angle in rotation_degrees], "XYZ")
    local = Matrix.Translation(Vector(translation)) @ rotation.to_matrix().to_4x4()
    return GLTF_TO_BLENDER @ local @ BLENDER_TO_GLTF


def gltf_vector(vector):
    """A glTF-frame direction or point as a Blender vector."""
    return (GLTF_TO_BLENDER @ Vector((*vector, 0.0))).xyz


def reset_scene():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def node_material(name):
    """A new material with its node tree. Blender 5 always gives one; 4.x needs use_nodes."""
    material = bpy.data.materials.new(name)
    if material.node_tree is None:
        material.use_nodes = True
    return material


def principled(material):
    for node in material.node_tree.nodes:
        if node.bl_idname == "ShaderNodeBsdfPrincipled":
            return node
    raise StepError(f"material {material.name!r} has no Principled BSDF")


def output_node(material):
    for node in material.node_tree.nodes:
        if node.bl_idname == "ShaderNodeOutputMaterial":
            return node
    return material.node_tree.nodes.new("ShaderNodeOutputMaterial")


def flat_material(name, base_color, metallic, roughness):
    material = node_material(name)
    shader = principled(material)
    shader.inputs["Base Color"].default_value = (*base_color, 1.0)
    shader.inputs["Metallic"].default_value = metallic
    shader.inputs["Roughness"].default_value = roughness
    return material


def import_model(path):
    """Import a glTF model; return its mesh objects."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    meshes = [obj for obj in bpy.data.objects if obj not in before and obj.type == "MESH"]
    if not meshes:
        raise StepError(f"{path} holds no mesh")
    return meshes


def export_model(path):
    """Write every object in the scene as a GLB, +Y up, with modifiers applied."""
    bpy.ops.export_scene.gltf(
        filepath=path,
        export_format="GLB",
        export_yup=True,
        export_apply=True,
        export_materials="EXPORT",
        export_cameras=False,
        export_lights=False,
    )


def triangle_count(objects):
    graph = bpy.context.evaluated_depsgraph_get()
    total = 0
    for obj in objects:
        mesh = obj.evaluated_get(graph).to_mesh()
        mesh.calc_loop_triangles()
        total += len(mesh.loop_triangles)
        obj.evaluated_get(graph).to_mesh_clear()
    return total


def scene_meshes():
    return [obj for obj in bpy.context.scene.objects if obj.type == "MESH"]


def select_only(objects, active):
    for obj in bpy.context.view_layer.objects:
        obj.select_set(False)
    for obj in objects:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = active


def join_meshes(objects):
    """Join mesh objects into one, keeping materials, and return it."""
    if len(objects) == 1:
        return objects[0]
    select_only(objects, objects[0])
    bpy.ops.object.join()
    return bpy.context.view_layer.objects.active


def require_uvs(obj, path):
    if not obj.data.uv_layers:
        raise StepError(f"{path} has no UVs; run a uv_unwrap recipe first")


def socket(sockets, name):
    """The visible socket of a name, for nodes such as Mix that keep hidden copies."""
    for candidate in sockets:
        if candidate.name == name and candidate.enabled:
            return candidate
    raise StepError(f"no {name} socket")


def smooth_by_angle(mesh, angle_degrees):
    """Smooth faces, keeping edges sharper than the angle hard by splitting them."""
    geometry = bmesh.new()
    geometry.from_mesh(mesh)
    limit = math.radians(angle_degrees)
    sharp = [
        edge for edge in geometry.edges
        if not edge.is_manifold or edge.calc_face_angle(0.0) > limit
    ]
    bmesh.ops.split_edges(geometry, edges=sharp)
    for face in geometry.faces:
        face.smooth = True
    geometry.to_mesh(mesh)
    geometry.free()


def use_cycles(samples):
    """Cycles on the CPU: the same pixels on every machine, with or without a GPU."""
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = samples
    scene.cycles.use_denoising = False
    scene.cycles.seed = 0
    scene.view_settings.view_transform = "Standard"
