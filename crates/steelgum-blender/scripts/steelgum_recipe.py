"""Run one Steelgum recipe step in Blender.

Steelgum starts Blender as

    blender --background --factory-startup --python-exit-code 1 \
        --python steelgum_recipe.py -- JOB.json

The job (kind `steelgum.recipe-job`) holds the recipe, a map from every
project-relative path it names to the absolute file to read or write, the
folder for preview images and the result file. The script writes the
result (kind `steelgum.recipe-result`) whether the step succeeds or fails.
These scripts ship inside Steelgum and read only the recipe version they
were written for.
"""

import json
import pathlib
import sys
import traceback

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import recipe_common
import recipe_render
import step_bake
import step_blockout
import step_decal
import step_mesh
import step_texture

JOB_KIND = "steelgum.recipe-job"
RESULT_KIND = "steelgum.recipe-result"
EXCHANGE_VERSION = 1
RECIPE_VERSION = 1

STEPS = {
    "blockout": step_blockout.run,
    "uv_unwrap": step_mesh.run_uv_unwrap,
    "decimate": step_mesh.run_decimate,
    "lods": step_mesh.run_lods,
    "bake": step_bake.run,
    "procedural_texture": step_texture.run,
    "decal": step_decal.run,
    "render_preview": recipe_render.run_render_preview,
}


def write_result(path, outcome):
    text = json.dumps({"kind": RESULT_KIND, "version": EXCHANGE_VERSION, "outcome": outcome})
    pathlib.Path(path).write_text(text + "\n", encoding="utf-8")


def run(job):
    if job.get("kind") != JOB_KIND or job.get("version") != EXCHANGE_VERSION:
        raise recipe_common.StepError(
            f"this script reads {JOB_KIND} version {EXCHANGE_VERSION} jobs"
        )
    recipe = job["recipe"]
    if recipe.get("version") != RECIPE_VERSION:
        raise recipe_common.StepError(
            f"this script runs steelgum.recipe version {RECIPE_VERSION}"
        )
    step = recipe["step"]
    context = recipe_common.Context(job)
    recipe_common.reset_scene()
    STEPS[step["type"]](step, context)
    return {
        "status": "succeeded",
        "outputs": context.outputs,
        "previews": context.previews,
        "notes": context.notes,
    }


def main():
    job_path = sys.argv[sys.argv.index("--") + 1]
    job = json.loads(pathlib.Path(job_path).read_text(encoding="utf-8"))
    try:
        outcome = run(job)
    except recipe_common.StepError as problem:
        outcome = {"status": "failed", "error": str(problem)}
    except Exception as problem:  # Every other failure is still reported to Steelgum.
        traceback.print_exc()
        outcome = {"status": "failed", "error": f"{type(problem).__name__}: {problem}"}
    write_result(job["result"], outcome)
    print(f"steelgum recipe: {outcome['status']}")


main()
