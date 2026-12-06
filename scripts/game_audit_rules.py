"""The text rules the game code audit applies, each with the reason it counts.

The rules are heuristics: they read source text without compiling it. They aim
to over-report a little, because a false positive costs a line in the ledger
while a missed engine dependency hides debt. They also aim not to flag what is
already counted: every line of game code is debt in the line count, so a flag
must say something more specific than "this line calls the engine".

Bump RULES_VERSION whenever a change here alters what the scan counts. Ledgers
measured with older rules then fail until they are rebaselined on purpose with
`--rebaseline-rules-changed --reason`.
"""

import re


RULES_VERSION = 3

CATEGORIES = (
    "engine-domain",
    "tuning-constant",
    "style",
    "embedded-data",
    "raw-input",
    "external-tooling",
)

# engine-domain, per file. Ordinary engine API use (spawning meshes, text and
# cameras, loading handles, registering systems with `.add_systems`,
# `.insert_resource` or `impl Plugin for`) is already counted as lines of game
# code. Flagging it on every line only measured how much Bevy a file calls. So
# each file reports one flag per engine domain it touches, at the first use,
# with the number of lines that use it. App wiring is not a domain: it goes
# with whatever the file registers. Most Bevy names arrive through the prelude,
# so the rules match type and method names as well as `bevy::` paths.
FILE_DOMAINS = tuple((name, re.compile(pattern)) for name, pattern in (
    ("rendering", r"\b(?:Mesh3d|MeshMaterial3d|StandardMaterial|Mesh::(?:new|from)|"
     r"PointLight|DirectionalLight|SpotLight|AmbientLight|RenderLayers|Gizmos|"
     r"NotShadowCaster|NotShadowReceiver|"
     r"bevy::(?:render|pbr|core_pipeline|light|mesh|image|camera::visibility))\b"),
    ("ui", r"\b(?:Node\s*\{|Text::new|Text\(|Text2d|TextFont|TextColor|TextLayout|"
     r"BackgroundColor|BorderColor|UiRect|Interaction|ImageNode|bevy::(?:ui|text))"),
    ("audio", r"\b(?:AudioPlayer|AudioSource|PlaybackSettings|SpatialListener|AudioSink|"
     r"bevy::audio)\b"),
    ("input", r"\b(?:ButtonInput\s*<|AccumulatedMouse\w+|MouseMotion|MouseWheel|"
     r"Gamepad\b|bevy::input)"),
    ("camera", r"\b(?:Camera3d|Camera2d|Camera\s*\{|Projection::|PerspectiveProjection|"
     r"OrthographicProjection|bevy::camera(?!::visibility))"),
    ("asset", r"\b(?:AssetServer|asset_server\.load|Handle\s*<|Assets\s*<|"
     r"bevy::(?:asset|scene|gltf))"),
    ("window", r"\b(?:PrimaryWindow|Window\s*\{|CursorOptions|bevy::(?:window|winit))"),
    ("animation", r"\b(?:AnimationPlayer|AnimationGraph|AnimationClip|AnimationTransitions|"
     r"bevy::animation)\b"),
))

