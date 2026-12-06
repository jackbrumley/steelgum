"""Find the engine collision names a game uses, so plumbing them is not flagged.

A game that hands Steelgum's colliders to Steelgum's API names them on many
lines: `colliders: &SceneColliders`, `collision.colliders_mut()`,
`CollisionLayer::Movement`. Those lines carry engine values, they do not
implement collision, so the physics signal skips them. The game's own
collision code (sweeps, overlap maths, its own collider types and methods)
still matches.

The names come from the whole game, because a value bound in one file is
passed through others:

- engine collision types: names imported from a `steelgum*` crate, by `use`
  or by a qualified path, that contain "collid" or "collision";
- engine collision values: bindings annotated with such a type
  (`colliders: &mut SceneColliders`, `collision: Option<Res<SceneCollision>>`)
  and functions that return one (`fn colliders(&self) -> SceneColliders`).
"""

from dataclasses import dataclass, field
import re


ENGINE_USE = re.compile(r"\buse\s+(steelgum\w*::[^;]*);")
ENGINE_PATH = re.compile(r"\bsteelgum\w*::(?:\w+::)*(\w+)")
IDENTIFIER = re.compile(r"\b[A-Za-z_]\w*\b")
COLLISION_WORD = re.compile(r"collid|collision", re.IGNORECASE)
# A binding or field annotation: `name: Type`, not a path `a::b`.
BINDING = re.compile(r"(?<![\w:])([a-z_][a-z0-9_]*)\s*:(?!:)")
RETURNING = re.compile(r"\bfn\s+(\w+)\b[^;{]*?->([^;{]+)")
# Where an annotation's type ends at depth zero.
TYPE_END = set(",;={)|")
OPENING = set("<([")
CLOSING = set(">)]")
# A word reached through an engine name: `collision.colliders_mut()`.
RECEIVER = re.compile(r"(\w+)\s*(?:\(\s*\))?\s*(?:\.|::)\s*$")
USE_KEYWORDS = {"self", "super", "crate", "as"}


@dataclass
class EngineNames:
    """Collision names that refer to Steelgum's own types and values."""

    types: set = field(default_factory=set)
    values: set = field(default_factory=set)

    def __contains__(self, name):
        return name in self.types or name in self.values

    def is_plumbing(self, line, match):
        """Return whether a physics match names an engine collision type or value."""
        word = match.group(0)
        if word in self:
            return True
        receiver = RECEIVER.search(line, 0, match.start())
        return bool(receiver and receiver.group(1) in self)


def annotation_type(text, start):
    """Return the type text of an annotation that starts at `start`."""
    depth = 0
    for index in range(start, len(text)):
        char = text[index]
        if char == ">" and text[index - 1] == "-":
            continue
        if char in OPENING:
            depth += 1
        elif char in CLOSING and depth:
            depth -= 1
        elif char in TYPE_END and depth == 0:
            return text[start:index]
    return text[start:]


def engine_types(texts):
    names = set()
    for text in texts:
        for statement in ENGINE_USE.finditer(text):
            names.update(IDENTIFIER.findall(statement.group(1)))
        names.update(ENGINE_PATH.findall(text))
    return {name for name in names - USE_KEYWORDS if COLLISION_WORD.search(name)}


def mentions(type_text, types):
    return any(name in types for name in IDENTIFIER.findall(type_text))


def engine_values(texts, types):
    values = set()
    for text in texts:
        for binding in BINDING.finditer(text):
            if mentions(annotation_type(text, binding.end()), types):
                values.add(binding.group(1))
        for function in RETURNING.finditer(text):
            if mentions(function.group(2), types):
                values.add(function.group(1))
    return values


def engine_names(texts):
    """Collect the engine collision names used across a game's Rust sources.

    `texts` are whole files with comments removed and strings blanked.
    """
    types = engine_types(texts)
    return EngineNames(types, engine_values(texts, types))
