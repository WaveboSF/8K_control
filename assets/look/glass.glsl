// The look of the app: wallpaper and glass. Shared by the PC app (GLSL) and the Android app (AGSL), so it uses only what both
// languages know. Each app puts its own beginning before it: the uniforms and `vec3 picture(vec2 uv)`, which reads the picture of the
// theme (square roots of the colours, see tools/pictures.py). Lengths are points (dp).
//
//   uView   the part of the window the picture fills: x, y, width, height      uRect  the glass: x, y, width, height
//   uPart   the part of the picture that is shown: x, y, width, height, 0 to 1  uShape width of that part divided by its height
//   uMain, uGlint   the colours of the theme                                   uVivid 0 grey, 1 in colour
//   uState  chosen, under the pointer, pressed, usable (0 to 1 each)           uLight the pointer
//   uWave   where it was clicked, and how far the light of that click has run (1: over)
//   uFill   a groove is lit up to here                                         uKind  0 raised glass, 1 groove
//   uClear  1: a sample of a theme, nothing but its picture in glass           uPix   pixels per point
//   uRound  radius of the corners

vec3 scene(vec2 at) {
    float high = max(uView.w, uView.z / uShape);
    vec2 uv = (at - uView.xy - uView.zw * 0.5) / vec2(uShape * high, high) + 0.5;
    vec3 c = picture(uPart.xy + clamp(uv, vec2(0.004), vec2(0.996)) * uPart.zw);
    c *= c;
    return mix(vec3(dot(c, vec3(0.299, 0.587, 0.114))), c, uVivid);
}

// The same a little out of focus, so that writing on it stays easy to read.
vec3 soft(vec2 at, float r) {
    float s = r * 0.7071;
    vec3 c = scene(at) * 2.0 + scene(at + vec2(r, 0.0)) + scene(at - vec2(r, 0.0)) + scene(at + vec2(0.0, r)) + scene(at - vec2(0.0, r));
    c += scene(at + vec2(s, s)) + scene(at - vec2(s, s)) + scene(at + vec2(s, -s)) + scene(at - vec2(s, -s));
    return c * 0.1;
}

// Hides the steps between the few dark tones a screen has.
vec3 dither(vec3 c, vec2 at) {
    vec2 k = fract(at * uPix * vec2(0.7548777, 0.5698403));
    return c + (fract(k.x + k.y + 0.61803 * k.x * k.y) - 0.5) / 200.0;
}

float box(vec2 p, vec2 size, float r) {
    vec2 q = abs(p) - size + r;
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

vec4 wall(vec2 at) {
    return vec4(dither(scene(at), at), 1.0);
}

vec4 glass(vec2 at) {
    float chosen = uState.x, near = uState.y, press = uState.z, able = uState.w;
    float groove = uKind;
    vec2 size = uRect.zw * 0.5;
    vec2 p = at - uRect.xy - size - vec2(0.0, press);
    float d = box(p, size, uRound);
    vec2 g = vec2(box(p + vec2(0.5, 0.0), size, uRound) - box(p - vec2(0.5, 0.0), size, uRound),
                  box(p + vec2(0.0, 0.5), size, uRound) - box(p - vec2(0.0, 0.5), size, uRound));

    // The rim is round, the middle flat. A groove and a pressed button lean the other way.
    float rim = 1.0 - clamp(-d / min(uRound, 10.0), 0.0, 1.0);
    float slope = rim * rim;
    float up = 1.0 - 2.0 * max(groove, press);
    float toLight = dot(g, vec2(-0.37, -0.93)) * up;

    // Clear glass: what lies behind is seen as it is, the rim bends it like a lens. Bright places are held back for the writing.
    vec2 through = at - g * slope * min(24.0, size.y * mix(0.9, 0.3, uClear));
    vec3 behind = mix(soft(through, 1.0), scene(through), max(uClear, slope));
    float bright = dot(behind, vec3(0.299, 0.587, 0.114));
    behind *= 1.0 - 0.52 * smoothstep(0.16, 0.60, bright) * (1.0 - 0.6 * slope) * (1.0 - uClear);

    float v = p.y / size.y;
    vec3 pane = behind * 0.90 + uMain * 0.055 + vec3(0.012);
    vec3 lamp = behind * 0.30 + uMain * 0.76 + uGlint * 0.05 * (0.5 + 0.5 * v);
    float lit = max(chosen * (1.0 - groove), groove * (1.0 - smoothstep(uFill - 1.0, uFill + 1.0, at.x)) * able);
    vec3 c = mix(mix(pane, behind * 0.38, groove), lamp, lit);
    c = mix(c, behind, uClear);

    // Light from above: hardly a sheen on the clear face, but a sharp line along the edge where it breaks.
    c *= 1.0 - 0.07 * v * up;
    c += (0.012 + 0.02 * lit) * smoothstep(0.2, -1.0, v) * max(up, 0.0);
    vec3 shine = mix(vec3(0.85), uMain + 0.50, 0.40);
    c += shine * slope * (0.17 * max(toLight, 0.0) + 0.10 * max(-toLight, 0.0));
    c *= 1.0 - 0.30 * slope * slope * max(-toLight, 0.0);
    float line = clamp(1.0 - abs(d + 0.65) / 0.80, 0.0, 1.0);
    c += shine * line * (0.09 + 0.40 * max(toLight, 0.0) + 0.16 * max(-toLight, 0.0)) * (1.0 - 0.5 * groove);

    // The answer to the hand: light under the pointer, and a wave of light from where it was clicked.
    vec2 far = at - uLight;
    c += (uMain * 0.42 + 0.02) * near * exp(-dot(far, far) / 5200.0);
    float ring = (length(at - uWave.xy) - uWave.z * 190.0) / (16.0 + 34.0 * uWave.z);
    c += (uMain * 0.75 + uGlint * 0.25) * (1.0 - uWave.z) * exp(-ring * ring);
    c *= 1.0 - 0.13 * press;

    // Outside: the shadow it throws, light because the glass is clear, and the light of a chosen button around it.
    float a = clamp(0.5 - d * uPix, 0.0, 1.0);
    float under = box(p - vec2(0.0, 3.0 - 2.0 * press), size, uRound);
    float shadow = 0.44 * (1.0 - 0.55 * press) * (1.0 - groove) * exp(-max(under, 0.0) / 4.0);
    vec3 halo = uMain * 0.34 * chosen * (1.0 - groove) * exp(-max(d, 0.0) / 6.5);
    float fade = clamp((13.0 - d) / 5.0, 0.0, 1.0);
    vec4 o = vec4(halo, shadow) * fade * (1.0 - a) + vec4(clamp(dither(c, at), 0.0, 1.0), 1.0) * a;
    return o * mix(0.45, 1.0, able);
}
