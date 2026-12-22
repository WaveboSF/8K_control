"""The scenes of nature for tools/pictures.py: landscapes seen through a small ray marcher, and grass leaf by leaf. Everything comes from
the noise below, no photo goes in. Each function returns linear light, HEIGHT x WIDTH x 3.
"""
import numpy as np
from numba import njit, prange
from scipy.ndimage import gaussian_filter, map_coordinates, zoom

WIDTH, HEIGHT = 1080, 2400


@njit(fastmath=True, inline="always")
def corner(ix, iy, iz, x, y, z, seed):
    h = (ix * 374761393 + iy * 668265263 + iz * 2147483647 + seed * 1274126177) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    h = (h ^ (h >> 16)) & 15
    u = x if h < 8 else y
    v = y if h < 4 else (x if h == 12 or h == 14 else z)
    return (u if h & 1 == 0 else -u) + (v if h & 2 == 0 else -v)


@njit(fastmath=True)
def noise(x, y, z, seed):
    """Perlin's noise, about -1 to 1."""
    ix, iy, iz = int(np.floor(x)), int(np.floor(y)), int(np.floor(z))
    x, y, z = x - ix, y - iy, z - iz
    u, v, w = x * x * x * (x * (x * 6 - 15) + 10), y * y * y * (y * (y * 6 - 15) + 10), z * z * z * (z * (z * 6 - 15) + 10)
    total = 0.0
    for k in range(8):
        a, b, c = k & 1, (k >> 1) & 1, k >> 2
        weight = (u if a else 1 - u) * (v if b else 1 - v) * (w if c else 1 - w)
        total += weight * corner(ix + a, iy + b, iz + c, x - a, y - b, z - c, seed)
    return total


@njit(fastmath=True)
def fbm(x, y, z, seed, octaves, gain=0.5):
    total, power = 0.0, 1.0
    for i in range(octaves):
        total += power * noise(x, y, z, seed + i)
        x, y, z, power = x * 2.03 + 11.3, y * 2.03 + 5.7, z * 2.03 + 3.1, power * gain
    return total


@njit(parallel=True, fastmath=True)
def field(xs, ys, z, seed, octaves, gain=0.5):
    """fbm over the points xs, ys (two pictures)."""
    out = np.empty(xs.shape, np.float32)
    for j in prange(xs.shape[0]):
        for i in range(xs.shape[1]):
            out[j, i] = fbm(xs[j, i], ys[j, i], z, seed, octaves, gain)
    return out


def places(width=WIDTH, height=HEIGHT):
    """x from 0 to 1, y downwards in the same measure."""
    y, x = np.mgrid[0:height, 0:width].astype(np.float64) / width
    return x, y