# engine-domain, per line. These signals point at a specific porting item
# rather than at engine use in general, so each line that has one is flagged.
# Physics stepping and collision queries count only outside
# `steelgum_physics` calls. Naming Steelgum's own collision types and values,
# such as `colliders: &SceneColliders` or `collision.colliders_mut()`, passes
# engine colliders to the engine and is not flagged either; see
# game_audit_engine_names.py for how those names are found.
PHYSICS = re.compile(
    r"\b(?:ray_?cast\w*|sweep\w*|penetrat\w*|collid\w*|collision\w*|aabb\w*|"
    r"(?:\w+_)?vel(?:ocity)?(?:\.[xyz]|\[\d\])?\s*[-+]=)",
    re.IGNORECASE,
)
SIGNALS = tuple((name, re.compile(pattern)) for name, pattern in (
    # Collider and penetration logic: projectiles, destruction, the controller.
    ("physics", PHYSICS.pattern),
    # Skinning and inverse binds: the animation and rig port.
    ("skinning", r"\b(?:SkinnedMesh\w*|inverse_bind\w*|skin_\w+|\w+_skin)\b"),
    # Particles and emitters: the effects port.
    ("particles", r"\b(?:[Pp]article\w*|[Ee]mitter\w*)\b"),
    # Render-to-texture lenses and mirrors: the camera port.
    ("render-to-texture", r"\b(?:RenderTarget\w*|ImageRenderTarget|render_target\w*|"
     r"TextureUsages::RENDER_ATTACHMENT)\b"),
    # Raw window and cursor control: the runner and the input runtime.
    ("cursor and window control", r"\b(?:CursorGrabMode|grab_mode|set_cursor_position|"
     r"cursor\w*\.visible|WindowMode::|PresentMode::|set_maximized)\b"),
    # Screen capture: the runner kit's capture.
    ("screen capture", r"\b(?:Screenshot|save_to_disk)\b"),
    # Custom shaders and materials: engine rendering.
    ("custom shader", r"\b(?:impl\s+Material\s+for|AsBindGroup|ShaderRef|MaterialExtension|"
     r"ExtendedMaterial)\b"),
))
# Physics and skinning words in a test's name describe behaviour, not use.
NAME_SIGNALS = {"physics", "skinning", "particles"}
TEST_SIGNATURE = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s")

# raw-input: keys and buttons read directly instead of authored input actions.
# Test code presses keys on purpose and is not flagged. A file mapped to a
# porting item that owns input (see game_audit_ledger.ENGINE_INPUT_ITEMS), such
# as a rebind screen or capture injecting input, implements that engine
# feature: its raw input counts as engine-domain instead.
RAW_INPUT = re.compile(
    r"\b(?:KeyCode::\w+|MouseButton::\w+|GamepadButton\w*|"
    r"ButtonInput\s*<\s*(?:KeyCode|MouseButton)\s*>)")

# embedded-data, outside test code: tests load fixtures on purpose.
INCLUDE = re.compile(r"\b(include_str|include_bytes)!")
JSON_MACRO = re.compile(r"\bjson!\s*[(\[{]")
LARGE_JSON_LINES = 8
# A hard-coded path is a string literal passed straight to a call that opens a
# file or loads an asset. Strings in format!, messages, extension checks and
# output names are not paths the game reads.
PATH_CALL = re.compile(
    r"(?:\bFile::(?:open|create)|\bfs::(?:read\w*|write|copy|metadata|create_dir\w*)|"
    r"\bPath::new|\bPathBuf::from|\bload(?:_with_settings|_folder)?(?:::<[^>(]*>)?|"
    r"(?P<join>\.join))\s*\(\s*&?\s*r?#*\"(?P<literal>(?:[^\"\\]|\\.)+)\"")
# `.join` also joins words, so only a literal that looks like a path counts.
PATH_LIKE = re.compile(r"^\S*(?:/\S*|\.[A-Za-z][A-Za-z0-9]{0,4})$")

