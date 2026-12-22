# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "pillow", "scipy", "numba"]
# ///
"""Makes the pictures of the 16 themes in assets/look/ (run: uv run tools/pictures.py [keys]).

  8 patterns   light and share of the second colour, computed below, dyed in the colours of the theme (assets/look/themes.json);
               "ribbons" is a 3D scene that needs Blender and ffmpeg
  4 nature     computed landscapes (tools/scenes.py)
  4 space      parts of photos by NASA, fetched from its library and kept in ~/.cache/control_8k

They are backgrounds for the evening, so all of them are made dark and calm. A file holds the square roots of the colours: that
leaves enough steps for the dark tones, and the shader squares them again. samples.jpg has a small part of each for the choice of theme.
"""
import hashlib
import json
import subprocess
import sys
import tempfile
import urllib.request
from multiprocessing import Pool
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, median_filter

import scenes

WIDTH, HEIGHT = scenes.WIDTH, scenes.HEIGHT
SIZE = HEIGHT  # the patterns are square, the middle of them is used
OUT = Path(__file__).resolve().parents[1] / "assets/look"
CACHE = Path.home() / ".cache/control_8k"
THEMES = json.loads((OUT / "themes.json").read_text())
SAMPLE = 264, 144


def blur(a, wide, **more):
    """`wide` in pixels of a pattern that has 1024."""
    return gaussian_filter(a, wide * SIZE / 1024, **more)


def stretch(a, low, high):
    lo, hi = np.percentile(a, [low, high])
    return np.clip((a - lo) / (hi - lo), 0, 1)


def noise(rng, cells):
    """Smooth noise from -1 to 1 with about `cells` waves over the picture."""
    n = gaussian_filter(rng.standard_normal((SIZE, SIZE)), SIZE / cells / 3, mode="wrap")
    return n / np.abs(n).max()


def ribbons():
    """A 3D scene of glass ribbons (tools/ribbons.py), rendered by Blender, with a little glow around the light."""
    with tempfile.TemporaryDirectory() as folder:
        png = f"{folder}/ribbons.png"
        subprocess.run(["blender", "-b", "--factory-startup", "-P", str(Path(__file__).with_name("ribbons.py")), "--", png, str(SIZE)], check=True, stdout=subprocess.DEVNULL)
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", png, "-f", "rawvideo", "-pix_fmt", "rgb48le", "-"], check=True, stdout=subprocess.PIPE).stdout
    p = np.frombuffer(raw, "<u2").reshape(SIZE, SIZE, 3).astype(np.float32) / 65535
    light = np.clip(p[..., 0] / np.percentile(p[..., 0], 99.6), 0, 1) ** 0.72
    second = p[..., 1] + blur(p[..., 1], 30)
    share = second / (p[..., 0] + blur(p[..., 0], 30) + 0.01)
    light = light + 0.45 * blur(light, 14) + 0.35 * blur(light, 70)
    return 0.95 * stretch(light, 0, 99.8), share


def turned(degrees, cx=0.5, cy=0.5):
    """Coordinates around (cx, cy), turned; the picture is 1 wide."""
    y, x = np.mgrid[0:SIZE, 0:SIZE] / SIZE
    a = np.radians(degrees)
    return (x - cx) * np.cos(a) + (y - cy) * np.sin(a), (y - cy) * np.cos(a) - (x - cx) * np.sin(a)


def bump(x, wide):
    return np.exp(-((x / wide) ** 2))


def line_noise(rng, waves, n=4096):
    """Smooth noise along a closed line, from -1 to 1."""
    a = gaussian_filter(rng.standard_normal(n), n / waves / 3, mode="wrap")
    return a / np.abs(a).max()


def louvres():
    """Bent slats of glass, light running along them."""
    rng = np.random.default_rng(3)
    light, share = np.zeros((SIZE, SIZE)), np.zeros((SIZE, SIZE))
    for (cx, cy, many, start, end, sweep, power) in ((-0.55, 1.25, 21, 0.62, 1.62, -0.72, 1.0), (1.75, -0.35, 15, 0.86, 1.9, 2.55, 0.62)):
        x, y = turned(0, cx, cy)
        r, a = np.hypot(x, y), np.arctan2(y, x)
        k = many * np.log(r / start) / np.log(end / start)
        inside = 1 / (1 + np.exp(-(k + 0.1) * 6)) / (1 + np.exp((k - many) * 1.2))
        f = k % 1.0
        slat = 0.75 * f ** 2.2 * np.clip((1 - f) * 14, 0, 1) + 0.9 * bump(f - 0.90, 0.045)
        run = 0.10 + bump(a - sweep - 0.012 * np.floor(k), 0.20) + 0.5 * bump(a - sweep - 0.42 + 0.02 * np.floor(k), 0.10)
        shade = 0.75 + 0.25 * line_noise(rng, 9, 256)[np.clip(np.floor(k), 0, 255).astype(int)]
        part = power * inside * slat * run * shade
        light += part
        share += part * np.clip(0.25 + 1.0 * bump(f - 0.90, 0.10) * run, 0, 1)
    glow = blur(light, 26)
    light = blur(light, 0.8) + 0.9 * glow
    return 0.95 * stretch(light, 0.5, 99.8) ** 0.85, blur(share, 2) / (blur(light, 2) + 0.05)