def step(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def mix(a, b, t):
    t = np.asarray(t)[..., None]
    return np.asarray(a) * (1 - t) + np.asarray(b) * t


# ---------------------------------------------------------------- landscapes

@njit(fastmath=True)
def look_up(g, x, y, wrap):
    ny, nx = g.shape
    ix, iy = int(np.floor(x)), int(np.floor(y))
    fx, fy = x - ix, y - iy
    if wrap:
        x0, x1, y0, y1 = ix % nx, (ix + 1) % nx, iy % ny, (iy + 1) % ny
    else:
        x0, x1 = min(max(ix, 0), nx - 1), min(max(ix + 1, 0), nx - 1)
        y0, y1 = min(max(iy, 0), ny - 1), min(max(iy + 1, 0), ny - 1)
    return (g[y0, x0] * (1 - fx) + g[y0, x1] * fx) * (1 - fy) + (g[y1, x0] * (1 - fx) + g[y1, x1] * fx) * fy


@njit(fastmath=True)
def ground(g, d, size, tile, near, x, y, fine):
    """The height at x, y: the big map `g` (x from -size/2, y from 0) and the small one `d`, repeated every `tile`."""
    h = look_up(g, (x / size + 0.5) * g.shape[1], y / size * g.shape[0], False)
    if fine > 0:
        h += near * fine * look_up(d, x / tile * d.shape[1], y / tile * d.shape[0], True)
    return h


@njit(parallel=True, fastmath=True)
def march(g, d, size, tile, near, eye, lens, horizon, sun, soft, over):
    """Looks along +y. Returns for every point: place, slope and light of the sun; distance -1 is sky."""
    rows, cols = HEIGHT * over, WIDTH * over
    out = np.zeros((rows, cols, 7), np.float32)
    top = g.max() + near
    cell = size / g.shape[0]
    pixel = lens / cols
    for j in prange(rows):
        for i in range(cols):
            dx, dz = ((i + 0.5) / cols - 0.5) * lens, (horizon * rows - j - 0.5) * pixel
            t, before, hit = 0.05, 0.0, False
            for _ in range(900):
                z = eye[2] + t * dz
                if z > top and dz >= 0 or t > size:
                    break
                gap = z - ground(g, d, size, tile, near, eye[0] + t * dx, eye[1] + t, 1.0)
                if gap < 0:
                    hit = True
                    break
                before = t
                t += max(gap * 0.45, pixel * t * 0.7, 0.004)
            if not hit:
                out[j, i, 0] = -1
                continue
            a, b = before, t
            for _ in range(12):
                m = 0.5 * (a + b)
                if eye[2] + m * dz < ground(g, d, size, tile, near, eye[0] + m * dx, eye[1] + m, 1.0):
                    b = m
                else:
                    a = m
            x, y, z = eye[0] + b * dx, eye[1] + b, eye[2] + b * dz
            e = pixel * b * 1.2
            wide = max(e, cell * 1.1)
            sx = (ground(g, d, size, tile, 0.0, x + wide, y, 0.0) - ground(g, d, size, tile, 0.0, x - wide, y, 0.0)) / (2 * wide)
            sy = (ground(g, d, size, tile, 0.0, x, y + wide, 0.0) - ground(g, d, size, tile, 0.0, x, y - wide, 0.0)) / (2 * wide)
            e = max(e, tile / d.shape[0])
            k = d.shape[1] / tile
            sx += near * (look_up(d, (x + e) * k, y * k, True) - look_up(d, (x - e) * k, y * k, True)) / (2 * e)
            sy += near * (look_up(d, x * k, (y + e) * k, True) - look_up(d, x * k, (y - e) * k, True)) / (2 * e)
            light, s = 1.0, max(cell * 0.6, e)
            flat = np.sqrt(sun[0] ** 2 + sun[1] ** 2)
            for _ in range(260):
                zz = z + s * sun[2] / flat
                if zz > top or light <= 0:
                    break
                gap = zz - ground(g, d, size, tile, near, x + s * sun[0] / flat, y + s * sun[1] / flat, 1.0)
                light = min(light, 0.5 + soft * gap / s)
                s += max(gap * 0.5, cell * 0.5)
            out[j, i, 0], out[j, i, 1], out[j, i, 2], out[j, i, 3] = b, x, y, z
            out[j, i, 4], out[j, i, 5], out[j, i, 6] = sx, sy, min(max(light, 0.0), 1.0)
    return out


def scene(g, size, eye, horizon, sun, lens=0.62, detail=None, tile=8.0, near=0.0, soft=12.0, over=2):
    sun = np.array(sun, float)
    sun /= np.linalg.norm(sun)
    d = np.zeros((2, 2), np.float32) if detail is None else detail.astype(np.float32)
    m = march(g.astype(np.float32), d, float(size), float(tile), float(near), np.array(eye, float), lens, horizon, sun, soft, over)
    n = np.stack([-m[..., 4], -m[..., 5], np.ones_like(m[..., 0])], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    y, x = np.mgrid[0:HEIGHT * over, 0:WIDTH * over].astype(np.float32)
    ray = np.stack([((x + 0.5) / (WIDTH * over) - 0.5) * lens, np.ones_like(x), (horizon * HEIGHT * over - y) * lens / (WIDTH * over)], -1)
    ray /= np.linalg.norm(ray, axis=-1, keepdims=True)
    return m, n, ray, sun


def small(a, over=2):
    """Brings a picture down from its finer raster."""
    h, w = a.shape[0] // over, a.shape[1] // over
    return a[:h * over, :w * over].reshape(h, over, w, over, -1).mean((1, 3))


def grid(n, size):
    y, x = np.mgrid[0:n, 0:n].astype(np.float64) * size / n
    return x - size / 2, y


def loop(n, cells, seed, octaves=5, gain=0.5):
    """Noise that repeats without a seam, for the small maps."""
    rng = np.random.default_rng(seed)
    f = np.fft.fftfreq(n) * n
    r = np.hypot(*np.meshgrid(f, f))
    power = np.where(r > 0, (cells ** 2 + r ** 2) ** (-(1 + np.log2(1 / gain)) / 2), 0) * (r < cells * 2 ** octaves)
    a = np.fft.ifft2(np.fft.fft2(rng.standard_normal((n, n))) * power).real
    return a / np.abs(a).max()


def stars(rng, many, faint=0.02, share=None, bright=6):
    """Points of light, few of them bright; `share` (HEIGHT x WIDTH) says where there are more."""
    out = np.zeros((HEIGHT, WIDTH, 3))
    if share is None:
        j, i = rng.integers(0, HEIGHT, many), rng.integers(0, WIDTH, many)
    else:
        c = np.cumsum(share.ravel())
        at = np.searchsorted(c, rng.uniform(0, c[-1], many)).clip(0, share.size - 1)
        j, i = at // WIDTH, at % WIDTH
    level = faint * rng.uniform(0.02, 1, many) ** -0.75
    warm = rng.uniform(0, 1, many)[:, None]
    tint = np.where(warm < 0.6, [0.80, 0.90, 1.12], np.where(warm < 0.85, [1.0, 0.97, 0.9], [1.15, 0.86, 0.62]))
    np.add.at(out, (j, i), np.minimum(level, 1.6)[:, None] * tint)
    soft = gaussian_filter(out, (0.8, 0.8, 0)) * 4.0
    big = np.zeros_like(out)
    for _ in range(bright):
        y, x = rng.integers(0, HEIGHT), rng.integers(0, WIDTH)
        big[y, x] = np.array([0.85, 0.94, 1.1]) if rng.uniform() < 0.7 else np.array([1.1, 0.88, 0.66])
    glow = gaussian_filter(big, (1.5, 1.5, 0)) * 14 + gaussian_filter(big, (6, 6, 0)) * 9
    return soft + glow


def dunes():
    """Crests of sand in the last light."""
    n, size = 3072, 300.0
    x, y = grid(n, size)
    warp = field(x / 85, y / 120, 0.3, 11, 3)
    out = np.zeros((n, n))
    for long, high, turn, seed, bend in ((74.0, 15.5, 0.46, 3, 1.05), (31.0, 1.6, 0.75, 7, 0.55)):
        p = (x * np.cos(turn) + y * np.sin(turn)) / long + bend * warp + 0.12 * field(x / 40, y / 40, seed, 20, 2) + 0.10
        f = p % 1.0
        shape = np.where(f < 0.70, (f / 0.70) ** 1.55, 1 - ((f - 0.70) / 0.30) ** 0.92)
        out += high * (0.60 + 0.42 * field(x / 95, y / 95, seed + 0.5, 30, 2)) * shape
    out = gaussian_filter(out, 1.6)
    a, b = np.meshgrid(np.arange(1024) / 1024, np.arange(1024) / 1024)
    ripple = np.sin(2 * np.pi * (30 * a + 4 * b + 1.3 * loop(1024, 3, 5, 3)))
    ripple = 0.5 * ripple + 0.25 * np.sin(2 * ripple) + 0.10 * loop(1024, 60, 6, 3)
    m, nrm, ray, sun = scene(out, size, (4.0, 6.0, 25.0), 0.335, (-0.80, 0.46, 0.20), 0.74, ripple, 9.0, 0.0065, soft=9)
    lit = np.clip(nrm @ sun, 0, 1) * m[..., 6]
    sky = 0.5 + 0.5 * nrm[..., 2]
    away = np.clip(-(nrm @ np.array([0.75, 0.2, 0.0])), 0, 1)
    sand = lit[..., None] * np.array([2.60, 1.12, 0.40]) + sky[..., None] * np.array([0.030, 0.032, 0.078]) + away[..., None] * np.array([0.050, 0.020, 0.014])
    glance = np.clip(1 - np.abs((nrm * ray).sum(-1)), 0, 1) ** 4 * m[..., 6]
    sand += glance[..., None] * np.array([0.30, 0.15, 0.09])
    far = 1 - np.exp(-np.clip(m[..., 0], 0, None) / 330)
    up = np.clip(ray[..., 2], 0, None)
    west = np.exp(-((ray[..., 0] + 0.42) / 0.36) ** 2)
    air = mix([0.34, 0.165, 0.13], [0.055, 0.075, 0.175], step(0.0, 0.26, up)) + west[..., None] * np.exp(-up / 0.10)[..., None] * np.array([0.50, 0.20, 0.07])
    air = mix(air, [0.022, 0.034, 0.090], step(0.16, 0.52, up))
    haze = np.array([0.30, 0.155, 0.135]) + west[..., None] * np.array([0.25, 0.10, 0.04])
    out = np.where((m[..., 0] < 0)[..., None], air, sand * (1 - far[..., None]) + haze * far[..., None])
    s = stars(np.random.default_rng(4), 420, 0.012, bright=0) * step(0.55, 0.15, places()[1] / (HEIGHT / WIDTH) / 0.335)[..., None]
    return small(out) + s * 0.6


@njit(parallel=True, fastmath=True)
def alps(xs, ys, seed, octaves):
    """Sharp ridges that branch; the valleys between them stay smooth."""
    out = np.empty(xs.shape)
    for j in prange(xs.shape[0]):
        for i in range(xs.shape[1]):
            x, y, total, power, weight = xs[j, i], ys[j, i], 0.0, 1.0, 1.0
            for k in range(octaves):
                a = 1 - abs(noise(x, y, 0.37 * k + 0.5, seed + k)) * 1.35
                a = a * a * weight
                weight = min(max(a * 1.9, 0.0), 1.0)
                total += a * power
                x, y, power = 1.62 * x - 1.18 * y + 7.3, 1.18 * x + 1.62 * y + 2.9, power * 0.5
            out[j, i] = total
    return out


@njit(fastmath=True)
def crumble(h, steepest, rounds):
    """Rock that stands too steep breaks off and lies down below (heights and distances in cells)."""
    n = h.shape[0]
    for r in range(rounds):
        for j in range(1, n - 1):
            for i in range(1, n - 1):
                low, a, b = 0.0, 0, 0
                for v in range(-1, 2):
                    for u in range(-1, 2):
                        d = (h[j, i] - h[j + v, i + u]) / (1.4142 if u and v else 1.0)
                        if d > low:
                            low, a, b = d, u, v
                limit = steepest * (0.75 + 0.5 * ((i * 7919 + j * 104729) % 97) / 97)
                if low > limit:
                    move = 0.35 * (low - limit)
                    h[j, i] -= move
                    h[j + b, i + a] += move
    return h


@njit(fastmath=True)
def rain(h, drops, seed):
    """Lets drops of water run down the ground `h` (height in cells) and carry it away."""
    np.random.seed(seed)
    n = h.shape[0]
    for _ in range(drops):
        x, y = np.random.uniform(2, n - 3), np.random.uniform(2, n - 3)
        dx = dy = load = 0.0
        speed, water = 1.0, 1.0
        for _ in range(70):
            i, j = int(x), int(y)
            u, v = x - i, y - j
            a, b, c, d = h[j, i], h[j, i + 1], h[j + 1, i], h[j + 1, i + 1]
            gx, gy = (b - a) * (1 - v) + (d - c) * v, (c - a) * (1 - u) + (d - b) * u
            here = a * (1 - u) * (1 - v) + b * u * (1 - v) + c * (1 - u) * v + d * u * v
            dx, dy = dx * 0.08 - gx * 0.92, dy * 0.08 - gy * 0.92
            size = np.sqrt(dx * dx + dy * dy)
            if size < 1e-9:
                break
            dx, dy = dx / size, dy / size
            x, y = x + dx, y + dy
            if not (2 <= x < n - 3 and 2 <= y < n - 3):
                break
            k, l = int(x), int(y)
            p, q = x - k, y - l
            fall = h[l, k] * (1 - p) * (1 - q) + h[l, k + 1] * p * (1 - q) + h[l + 1, k] * (1 - p) * q + h[l + 1, k + 1] * p * q - here
            room = max(-fall, 0.01) * speed * water * 4.0
            if load > room or fall > 0:
                give = min(fall, load) if fall > 0 else (load - room) * 0.30
                load -= give
                h[j, i] += give * (1 - u) * (1 - v)
                h[j, i + 1] += give * u * (1 - v)
                h[j + 1, i] += give * (1 - u) * v
                h[j + 1, i + 1] += give * u * v
            else:
                take = min((room - load) * 0.22, -fall)
                load += take
                for a2 in range(-2, 3):
                    for b2 in range(-2, 3):
                        w = max(0.0, 2.6 - np.sqrt(a2 * a2 + b2 * b2)) / 26.6
                        h[j + b2, i + a2] -= take * w
            speed = np.sqrt(max(speed * speed - fall * 1.5, 0.0))
            water *= 0.985
    return h


def mountains():
    """A lake below a ridge of snow, after sunset."""
    n, size = 1536, 60.0
    x, y = grid(n, size)
    peak = lambda px, py, wide, long, tall: tall * np.exp(-np.abs((x - px) / wide) ** 1.7 - np.abs((y - py) / long) ** 1.7)
    g = np.maximum.reduce([peak(-4.5, 35, 10.0, 11, 9.0), peak(9.0, 33, 8.0, 9, 6.6), peak(3.0, 50, 18, 7, 8.0), peak(-15, 27, 8.0, 8, 5.4), peak(18, 25, 7.0, 7, 5.0)])
    u, v = x / 10.5 + 0.22 * field(x / 7, y / 7, 0.0, 41, 3), y / 10.5 + 0.22 * field(x / 7, y / 7, 4.0, 44, 3)
    g = gaussian_filter(g, 14) * (0.18 + 0.70 * alps(u, v, 60, 8))
    g = crumble(rain(crumble(np.maximum(g, 0) * n / size, 1.25, 40), 260000, 7), 1.15, 40) * size / n
    g = zoom(gaussian_filter(g, 0.9), 2, order=1) + 0.010 * field(*(np.array(grid(2 * n, size)) / 0.45), 0.0, 48, 5, 0.6)
    x, y = grid(2 * n, size)
    g = np.maximum((g + 0.05) * step(12.5, 19.0, y + 2.0 * field(x / 6, y / 6, 1.0, 70, 4)) - 0.06, 0.0)
    m, nrm, ray, sun = scene(g, size, (0.0, 0.0, 1.15), 0.50, (0.86, 0.10, 0.30), 0.62, soft=7)

    def air(d):
        up = np.clip(d[..., 2], 0, None)
        side = np.exp(-((d[..., 0] - 0.30) / 0.40) ** 2)
        c = mix([0.36, 0.22, 0.24], [0.105, 0.115, 0.235], step(0.0, 0.22, up))
        c = mix(c, [0.020, 0.032, 0.088], step(0.12, 0.62, up))
        return c + (side * np.exp(-up / 0.09))[..., None] * np.array([0.30, 0.13, 0.05])

    def rock(m, nrm):
        z, steep = m[..., 3], nrm[..., 2]
        cover = step(0.50, 0.78, steep + 0.045 * (z - 3.0)) * step(0.6, 2.4, z)
        base = mix([0.085, 0.080, 0.092], [0.72, 0.75, 0.84], cover)
        lit = (np.clip(nrm @ sun, 0, 1) * m[..., 6])[..., None] * np.array([1.05, 0.50, 0.34])
        c = base * (lit + (0.42 + 0.58 * steep)[..., None] * np.array([0.115, 0.150, 0.290]))
        far = 1 - np.exp(-np.clip(m[..., 0], 0, None) / 62)
        mist = 0.80 * np.exp(-z / 0.75) * step(8, 26, m[..., 0])
        a = np.clip(far + mist, 0, 0.94)
        return mix(c, [0.150, 0.145, 0.225], a) if a.ndim == 0 else c * (1 - a[..., None]) + np.array([0.150, 0.145, 0.225]) * a[..., None]

    land = np.where((m[..., 0] < 0)[..., None], air(ray), rock(m, nrm))
    water = (m[..., 0] > 0) & (m[..., 3] < 0.02) | (m[..., 0] < 0) & (ray[..., 2] < 0)
    rows, cols = water.shape
    middle = int(rows * 0.50)
    # The lake shows the picture above it upside down, drawn out by small waves.
    j, i = np.mgrid[0:rows, 0:cols]
    down = np.clip((j - middle) / (rows - middle), 0, 1)
    dist = 1.15 / np.clip((j - middle + 1) * 0.62 / cols, 1e-4, None)
    wave = field(i / cols * 0.62 * dist * 1.1, dist * 2.6, 0.0, 90, 3)
    calm = 0.35 + 0.65 * step(-0.2, 0.5, field(i / cols * dist * 0.10, dist * 0.22, 0.0, 95, 2))
    jj = np.clip(2 * middle - j + wave * calm * (6 + 110 * down), 0, rows - 1).astype(int)
    ii = np.clip(i + 0.3 * wave * calm * (3 + 30 * down), 0, cols - 1).astype(int)
    mirror = land[jj, ii]
    mirror = gaussian_filter(mirror, (5, 1.5, 0))
    rise = 0.35 + 0.50 * np.exp(-down * 1.6)
    lake = mirror * rise[..., None] + np.array([0.006, 0.013, 0.028])
    out = np.where((water & (j >= middle))[..., None], lake, land)
    s = stars(np.random.default_rng(9), 700, 0.012, bright=2) * step(0.33, 0.10, places()[1] * WIDTH / HEIGHT)[..., None]
    return small(out) + 0.6 * s


def sea():
    """The way of the moon on moving water."""
    n, size = 1024, 160.0
    rng = np.random.default_rng(21)
    k = np.fft.fftfreq(n, size / n) * 2 * np.pi
    kx, ky = np.meshgrid(k, k)
    r = np.hypot(kx, ky) + 1e-9
    wind, speed = np.array([0.45, -0.89]), 9.0
    long = speed ** 2 / 9.81
    p = np.exp(-1 / (r * long) ** 2) / r ** 4 * (0.12 + ((kx * wind[0] + ky * wind[1]) / r) ** 2) * np.exp(-(r * 0.10) ** 2)
    p[0, 0] = 0
    h = np.fft.ifft2(np.fft.fft2(rng.standard_normal((n, n))) * np.sqrt(p)).real
    h *= 0.62 / h.std()
    back = np.fft.fft2(h)
    dx, dy = np.fft.ifft2(-1j * kx / r * back).real, np.fft.ifft2(-1j * ky / r * back).real
    j, i = np.mgrid[0:n, 0:n]
    sharp = map_coordinates(h, [j + 0.9 * dy * n / size, i + 0.9 * dx * n / size], order=1, mode="wrap")  # peaked crests
    flat = np.zeros((64, 64))
    over = 3
    m, nrm, ray, _ = scene(flat, 6000.0, (0.0, 0.0, 5.2), 0.40, (0.1, 1.0, 0.3), 0.70, sharp, size, 1.0, soft=9, over=over)
    px, py = m[..., 1].astype(float), m[..., 2].astype(float)
    small_waves = lambda ax, ay: field((px + ax) * 1.5, (py + ay) * 2.2, 0.0, 33, 5, 0.52)
    here, rough = small_waves(0, 0), 0.055 / (1 + np.clip(m[..., 0], 0, None) / 22)
    nrm = nrm + np.stack([(here - small_waves(0.03, 0)) / 0.03 * rough, (here - small_waves(0, 0.03)) / 0.03 * rough, 0 * here], -1)
    nrm /= np.linalg.norm(nrm, axis=-1, keepdims=True)
    moon = np.array([0.075, 1.0, 0.36])
    moon /= np.linalg.norm(moon)

    def air(d, face):
        up = np.clip(d[..., 2], 0, None)
        c = mix([0.075, 0.150, 0.170], [0.018, 0.046, 0.072], step(0.0, 0.30, up))
        c = mix(c, [0.008, 0.018, 0.036], step(0.2, 0.75, up))
        near = np.clip(d @ moon, 0, 1)
        c = c + (0.17 * near ** 60)[..., None] * np.array([0.70, 0.98, 1.0]) + (0.045 * near ** 9)[..., None] * np.array([0.5, 0.95, 1.0])
        return c + (3.0 * near ** 900 if not face else 0 * near)[..., None] * np.array([1.0, 0.98, 0.88])

    face = np.clip(-(nrm * ray).sum(-1), 0.0, 1)
    back = ray + 2 * face[..., None] * nrm
    back[..., 2] = np.abs(back[..., 2])
    fresnel = 0.02 + 0.98 * (1 - face) ** 5
    body = np.array([0.003, 0.020, 0.026]) + np.clip(m[..., 3], 0, 2.5)[..., None] * np.array([0.004, 0.030, 0.032])
    water = air(back, False) * fresnel[..., None] * 1.15 + body * (1 - fresnel[..., None])
    far = np.clip(1 - np.exp(-m[..., 0] / 1500), 0, 1)[..., None]
    above = air(ray, True)
    x, y = ray[..., 0] / ray[..., 1], ray[..., 2] / ray[..., 1]
    cloud = step(0.05, 0.75, field(x.astype(float) * 4.2 + 3, y.astype(float) * 13, 0.0, 77, 6) + 0.20 - 0.5 * np.abs(y - 0.22) * 2)
    glow = np.clip(ray @ moon, 0, 1)
    disc = np.hypot(x - moon[0] / moon[1], y - moon[2] / moon[1])
    spots = 0.80 + 0.30 * field(x.astype(float) * 46, y.astype(float) * 46, 0.0, 78, 4)
    above += (step(0.0262, 0.0248, disc) * spots * (1 - 0.75 * cloud))[..., None] * np.array([0.78, 0.76, 0.66])
    rim = cloud * (1 - 0.5 * cloud)
    above = above * (1 - 0.62 * cloud[..., None]) + (rim * (0.035 + 0.30 * glow ** 40 + 0.05 * glow ** 6))[..., None] * np.array([0.62, 0.90, 0.95])
    out = np.where((m[..., 0] < 0)[..., None], above, water * (1 - far) + np.array([0.062, 0.125, 0.145]) * far)
    s = stars(np.random.default_rng(2), 500, 0.010, bright=2) * step(0.30, 0.05, places()[1] * WIDTH / HEIGHT)[..., None]
    return small(np.minimum(out, 1.4), over) + 0.5 * s


@njit(fastmath=True)
def blade(img, z, x0, y0, bend, tall, wide, low, high, power):
    """One leaf of grass, painted from the root to the tip."""
    steps = int(tall * 1.4) + 4
    for k in range(steps):
        t = k / (steps - 1)
        x, y, w = x0 + bend * t ** 2.1, y0 - tall * (t - 0.16 * abs(bend) / (tall + 1) * t * t), wide * (1 - t) ** 0.75 + 0.35
        lit = t ** 1.7 * power
        for i in range(int(x - w - 1), int(x + w + 2)):
            j = int(y)
            if 0 <= i < img.shape[1] and 0 <= j < img.shape[0]:
                a = min(max(w - abs(i + 0.5 - x) + 0.5, 0.0), 1.0)
                side = 1.0 + 0.45 * (i + 0.5 - x) / (w + 0.5)
                for c in range(3):
                    img[j, i, c] = img[j, i, c] * (1 - a) + a * (low[c] + (high[c] * side - low[c]) * lit)
                z[j, i] = z[j, i] * (1 - a) + a


@njit(fastmath=True)
def blades(img, z, xs, ys, bends, talls, wides, lows, highs, powers):
    for k in range(xs.size):
        blade(img, z, xs[k], ys[k], bends[k], talls[k], wides[k], lows[k], highs[k], powers[k])


def meadow():
    """Tall grass against the evening sun, hills behind it."""
    over = 2
    w, h = WIDTH * over, HEIGHT * over
    x, y = places(w, h)
    high = HEIGHT / WIDTH
    up = np.clip(0.40 * high - y, 0, None) / high
    sun = np.array([0.66, 0.385 * high])
    r = np.hypot(x - sun[0], (y - sun[1]) * 1.1)
    img = mix([0.66, 0.36, 0.11], [0.150, 0.170, 0.115], step(0.0, 0.17, up))
    img = mix(img, [0.016, 0.044, 0.052], step(0.07, 0.40, up))
    img += (0.85 * np.exp(-r / 0.11) + 0.26 * np.exp(-r / 0.42))[..., None] * np.array([1.0, 0.64, 0.22])
    cloud = step(0.0, 0.9, field(x * 2.1, y * 9.5, 0.0, 12, 6) + 0.12)
    img += (cloud * np.exp(-((up - 0.13) / 0.10) ** 2) * (0.05 + 0.20 * np.exp(-r / 0.40)))[..., None] * np.array([1.0, 0.58, 0.30])
    for i, (base, rise, tone) in enumerate(((0.385, 0.030, 0.80), (0.402, 0.026, 0.58), (0.420, 0.018, 0.36))):
        line = (base - rise * (0.5 + field(x[:1] * (1.7 + i), 0 * x[:1] + i * 3.3, 0.0, 50 + i, 2 + i))) * high
        wood = 0.006 * np.abs(field(x[:1] * 46, 0 * x[:1], i * 1.7, 55, 3)) * (i > 0)
        a = step(-0.0015, 0.0015, y - line + wood)
        hill = mix([0.055, 0.080, 0.035], [0.50, 0.33, 0.12], tone * (0.35 + 0.65 * np.exp(-np.abs(x - sun[0]) / 0.45)))
        img = img * (1 - a[..., None]) + hill * a[..., None]
    rng = np.random.default_rng(31)
    layers = []
    for near, far, many in ((2.6, 60.0, 170000), (0.60, 2.6, 16000), (0.42, 0.52, 110)):
        dist = 1 / rng.uniform(1 / far, 1 / near, many)
        dist = np.sort(dist)[::-1]
        px = rng.uniform(-0.06, 1.06, many)
        place = (px - 0.5) * dist
        py = 0.415 * high + 0.86 / dist * (1 + 0.0 * px)
        gust = field(place[None] * 0.9, dist[None] * 0.55, 0.0, 80, 3)[0]
        size = (0.20 + 0.16 * rng.uniform(0, 1, many) + 0.10 * gust) / dist * 1.25
        lean = size * (0.42 + 0.75 * gust + rng.normal(0, 0.22, many))
        back = np.exp(-np.abs(px - sun[0]) / 0.28) * 0.85 + 0.22
        dry = rng.uniform(0, 1, many)[:, None] ** 2
        haze = np.exp(-dist / 26)[:, None]
        tint = np.array([0.46, 0.50, 0.085]) * (1 - dry) + np.array([0.80, 0.50, 0.17]) * dry
        lows = np.array([0.006, 0.016, 0.006]) * haze + np.array([0.21, 0.165, 0.055]) * (1 - haze)
        highs = tint * back[:, None] * haze + np.array([0.52, 0.36, 0.12]) * (1 - haze)
        part, z = (img, np.ones((h, w))) if near > 2 else (np.zeros((h, w, 3)), np.zeros((h, w)))
        blades(part, z, px * w, py * w, lean * w, size * w, np.maximum(0.0042 / dist * w, 0.30), lows, highs, 0.55 + 0.45 * rng.uniform(0, 1, many))
        if near < 2:
            blur = 0.8 if near > 0.5 else 13.0
            part, z = gaussian_filter(part, (blur, blur, 0)), gaussian_filter(z, blur)
            img = img * (1 - z[..., None]) + part
        else:
            img = part
    r = np.hypot(x - sun[0], (y - sun[1]) * 1.1)
    img += (0.10 * np.exp(-r / 0.30))[..., None] * np.array([1.0, 0.62, 0.24])  # the light spreads in the lens
    return small(img, over)