# tuning-constant and style, outside test code. Numeric consts and literals
# assigned to tunable names belong in profile assets; colours belong in an
# authored theme. Names that hold versions, angles of geometry, counts,
# layers, mesh segments and steps, rates in hertz or a single tick are fixed
# facts, not tuning. `*_TICKS` durations stay tuning.
CONST_ITEM = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(const|static)\s+(?:mut\s+)?([A-Z_][A-Z0-9_]*)\s*:"
    r"\s*([^=]+?)\s*=\s*(.*)$"
)
NON_NUMERIC_TYPE = re.compile(r"&(?:'static\s+)?(?:str|\[&)|\bbool\b|\bAtomicBool\b")
NUMBER = re.compile(
    r"(?<![\w.])\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?(?:_?(?:f32|f64|[ui](?:8|16|32|64|128|size)))?\b"
    r"|(?<![\w.])\d[\d_]*\.(?![\w.])"
)
FIXED_NAME_WORDS = {
    "VERSION", "VERSIONS", "ANGLE", "ANGLES", "COUNT", "COUNTS", "LAYER", "LAYERS",
    "SEGMENTS", "STEPS", "HZ", "TICK",
}
# Array lengths and counters size storage or hand out IDs.
COUNTER_NAME_WORDS = {"LEN", "LENGTH", "SIZE", "NUM", "INDEX", "ID", "IDS", "NEXT", "COUNTER"}
INTEGER_TYPE = re.compile(r"^(?:usize|isize|[ui](?:8|16|32|64|128))$")
ATOMIC_TYPE = re.compile(r"\bAtomic\w+")
ARRAY_LENGTH = re.compile(r";\s*([A-Z_][A-Z0-9_]*)\s*\]")
STYLE_NAME_WORDS = {"COLOR", "COLOUR", "COLORS", "COLOURS"}
STYLE_VALUE = re.compile(r"\bColor::\w+|\b(?:Srgba|LinearRgba|Hsla|Oklcha)\b")
STYLE_TYPE = re.compile(r"\b(?:Color|Srgba|LinearRgba)\b")
TUNABLE = (
    r"speed|height|fov|gravity|ticks?|radius|damage|range|velocity|accel\w*|jump|"
    r"distance|reach|stamina|recoil|spread|duration|delay|cooldown|volume|mass|"
    r"friction|impulse|health|sensitivity|zoom|timeout|frames|rate|force|strength|"
    r"illuminance|brightness|intensity|lift|weight|drag|angle|pitch|yaw"
)
TUNABLE_ASSIGNMENT = re.compile(
    rf"(?:\blet\s+(?:mut\s+)?|^\s*|[{{,(]\s*)\"?(\w*(?:{TUNABLE})\w*)\"?\s*"
    rf"(?::\s*[\w<>\[\]; ]+\s*=|=|:)\s*(-?\d[\d_]*(?:\.\d*)?(?:[eE][+-]?\d+)?\w*)\s*[,;}})]?\s*$",
    re.IGNORECASE,
)
# Zero and one are resets and identities, not tuning.
TRIVIAL_VALUES = {0.0, 1.0, -1.0}
RUST_NUMBER = re.compile(
    r"(-?\d[\d_]*(?:\.\d*)?(?:[eE][+-]?\d+)?)(?:_?[fiu]\d+|_?[iu]size)?")

# external-tooling: one flag per script that makes content outside Steelgum,
# weighted by the script's lines of code.
TOOLING = (
    ("Blender", re.compile(r"^\s*(?:import|from)\s+bpy\b|\bblender\b.*(?:-b|--background)")),
    ("download", re.compile(
        r"\burllib\.request\b|\brequests\.(?:get|post)\b|\burlretrieve\b|"
        r"(?:^|[\s;|&(])(?:curl|wget)\s|\bInvoke-WebRequest\b|\bfetch\(")),
    ("content bake", re.compile(
        r"\bexport_scene\b|\bsave_as_mainfile\b|\bbpy\.ops\.\w+\.export|\bwrite_bytes\(|"
        r"\bwrite_text\(|\bopen\(.*['\"][wa]b?['\"]|\bjson\.dump\(|\.save\(|\.write\(\w+,")),
    ("asset processing", re.compile(
        r"\.(?:glb|gltf|wav|png|fbx|obj|blend)\b|\b(?:read_glb|wave\.open)\b")),
)


def name_words(name):
    return {word.upper() for word in name.split("_") if word}


def is_style_constant(name, type_name, value):
    return bool(name_words(name) & STYLE_NAME_WORDS or STYLE_TYPE.search(type_name)
                or STYLE_VALUE.search(value))


def is_fixed_constant(name, type_name, array_lengths):
    """Return whether a numeric const holds a fixed fact rather than tuning."""
    words = name_words(name)
    if words & FIXED_NAME_WORDS or ATOMIC_TYPE.search(type_name) or name in array_lengths:
        return True
    return bool(INTEGER_TYPE.match(type_name.strip()) and words & COUNTER_NAME_WORDS)
