"""Renders the glass ribbons, a 3D scene of our own (run: blender -b -P tools/ribbons.py -- OUT.png [size] [samples]).

Red is the light, green the share of the theme's second colour; tools/pictures.py makes the pattern from it.
"""
import math
import sys

import bpy

out, size, samples = (sys.argv[sys.argv.index("--") + 1:] + ["1024", "128"][len(sys.argv[sys.argv.index("--") + 1:]) - 1:])[:3]
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def material(name, share, strength):
    """A thin glass film: seen at a slant it catches light, seen from the front it is nearly clear."""
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    n, link = m.node_tree.nodes, m.node_tree.links.new
    n.clear()
    slant = n.new("ShaderNodeLayerWeight")
    slant.inputs["Blend"].default_value = 0.42
    curve = n.new("ShaderNodeMath")
    curve.operation = "POWER"
    curve.inputs[1].default_value = 1.7
    link(slant.outputs["Facing"], curve.inputs[0])
    uv = n.new("ShaderNodeUVMap")
    split = n.new("ShaderNodeSeparateXYZ")
    link(uv.outputs[0], split.inputs[0])
    # The two edges of a ribbon are cut glass and shine.
    edge = n.new("ShaderNodeValToRGB")
    r = edge.color_ramp
    r.interpolation = "EASE"
    r.elements[0].position, r.elements[0].color = 0.0, (1, 1, 1, 1)
    r.elements[1].position, r.elements[1].color = 1.0, (1, 1, 1, 1)
    for at, v in ((0.012, 0.75), (0.035, 0.16), (0.30, 0.0), (0.70, 0.02), (0.965, 0.22), (0.988, 0.85)):
        r.elements.new(at).color = (v, v, v, 1)
    link(split.outputs["Y"], edge.inputs[0])
    grain = n.new("ShaderNodeTexNoise")
    grain.inputs["Scale"].default_value = 3.0
    grain.inputs["Detail"].default_value = 3.0
    stretch = n.new("ShaderNodeMapping")
    stretch.inputs["Scale"].default_value = (2.2, 7.0, 1.0)
    link(uv.outputs[0], stretch.inputs[0])
    link(stretch.outputs[0], grain.inputs["Vector"])
    body = n.new("ShaderNodeMath")
    body.operation = "MULTIPLY"
    link(curve.outputs[0], body.inputs[0])
    link(grain.outputs[0], body.inputs[1])
    total = n.new("ShaderNodeMath")
    total.operation = "ADD"
    link(body.outputs[0], total.inputs[0])
    link(edge.outputs[0], total.inputs[1])
    level = n.new("ShaderNodeMath")
    level.operation = "MULTIPLY"
    level.inputs[1].default_value = strength
    link(total.outputs[0], level.inputs[0])
    glow = n.new("ShaderNodeEmission")
    glow.inputs["Color"].default_value = (1.0, share, 0.0, 1)
    link(level.outputs[0], glow.inputs["Strength"])
    gloss = n.new("ShaderNodeBsdfGlossy")
    gloss.inputs["Color"].default_value = (1.0, share, 0.0, 1)
    gloss.inputs["Roughness"].default_value = 0.28
    clear = n.new("ShaderNodeBsdfTransparent")
    clear.inputs["Color"].default_value = (0.72, 0.72, 0.72, 1)
    film = n.new("ShaderNodeMixShader")
    film.inputs[0].default_value = 0.30
    link(clear.outputs[0], film.inputs[1])
    link(gloss.outputs[0], film.inputs[2])
    both = n.new("ShaderNodeAddShader")
    link(film.outputs[0], both.inputs[0])
    link(glow.outputs[0], both.inputs[1])
    link(both.outputs[0], n.new("ShaderNodeOutputMaterial").inputs[0])
    return m


