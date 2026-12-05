"""Node graphs for procedural materials and wear.

Every pattern reads coordinates from `Coordinates`. On a tileable plane
they wrap the UV square onto a torus in four dimensions, so 4D noise
repeats exactly across the square's edges. On a model they follow its
shape, scaled to its longest side, so patterns do not break at UV seams.
"""

import math

import recipe_common as common

TAU = 2 * math.pi


class Graph:
    """Small helpers for building a shader node tree."""

    def __init__(self, tree):
        self.tree = tree

    def node(self, kind, **properties):
        node = self.tree.nodes.new(kind)
        for name, value in properties.items():
            setattr(node, name, value)
        return node

    def feed(self, target, value):
        if hasattr(value, "is_linked"):
            self.tree.links.new(value, target)
        elif isinstance(value, (int, float)) and target.type == "RGBA":
            target.default_value = (value, value, value, 1.0)
        elif isinstance(value, (tuple, list)) and len(value) == 3 and target.type == "RGBA":
            target.default_value = (*value, 1.0)
        else:
            target.default_value = value

    def math(self, operation, first, second=0.0, clamp=False):
        node = self.node("ShaderNodeMath", operation=operation, use_clamp=clamp)
        self.feed(node.inputs[0], first)
        self.feed(node.inputs[1], second)
        return node.outputs[0]

    def vector(self, operation, first, second, output="Vector"):
        node = self.node("ShaderNodeVectorMath", operation=operation)
        self.feed(node.inputs[0], first)
        self.feed(node.inputs[1], second)
        return node.outputs[output]

    def combine(self, x, y, z):
        node = self.node("ShaderNodeCombineXYZ")
        for socket, value in zip(node.inputs, (x, y, z)):
            self.feed(socket, value)
        return node.outputs["Vector"]

    def separate(self, vector):
        node = self.node("ShaderNodeSeparateXYZ")
        self.feed(node.inputs["Vector"], vector)
        return node.outputs["X"], node.outputs["Y"], node.outputs["Z"]

    def mix(self, factor, first, second, data_type="RGBA"):
        node = self.node("ShaderNodeMix", data_type=data_type)
        if data_type == "RGBA":
            node.clamp_factor = True
        self.feed(common.socket(node.inputs, "Factor"), factor)
        self.feed(common.socket(node.inputs, "A"), first)
        self.feed(common.socket(node.inputs, "B"), second)
        return common.socket(node.outputs, "Result")

    def remap(self, value, low, high):
        """`value` from `low` to `high` as 0 to 1, clamped."""
        node = self.node("ShaderNodeMapRange", clamp=True)
        self.feed(node.inputs["Value"], value)
        self.feed(node.inputs["From Min"], low)
        self.feed(node.inputs["From Max"], high)
        return node.outputs["Result"]

    def noise(self, coordinates, scale, detail, roughness=0.5, distortion=0.0):
        vector, w = coordinates
        node = self.node("ShaderNodeTexNoise", noise_dimensions="4D")
        self.feed(node.inputs["Vector"], vector)
        self.feed(node.inputs["W"], w)
        node.inputs["Scale"].default_value = scale
        node.inputs["Detail"].default_value = detail
        node.inputs["Roughness"].default_value = roughness
        node.inputs["Distortion"].default_value = distortion
        return node.outputs["Factor"]


class Coordinates:
    """Pattern coordinates for one surface: (vector, w) pairs for 4D noise."""

    def __init__(self, graph, tiles, size, seed):
        self.graph = graph
        self.tiles = tiles
        self.offset = (seed * 0.618 % 97.0, seed * 0.414 % 89.0, seed * 0.732 % 83.0)
        texture = graph.node("ShaderNodeTexCoord")
        self.uv = texture.outputs["UV"]
        self.object = texture.outputs["Object"]
        self.size = size

    def blobs(self):
        """Isotropic coordinates where scale 1 is one feature across the surface."""
        if self.tiles:
            return self.stretched(1.0, 1.0)
        place = self.graph.vector("DIVIDE", self.object, (self.size, self.size, self.size))
        return self.graph.vector("ADD", place, self.offset), self.offset[0]

    def stretched(self, across_u, across_v):
        """Coordinates where scale 1 repeats `across_u` times along U and `across_v` along V."""
        graph = self.graph
        u, v, _ = graph.separate(self.uv)
        if not self.tiles:
            scaled = graph.combine(graph.math("MULTIPLY", u, across_u),
                                   graph.math("MULTIPLY", v, across_v), 0.0)
            return graph.vector("ADD", scaled, self.offset), self.offset[1]
        # Each UV direction becomes a circle whose circumference is its repeat count.
        turn_u, turn_v = graph.math("MULTIPLY", u, TAU), graph.math("MULTIPLY", v, TAU)
        radius_u, radius_v = across_u / TAU, across_v / TAU
        x = graph.math("MULTIPLY", graph.math("COSINE", turn_u), radius_u)
        y = graph.math("MULTIPLY", graph.math("SINE", turn_u), radius_u)
        z = graph.math("MULTIPLY", graph.math("COSINE", turn_v), radius_v)
        w = graph.math("MULTIPLY", graph.math("SINE", turn_v), radius_v)
        vector = graph.vector("ADD", graph.combine(x, y, z), self.offset)
        return vector, graph.math("ADD", w, self.offset[2])


