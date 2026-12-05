"""The bake step: a model's own materials, or a high-poly model's detail,
baked to PBR maps on its UVs."""

import bpy

import recipe_bake
import recipe_common as common
import recipe_render

SAMPLES = {"ambient_occlusion": 64, "normal": 8}
EMIT_SAMPLES = 8
MARGIN = 16


def run(step, context):
    objects = common.import_model(context.path(step["input"]))
    target = common.join_meshes(objects)
    common.require_uvs(target, step["input"])
    source = step["source"]
    high_poly = None
    if source["kind"] == "high_poly":
        high_poly = common.import_model(context.path(source["mesh"]))
        bpy.context.scene.render.bake.cage_extrusion = source["cage_extrusion"]
    baked = {}
    for entry in step["maps"]:
        kind = entry["map"]
        image = recipe_bake.new_map(kind, step["size"], kind)
        recipe_bake.bake(
            [target], kind, image, recipe_bake.principled_channel, MARGIN,
            SAMPLES.get(kind, EMIT_SAMPLES), high_poly,
        )
        recipe_bake.save(image, context.path(entry["output"]))
        context.wrote(entry["output"])
        baked[kind] = image
    context.note(f"baked {len(baked)} {step['size']} px maps onto {step['input']}")
    model = step.get("model")
    if model is None:
        return
    for obj in high_poly or []:
        bpy.data.objects.remove(obj, do_unlink=True)
    recipe_bake.apply_material([target], recipe_bake.textured_material("baked", baked))
    path = context.path(model)
    common.export_model(path)
    context.wrote(model)
    recipe_render.model_preview(context, model, path)