def strings():
    """Two nets of fine threads that swing in space."""
    light, share = np.zeros((SIZE, SIZE)), np.zeros((SIZE, SIZE))
    for (angle, move, many, high, waves, phase, slip, spread, tone) in (
            (-34, 0.02, 46, 0.23, 0.85, 0.10, 0.0125, 0.0016, 0.15), (-22, 0.16, 34, 0.17, 1.15, 0.62, -0.0150, 0.0026, 0.95)):
        u, v = turned(angle, 0.5, 0.5 + move)
        for i in range(many):
            t = i / (many - 1)
            swing = high * (0.35 + 0.65 * t) * np.sin(2 * np.pi * (waves * u + phase + slip * i)) + spread * (i - many / 2) * (1 + 2.2 * u)
            slope = 2 * np.pi * waves * high * (0.35 + 0.65 * t) * np.cos(2 * np.pi * (waves * u + phase + slip * i))
            near = 0.5 + 0.5 * np.cos(2 * np.pi * (waves * u + phase + slip * i) - 0.9)
            far = np.abs(v - swing) / np.sqrt(1 + slope ** 2)
            part = (0.18 + 0.82 * near ** 2) * bump(far, 0.0011 + 0.0007 * near) * (0.35 + 0.65 * bump(t - 0.85, 0.35))
            light += part
            share += part * tone
    glow = blur(light, 7) * 0.55 + blur(light, 34) * 1.3
    tone = blur(share, 6) / (blur(light, 6) + 0.01)
    return 0.92 * stretch(0.55 * np.minimum(light, 1.6) + glow, 0.5, 99.8) ** 0.9, tone


def rays():
    """Light that breaks out behind a dark disc."""
    rng = np.random.default_rng(8)
    x, y = turned(0, 0.60, 0.33)
    r, a = np.hypot(x, y * 1.12), (np.arctan2(y, x) / (2 * np.pi)) % 1.0
    at = lambda n, shift=0.0: np.interp((a + shift) % 1.0, np.linspace(0, 1, n.size), n)
    broad, fine, thin = line_noise(rng, 9), line_noise(rng, 70), line_noise(rng, 260)
    edge = 0.105
    beam = np.clip(0.42 + 0.75 * at(broad) + 0.40 * at(fine, 0.02 * r) + 0.16 * at(thin), 0, None) ** 1.35
    out = np.clip(r - edge, 0, None)
    light = beam * np.exp(-out * (3.1 - 1.2 * at(broad))) * np.clip(out * 26, 0, 1) + 0.75 * np.exp(-out * 17) * (r > edge)
    light = blur(light, 1.1) + 0.35 * blur(light, 30)
    return 0.93 * stretch(light, 0.5, 99.8) ** 0.95, np.clip(np.exp(-out * 5.0) + 0.35 * at(fine), 0, 1)


def trails():
    """Lights that passed by, drawn long, some out of focus."""
    rng = np.random.default_rng(17)
    u, v = turned(-27)
    light, share = np.zeros((SIZE, SIZE)), np.zeros((SIZE, SIZE))
    for i in range(64):
        lane = rng.choice([-0.46, -0.20, 0.05, 0.33, 0.56]) + rng.normal(0, 0.045)
        wide = 0.0015 * 10 ** rng.uniform(0, 1.45)
        middle, long = rng.uniform(-0.6, 0.6), rng.uniform(0.18, 0.75)
        bend = lane + 0.10 * (u - 0.1) ** 2 * np.sign(lane) + 0.012 * np.sin(2 * np.pi * (0.8 * u + lane * 3))
        part = bump(v - bend, wide) * np.exp(-np.abs((u - middle) / long) ** 3) * rng.uniform(0.25, 1.0) * min(1.0, 0.007 / wide) ** 0.45
        light += part
        share += part * (rng.uniform() < 0.4)
    tone = blur(share, 5) / (blur(light, 5) + 0.02)
    light = blur(np.minimum(light, 1.7), 0.8) + 0.8 * blur(light, 16) + 0.9 * blur(light, 55)
    return 0.93 * stretch(light, 0.5, 99.8) ** 0.95, tone