def scaled(graph, color, factor):
    return graph.vector("MULTIPLY", tuple(color), (factor, factor, factor))


def camo(graph, coordinates, material):
    colors = material["colors"]
    field = graph.noise(coordinates.blobs(), material["scale"], 3.0, 0.55, 0.35)
    ramp = graph.node("ShaderNodeValToRGB")
    ramp.color_ramp.interpolation = "CONSTANT"
    elements = ramp.color_ramp.elements
    # Equal shares of noise's middle range, where most of its values fall.
    for index, color in enumerate(colors):
        position = 0.0 if index == 0 else 0.5 + (index / len(colors) - 0.5) * 0.36
        element = elements[index] if index < len(elements) else elements.new(position)
        element.position = position
        element.color = (*color, 1.0)
    graph.feed(ramp.inputs["Factor"], field)
    return {
        "base_color": ramp.outputs["Color"], "roughness": material["roughness"],
        "metallic": 0.0, "height": 0.0,
    }


def metal(graph, coordinates, material):
    drift = graph.noise(coordinates.blobs(), 3.0, 4.0)
    streaks = graph.noise(coordinates.stretched(3.0, 300.0), 1.0, 2.0)
    variation, brushed = material["variation"], material["brushed"]
    color = graph.mix(graph.math("MULTIPLY", drift, variation),
                      scaled(graph, material["color"], 1.0 - 0.25 * variation),
                      scaled(graph, material["color"], 1.0 + 0.15 * variation))
    roughness = graph.math("ADD", material["roughness"], graph.math(
        "ADD", graph.math("MULTIPLY", graph.math("SUBTRACT", streaks, 0.5), 0.3 * brushed),
        graph.math("MULTIPLY", graph.math("SUBTRACT", drift, 0.5), 0.2 * variation)), clamp=True)
    return {
        "base_color": color, "roughness": roughness, "metallic": 1.0,
        "height": graph.math("MULTIPLY", streaks, 0.15 * brushed),
    }


def fabric(graph, coordinates, material):
    threads = float(round(material["weave_scale"])) if coordinates.tiles else material["weave_scale"]
    u, v, _ = graph.separate(coordinates.uv)
    along_u, along_v = graph.math("MULTIPLY", u, threads), graph.math("MULTIPLY", v, threads)
    warp = graph.math("ADD", 0.5, graph.math("MULTIPLY", 0.5, graph.math(
        "SINE", graph.math("MULTIPLY", along_u, TAU))))
    weft = graph.math("ADD", 0.5, graph.math("MULTIPLY", 0.5, graph.math(
        "SINE", graph.math("MULTIPLY", along_v, TAU))))
    # Threads pass over and under in a checker of thread crossings.
    over = graph.math("MODULO", graph.math(
        "ADD", graph.math("FLOOR", along_u), graph.math("FLOOR", along_v)), 2.0)
    weave = graph.mix(over, warp, weft, data_type="FLOAT")
    drift = graph.noise(coordinates.blobs(), 4.0, 3.0)
    shade = graph.math("ADD", 0.72, graph.math("MULTIPLY", weave, 0.28))
    tinted = graph.mix(graph.math("MULTIPLY", drift, material["variation"]),
                       scaled(graph, material["color"], 0.85),
                       scaled(graph, material["color"], 1.1))
    color = graph.vector("MULTIPLY", tinted, graph.combine(shade, shade, shade))
    return {
        "base_color": color, "roughness": material["roughness"], "metallic": 0.0,
        "height": graph.math("MULTIPLY", weave, 0.5),
    }


