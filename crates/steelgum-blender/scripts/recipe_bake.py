"""Baking material channels to PBR map images with Cycles.

Colour and value channels bake as emission, so each map holds exactly the
channel's value with no lighting. Normal and ambient occlusion maps use
Cycles' own bake types.
"""

import bpy

import recipe_common as common

DATA_MAPS = {"roughness", "metallic", "normal", "ambient_occlusion"}
EMIT_MAPS = {"base_color", "roughness", "metallic"}
PRINCIPLED_INPUTS = {"base_color": "Base Color", "roughness": "Roughness", "metallic": "Metallic"}


def new_map(name, size, map_kind):
    image = bpy.data.images.new(name, size, size, alpha=False, float_buffer=False)
    image.colorspace_settings.name = "Non-Color" if map_kind in DATA_MAPS else "sRGB"
    return image


def materials_of(objects):
    found = []
    for obj in objects:
        for slot in obj.material_slots:
            if slot.material is not None and slot.material not in found:
                found.append(slot.material)
    if not found:
        raise common.StepError("the model has no materials to bake")
    return found


def principled_channel(material, map_kind):
    """The socket feeding a Principled input, or its constant value."""
    shader = common.principled(material)
    target = shader.inputs[PRINCIPLED_INPUTS[map_kind]]
    if target.is_linked:
        return target.links[0].from_socket
    return target.default_value


class Target:
    """An image node made the active bake target in every material, for one bake."""

    def __init__(self, materials, image):
        self.nodes = []
        for material in materials:
            node = material.node_tree.nodes.new("ShaderNodeTexImage")
            node.image = image
            material.node_tree.nodes.active = node
            node.select = True
            self.nodes.append((material, node))

    def remove(self):
        for material, node in self.nodes:
            material.node_tree.nodes.remove(node)


class EmitChannel:
    """Route a channel through an emission shader to the material output."""

    def __init__(self, material, value):
        tree = material.node_tree
        self.material = material
        self.output = common.output_node(material)
        surface = self.output.inputs["Surface"]
        self.previous = surface.links[0].from_socket if surface.is_linked else None
        self.emission = tree.nodes.new("ShaderNodeEmission")
        color = self.emission.inputs["Color"]
        if hasattr(value, "is_linked"):
            tree.links.new(value, color)
        elif isinstance(value, float):
            color.default_value = (value, value, value, 1.0)
        else:
            color.default_value = tuple(value)
        tree.links.new(self.emission.outputs["Emission"], surface)

    def remove(self):
        tree = self.material.node_tree
        tree.nodes.remove(self.emission)
        if self.previous is not None:
            tree.links.new(self.previous, self.output.inputs["Surface"])


def bake(objects, map_kind, image, channel, margin, samples, high_poly=None):
    """Bake one map onto `objects`' UVs into `image`.

    `channel(material, map_kind)` gives the socket or constant to bake for
    emission maps. With `high_poly`, detail comes from those objects instead.
    """
    common.use_cycles(samples)
    scene = bpy.context.scene
    scene.render.bake.margin = margin
    targets = Target(materials_of(objects), image)
    sources = high_poly if high_poly is not None else objects
    routed = []
    if map_kind in EMIT_MAPS:
        routed = [EmitChannel(material, channel(material, map_kind)) for material in materials_of(sources)]
    bake_type = {"normal": "NORMAL", "ambient_occlusion": "AO"}.get(map_kind, "EMIT")
    selected = list(objects) + list(high_poly or [])
    common.select_only(selected, objects[0])
    options = {"type": bake_type, "margin": margin, "use_clear": True}
    if bake_type == "NORMAL":
        options["normal_space"] = "TANGENT"
    if high_poly is not None:
        options["use_selected_to_active"] = True
        options["cage_extrusion"] = scene.render.bake.cage_extrusion
    try:
        bpy.ops.object.bake(**options)
    finally:
        for route in routed:
            route.remove()
        targets.remove()


def save(image, path):
    image.filepath_raw = path
    image.file_format = "PNG"
    image.save()


def textured_material(name, maps):
    """A Principled material reading the baked maps, as glTF exports them."""
    material = common.node_material(name)
    tree = material.node_tree
    shader = common.principled(material)
    for map_kind, image in maps.items():
        node = tree.nodes.new("ShaderNodeTexImage")
        node.image = image
        if map_kind in PRINCIPLED_INPUTS:
            tree.links.new(node.outputs["Color"], shader.inputs[PRINCIPLED_INPUTS[map_kind]])
        elif map_kind == "normal":
            normal = tree.nodes.new("ShaderNodeNormalMap")
            tree.links.new(node.outputs["Color"], normal.inputs["Color"])
            tree.links.new(normal.outputs["Normal"], shader.inputs["Normal"])
        elif map_kind == "ambient_occlusion":
            # glTF reads occlusion from a glTF Material Output group's Occlusion input.
            occlusion = gltf_settings_node(tree)
            tree.links.new(node.outputs["Color"], occlusion.inputs["Occlusion"])
    if "metallic" not in maps:
        shader.inputs["Metallic"].default_value = 0.0
    return material


def gltf_settings_node(tree):
    group = bpy.data.node_groups.get("glTF Material Output")
    if group is None:
        group = bpy.data.node_groups.new("glTF Material Output", "ShaderNodeTree")
        group.interface.new_socket("Occlusion", in_out="INPUT", socket_type="NodeSocketFloat")
    node = tree.nodes.new("ShaderNodeGroup")
    node.node_tree = group
    return node


def apply_material(objects, material):
    for obj in objects:
        obj.data.materials.clear()
        obj.data.materials.append(material)