def rings():
    """Turned glass: round ridges with light from two sides."""
    rng = np.random.default_rng(29)
    x, y = turned(0, 0.63, 0.36)
    y = y * 1.10 + 0.10 * x
    r, a = np.hypot(x, y), np.arctan2(y, x)
    ridge = 8.5 * r ** 0.82
    f = ridge % 1.0
    tilt = np.cos(2 * np.pi * f)
    grooves = 0.88 + 0.12 * np.interp(r, np.linspace(0, 1.4, 4096), line_noise(rng, 420))
    key, back = np.clip(np.cos(a + 2.15 + 0.22 * np.floor(ridge)), 0, 1), np.clip(np.cos(a - 0.75 + 0.16 * np.floor(ridge)), 0, 1)
    light = (key ** 7 * np.clip(tilt, 0, 1) ** 2 + 0.6 * back ** 11 * np.clip(-tilt, 0, 1) ** 2 + 0.05 + 0.12 * key ** 2) * grooves
    light += 0.55 * bump(f - 0.985, 0.02) * (0.12 + key ** 3 + 0.5 * back ** 4)
    light *= np.exp(-1.25 * r) * np.clip(r * 9, 0, 1) ** 1.5
    light = blur(light, 0.9) + 0.5 * blur(light, 24)
    return 0.92 * stretch(light, 0.5, 99.8) ** 0.8, np.clip(back ** 3 + 0.35 * bump(f - 0.985, 0.08), 0, 1)