def rubber(graph, coordinates, material):
    grain = graph.noise(coordinates.blobs(), 150.0, 2.0, 0.6)
    color = graph.mix(grain, scaled(graph, material["color"], 0.94), scaled(graph, material["color"], 1.06))
    roughness = graph.math("ADD", material["roughness"],
                           graph.math("MULTIPLY", graph.math("SUBTRACT", grain, 0.5), 0.1), clamp=True)
    return {
        "base_color": color, "roughness": roughness, "metallic": 0.0,
        "height": graph.math("MULTIPLY", grain, 0.3 * material["grain"]),
    }


MATERIALS = {"camo": camo, "metal": metal, "fabric": fabric, "rubber": rubber}


def edge_mask(graph, coordinates, amount):
    """Convex edges, broken up by noise, growing with `amount`."""
    bevel = graph.node("ShaderNodeBevel", samples=16)
    bevel.inputs["Radius"].default_value = 0.02 * coordinates.size
    geometry = graph.node("ShaderNodeNewGeometry")
    facing = graph.vector(
        "DOT_PRODUCT", bevel.outputs["Normal"], geometry.outputs["Normal"], output="Value",
    )
    edge = graph.remap(graph.math("SUBTRACT", 1.0, facing), 0.0, 0.08)
    breakup = graph.noise(coordinates.blobs(), 18.0, 4.0)
    reach = graph.math("ADD", graph.math("MULTIPLY", edge, 1.4 * amount),
                       graph.math("MULTIPLY", graph.math("SUBTRACT", breakup, 0.5), 0.8))
    return graph.remap(reach, 0.5, 0.6)


def scratch_mask(graph, coordinates, amount):
    lines = graph.noise(coordinates.stretched(24.0, 240.0), 1.0, 6.0, 0.6)
    thin = graph.remap(graph.math("ABSOLUTE", graph.math("SUBTRACT", lines, 0.5)), 0.008, 0.0)
    # Scratches come in short clusters: only where a finer patch noise is high.
    patches = graph.noise(coordinates.blobs(), 9.0, 3.0)
    present = graph.remap(patches, 0.72 - 0.25 * amount, 0.76 - 0.25 * amount)
    return graph.math("MULTIPLY", thin, present)


def apply_wear(graph, coordinates, channels, wear):
    """Lay dirt, scratches and edge scuffs over a material's channels."""
    dirt = graph.math("MULTIPLY", graph.remap(
        graph.noise(coordinates.blobs(), 2.5, 6.0, 0.6), 0.68 - 0.3 * wear["dirt"],
        0.83 - 0.3 * wear["dirt"]), 0.85 if wear["dirt"] > 0 else 0.0)
    worn = scratch_mask(graph, coordinates, wear["scratches"]) if wear["scratches"] > 0 else 0.0
    if wear["edge_scuffs"] > 0:
        worn = graph.math("MAXIMUM", worn, edge_mask(graph, coordinates, wear["edge_scuffs"]))
    color = graph.mix(worn, channels["base_color"], wear["scuff_color"])
    channels["base_color"] = graph.mix(dirt, color, wear["dirt_color"])
    rough = graph.mix(worn, channels["roughness"], 0.35, data_type="FLOAT")
    channels["roughness"] = graph.mix(dirt, rough, 0.95, data_type="FLOAT")
    # Paint wears through to bare metal.
    channels["metallic"] = graph.mix(worn, channels["metallic"], 1.0, data_type="FLOAT")
    channels["height"] = graph.math("SUBTRACT", channels["height"], graph.math("MULTIPLY", worn, 0.2))


def build(tree, material, wear, tiles, size, seed):
    """Build the channels of a procedural material: sockets or constants per
    PBR channel, and a bumped `normal` socket."""
    graph = Graph(tree)
    coordinates = Coordinates(graph, tiles, size, seed)
    channels = MATERIALS[material["kind"]](graph, coordinates, material)
    if wear is not None:
        apply_wear(graph, coordinates, channels, wear)
    bump = graph.node("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 1.0
    bump.inputs["Distance"].default_value = 0.002 * size
    graph.feed(bump.inputs["Height"], channels["height"])
    channels["normal"] = bump.outputs["Normal"]
    return channels