def ribbon(name, middle, across, mat, steps=520, lanes=48):
    """A band around the line `middle(t)`; `across(t)` is half its width as a vector."""
    verts, faces, uvs = [], [], []
    for i in range(steps + 1):
        t = i / steps
        m, a = middle(t), across(t)
        for k in range(lanes + 1):
            s = 2 * k / lanes - 1
            verts.append([m[j] + s * a[j] for j in range(3)])
            uvs.append((t, k / lanes))
    for i in range(steps):
        for k in range(lanes):
            q = i * (lanes + 1) + k
            faces.append((q, q + 1, q + lanes + 2, q + lanes + 1))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], faces)
    layer = mesh.uv_layers.new()
    for loop in mesh.loops:
        layer.data[loop.index].uv = uvs[loop.vertex_index]
    for p in mesh.polygons:
        p.use_smooth = True
    mesh.materials.append(mat)
    scene.collection.objects.link(bpy.data.objects.new(name, mesh))


def wave(x0, y0, x1, y1, rise, turns, phase, width, twist, tilt, depth):
    """A long band from (x0, y0) to (x1, y1) that swings `rise` up and down and turns around itself."""
    def middle(t):
        s = math.sin(2 * math.pi * (turns * t + phase))
        return (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t + rise * s, depth + 0.45 * math.cos(2 * math.pi * (turns * 0.8 * t + phase)))

    def across(t):
        a = tilt + twist * math.sin(math.pi * (1.3 * t + phase))
        w = width * (0.55 + 0.45 * math.sin(math.pi * t) ** 0.7)
        return (0.35 * w * math.sin(a), w * math.cos(a), w * math.sin(a))
    return middle, across


main, second, faint = material("main", 0.10, 0.85), material("second", 0.90, 0.75), material("faint", 0.45, 0.30)
# x and y from -1 to 1 fill the picture; z points to the viewer.
ribbon("a", *wave(-1.4, -0.95, 1.4, 0.95, 0.30, 0.90, 0.02, 0.36, 1.5, 0.5, 0.20), main)
ribbon("b", *wave(-1.4, 0.55, 1.4, -0.50, 0.34, 0.85, 0.52, 0.32, -1.7, 1.0, -0.10), second)
ribbon("c", *wave(-1.4, -0.10, 1.4, 1.15, 0.26, 1.05, 0.30, 0.26, 1.3, 0.2, -0.45), main)
ribbon("d", *wave(-1.4, -1.20, 1.4, -0.35, 0.24, 1.10, 0.75, 0.28, 1.6, 0.8, 0.05), second)
ribbon("e", *wave(-1.4, 0.35, 1.4, 1.35, 0.18, 0.85, 0.10, 0.30, -1.2, 0.9, -0.70), faint)
ribbon("f", *wave(-1.4, -1.55, 1.4, -0.75, 0.20, 0.90, 0.40, 0.30, 1.1, 0.7, -0.60), faint)

for where, power, wide in (((-2.2, 2.4, 3.0), 16, 3.0), ((2.6, -1.0, 2.2), 9, 2.0), ((0.3, 2.0, -2.0), 12, 1.5)):
    lamp = bpy.data.lights.new("lamp", "AREA")
    lamp.energy, lamp.size = power, wide
    o = bpy.data.objects.new("lamp", lamp)
    o.location = where
    scene.collection.objects.link(o)
    o.rotation_euler = (-o.location).to_track_quat("-Z", "Y").to_euler()

cam = bpy.data.cameras.new("cam")
cam.type, cam.ortho_scale = "ORTHO", 2.0
eye = bpy.data.objects.new("cam", cam)
eye.location = (0, 0, 6)
scene.collection.objects.link(eye)
scene.camera = eye
world = bpy.data.worlds.new("w")
scene.world = world
world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (0, 0, 0, 1)

scene.render.engine = "CYCLES"
scene.cycles.samples = int(samples)
cards = bpy.context.preferences.addons["cycles"].preferences
for kind in ("OPTIX", "CUDA", "HIP", "ONEAPI", "METAL"):  # a graphics card if there is one
    try:
        cards.compute_device_type = kind
    except TypeError:
        continue
    cards.get_devices()
    if any(d.type == kind for d in cards.devices):
        for d in cards.devices:
            d.use = d.type == kind
        scene.cycles.device = "GPU"
        break
scene.cycles.use_denoising = True
scene.cycles.transparent_max_bounces = 32
scene.render.resolution_x = scene.render.resolution_y = int(size)
scene.view_settings.view_transform = "Raw"
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_depth = "16"
scene.render.filepath = out
bpy.ops.render.render(write_still=True)