def silk():
    rng = np.random.default_rng(12)
    y, x = np.mgrid[0:SIZE, 0:SIZE] / SIZE
    bend, drift = noise(rng, 1.6), noise(rng, 2.6)
    along = 1.5 * x + 1.15 * y + 0.62 * bend + 0.16 * drift
    fold = lambda f, p, k: np.exp(k * (np.sin(2 * np.pi * (along * f + p)) - 1))  # round valleys, narrower crests
    height = fold(1.0, 0.0, 1.1) + 0.42 * fold(2.3, 0.35 * drift, 0.9) + 0.10 * fold(5.1, 0.5 * bend, 0.6)
    height = blur(height, 5)
    gy, gx = np.gradient(height, 1 / SIZE)
    n = np.stack([-gx, -gy, np.full_like(gx, 7.5)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    sun = np.array([-0.42, -0.50, 0.757])
    half = sun + np.array([0, 0, 1.0])
    diffuse = np.clip(0.28 + 0.72 * (n @ sun), 0, 1)
    shine = np.clip(n @ (half / np.linalg.norm(half)), 0, 1)
    light = 0.62 * diffuse ** 2.2 + 0.30 * shine ** 40 + 0.10 * height
    return 0.95 * stretch(light, 0.5, 99.9) ** 1.25, 0.10 + 0.90 * stretch(shine ** 22, 2, 99.5)


def dyed(theme):
    """A pattern in the colours of its theme: from the dark ground over the main colour, or the second one, to the light."""
    light, share = (np.clip(a, 0, 1)[:, (SIZE - WIDTH) // 2:(SIZE + WIDTH) // 2, None] for a in globals()[theme["pattern"]]())
    deep, main, glint = (np.array([int(theme[c][i:i + 2], 16) / 255 for i in (0, 2, 4)]) for c in ("deep", "main", "glint"))
    hue = main * (1 - share) + glint * share
    body = light * (1.25 - 0.25 * light)
    return deep * (1 - body) + hue * 0.53 * body + hue * 0.13 * light ** 4


# Photo, its SHA-256, middle of the part and its width in pixels, how far it is turned, how much of the small stars stays (1: all).
PHOTOS = {
    # Artemis II, 2026-04-06: the earth sets behind the moon. NASA
    "earth": ("art002e009288", "1a172c85a5b7172cfffb7e3811056f22086b7dcfef56c369d5e6a66fb8a363ba", 2560, 1255, 2100, 0, 1),
    # Artemis II, 2026-04-07: the Milky Way. NASA
    "milky_way": ("art002e012588", "69c891ebba4ab5e74287a05ba28673e0ff0ecee67b27789e8a9253904819ac10", 3900, 2752, 2050, 24, 0.55),
    # Spitzer: dust and stars beside M17. NASA/JPL-Caltech/Univ. of Wisconsin
    "nebula": ("PIA12071", "77389de2808c9da333603735aa59c35895abc91d4c81d882760bda0cd0e51b03", 500, 1088, 970, 0, 0.06),
    # Another part of it, in the colours of the theme instead of its own
    "gold_nebula": ("PIA12071", "77389de2808c9da333603735aa59c35895abc91d4c81d882760bda0cd0e51b03", 1400, 1100, 970, 0, 0.06),
}


def photo(name, digest, x, y, width, turn, keep):
    path = CACHE / f"{name}.jpg"
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(f"https://images-assets.nasa.gov/image/{name}/{name}~orig.jpg") as r:
            path.write_bytes(r.read())
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise SystemExit(f"{path} is not the picture that was chosen")
    a, s = np.radians(turn), width / WIDTH / 2  # twice as fine, so that small stars do not break up
    c, d, w, h = np.cos(a) * s, np.sin(a) * s, 2 * WIDTH, 2 * HEIGHT
    whole = Image.open(path).convert("RGB")
    part = whole.transform((w, h), Image.AFFINE, (c, -d, x - c * w / 2 + d * h / 2, d, c, y - d * w / 2 - c * h / 2), Image.BICUBIC,
                           fillcolor=tuple(np.median(np.asarray(whole)[:60], (0, 1)).astype(int).tolist()))
    v = np.asarray(part.resize((WIDTH, HEIGHT), Image.BOX), np.float64) / 255
    linear = np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)
    if keep == 1:
        return linear
    # The gas without its stars, and of those the large ones: a background must not flicker.
    gas = gaussian_filter(np.stack([median_filter(linear[..., i], 25) for i in range(3)], -1), (3, 3, 0))
    points = np.clip(linear - gas, 0, None)
    large = gaussian_filter(points.max(-1), 2.5)
    large = np.clip(gaussian_filter((large > np.percentile(large, 99.6)).astype(float), 4) * 3, 0, 1)[..., None]
    return gas + points * (keep + (1 - keep) * large)


def gilded(linear, theme):
    """The same light in other colours: dark parts in the second colour of the theme, bright ones in its main colour."""
    level = linear @ [0.2126, 0.7152, 0.0722]
    share = stretch(np.log(gaussian_filter(level, 45) + 0.004), 10, 97)[..., None]
    main, glint = (np.array([int(theme[c][i:i + 2], 16) / 255 for i in (0, 2, 4)]) ** 2.2 for c in ("main", "glint"))
    ink = glint * (1 - share) + (0.75 * main + 0.25 * main.mean()) * share
    return level[..., None] * ink / (ink @ [0.2126, 0.7152, 0.0722])[..., None]


def calm(linear, mean):
    """As dark as the patterns, with soft lights."""
    level = lambda a: a @ [0.2126, 0.7152, 0.0722]
    soft = lambda k: linear * k / (1 + level(linear)[..., None] * k / 0.42)
    low, high = 1e-3, 1e3
    for _ in range(40):
        k = (low * high) ** 0.5
        l = level(soft(k))
        if l.mean() > mean or np.percentile(l, 95) > 3.4 * mean + 0.02 or np.percentile(l, 99.5) > 0.30:
            high = k
        else:
            low = k
    c = np.clip(soft(low), 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def make(theme):
    key = theme["key"]
    if "pattern" in theme:
        picture = dyed(theme)
    else:
        scene = photo(*PHOTOS[key]) if key in PHOTOS else getattr(scenes, key)()
        scene = gilded(scene, theme) if key == "gold_nebula" else scene
        picture = calm(scene, {"nebula": 0.014, "gold_nebula": 0.014, "milky_way": 0.020}.get(key, 0.033))
    grain = np.random.default_rng(1).uniform(-0.5, 0.5, picture.shape[:2] + (1,))
    data = np.clip(np.sqrt(np.clip(picture, 0, 1)) * 255 + 0.5 + grain * 0.6, 0, 255).astype(np.uint8)
    path = OUT / f"{key}.jpg"
    Image.fromarray(data).save(path, quality=82, optimize=True)
    return f"{key}: {path.stat().st_size // 1024} KB, mean {picture.mean():.3f}"


def samples():
    """What stands out in each picture, in the order of the themes."""
    w, h = SAMPLE
    middle = {"dunes": 0.36, "meadow": 0.38, "mountains": 0.40, "sea": 0.36, "earth": 0.62, "gold_nebula": 0.56, "onyx": 0.40, "ember": 0.36}
    sheet = Image.new("RGB", (4 * w, len(THEMES) // 4 * h))
    for i, theme in enumerate(THEMES):
        whole = Image.open(OUT / f"{theme['key']}.jpg")
        high = WIDTH * h // w
        top = int(middle.get(theme["key"], 0.5) * HEIGHT - high / 2)
        sheet.paste(whole.crop((0, top, WIDTH, top + high)).resize(SAMPLE, Image.LANCZOS), (i % 4 * w, i // 4 * h))
    sheet.save(OUT / "samples.jpg", quality=88, subsampling=0, optimize=True)


if __name__ == "__main__":
    chosen = [t for t in THEMES if len(sys.argv) < 2 or t["key"] in sys.argv[1:]]
    with Pool(6) as pool:
        for line in pool.imap_unordered(make, chosen):
            print(line, flush=True)
    samples()
