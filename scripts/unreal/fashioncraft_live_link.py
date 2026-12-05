"""FashionCraft Live Link receiver for the Unreal Editor.

Run it in the editor's Python (Tools > Execute Python Script, or `py <this file> <folder>` in the
console). It opens the layer FashionCraft keeps in the Live Link folder on a USD Stage actor and
reloads the stage whenever the manifest beside it names a new frame.

It needs the USD Importer plugin ("USDImporter") and the Python Editor Script Plugin, both
shipped with the engine. It reads the folder only; it never connects to FashionCraft.

    py fashioncraft_live_link.py "C:/Users/me/Documents/FashionCraft/LiveLink"
    py fashioncraft_live_link.py stop

The protocol (docs/live-link.md, version 1): `<name>.usda` is replaced atomically on every
frame and `<name>.link.json` after it, holding `sequence`, `bytes` and `fnv1a64` of the layer.
"""

import json
import os
import sys

import unreal

PROTOCOL = "fashioncraft-live-link"
VERSION = 1
LABEL = "FashionCraftLiveLink"
# The callback's handle and what was last loaded live on the `unreal` module, which outlives a
# script run, so a second run replaces the first instead of adding to it.
STATE = "_fashioncraft_live_link"


def fnv1a64(data):
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return "%016x" % value


def read_manifest(folder, name):
    """The manifest, or None while it is missing or being replaced."""
    try:
        with open(os.path.join(folder, name + ".link.json"), "r", encoding="utf-8") as handle:
            manifest = json.load(handle)
    except (OSError, ValueError):
        return None
    if manifest.get("protocol") != PROTOCOL or manifest.get("version", 0) > VERSION:
        return None
    return manifest


def layer_matches(folder, manifest):
    """Whether the layer on disk is the one the manifest names (it is replaced first)."""
    try:
        with open(os.path.join(folder, manifest["layer"]), "rb") as handle:
            data = handle.read()
    except OSError:
        return False
    return len(data) == manifest["bytes"] and fnv1a64(data) == manifest["fnv1a64"]


def stage_actor(layer_path):
    """The stage actor of the link, made when it is not in the level yet."""
    actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
    for actor in actors.get_all_level_actors():
        if isinstance(actor, unreal.UsdStageActor) and actor.get_actor_label() == LABEL:
            break
    else:
        actor = actors.spawn_actor_from_class(unreal.UsdStageActor, unreal.Vector(0, 0, 0))
        actor.set_actor_label(LABEL)
    current = actor.get_editor_property("root_layer").file_path
    if os.path.normcase(os.path.abspath(current or ".")) != os.path.normcase(layer_path):
        actor.set_editor_property("root_layer", unreal.FilePath(layer_path))
    return actor


def reload_stage(layer_path):
    """Reload the opened stage from disk; the stage actor follows the change."""
    from pxr import UsdUtils

    wanted = os.path.normcase(os.path.abspath(layer_path))
    reloaded = 0
    for stage in UsdUtils.StageCache.Get().GetAllStages():
        root = stage.GetRootLayer()
        if os.path.normcase(os.path.abspath(root.realPath or "")) == wanted:
            stage.Reload()
            reloaded += 1
    return reloaded


def stop():
    state = getattr(unreal, STATE, None)
    if state:
        unreal.unregister_slate_post_tick_callback(state["handle"])
        setattr(unreal, STATE, None)
        unreal.log("FashionCraft Live Link: stopped at frame %d" % state["sequence"])


def start(folder, name="garment"):
    stop()
    folder = os.path.abspath(folder)
    layer_path = os.path.join(folder, name + ".usda")
    if not os.path.isfile(layer_path):
        raise RuntimeError("No layer at %s: turn Live Link on in FashionCraft first" % layer_path)
    stage_actor(layer_path)
    state = {"sequence": 0, "elapsed": 0.0, "handle": None}

    def tick(delta_seconds):
        # Ten looks a second are enough: FashionCraft publishes at most that often.
        state["elapsed"] += delta_seconds
        if state["elapsed"] < 0.1:
            return
        state["elapsed"] = 0.0
        manifest = read_manifest(folder, name)
        if not manifest or manifest["sequence"] == state["sequence"]:
            return
        if not layer_matches(folder, manifest):
            return  # Between the layer and its manifest: look again next time.
        if reload_stage(layer_path) == 0:
            stage_actor(layer_path)
        state["sequence"] = manifest["sequence"]

    state["handle"] = unreal.register_slate_post_tick_callback(tick)
    setattr(unreal, STATE, state)
    unreal.log("FashionCraft Live Link: following %s" % layer_path)


if __name__ == "__main__":
    arguments = sys.argv[1:]
    if arguments and arguments[0] == "stop":
        stop()
    elif arguments:
        start(*arguments[:2])
    else:
        unreal.log_warning("Usage: py fashioncraft_live_link.py <folder> [name] | stop")
