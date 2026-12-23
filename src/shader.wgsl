// Ray-marched MX Master 4. Units are centimetres.
// +X is the pinky side, -X the thumb side, +Y up, +Z towards the front.
// Proportions follow the real mouse: 12.8 long, 8.8 wide, 5.1 tall.

struct Uniforms {
    cam_pos: vec4f,    // xyz eye, w focal length
    cam_right: vec4f,  // xyz, w aspect
    cam_up: vec4f,     // xyz, w time
    cam_fwd: vec4f,    // xyz, w 1.0 when the target wants gamma-encoded output
    viewport: vec4f,   // width px, height px, unused, debug anchors
    state: vec4f,      // hovered part, selected part, pressed bitmask, pulse
    bg_a: vec4f,       // backdrop centre colour (linear)
    bg_b: vec4f,       // backdrop edge colour (linear)
    accent: vec4f,     // highlight colour (linear)
    shadow: vec4f,     // ndc x, ndc y, radius, strength
    body: vec4f,       // colour of the mouse shell (linear)
    anchors: array<vec4f, 12>,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

// The model below is authored with the thumb on -X. A right-handed mouse has it
// on +X in world space, so the camera is mirrored into model space once here.
const MIRROR: vec3f = vec3f(-1.0, 1.0, 1.0);
var<private> c_right: vec3f;
var<private> c_up: vec3f;
var<private> c_fwd: vec3f;

struct VsOut {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var o: VsOut;
    o.pos = vec4f(p, 0.0, 1.0);
    o.uv = p;
    return o;
}

// ---------------------------------------------------------------- helpers

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn smax(a: f32, b: f32, k: f32) -> f32 {
    return -smin(-a, -b, k);
}

fn rbox2(p: vec2f, c: vec2f, b: vec2f, r: f32) -> f32 {
    let d = abs(p - c) - b + r;
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2f(0.0))) - r;
}

fn ellipse2(p: vec2f, r: vec2f) -> f32 {
    let k0 = length(p / r);
    let k1 = length(p / (r * r));
    return k0 * (k0 - 1.0) / max(k1, 1e-5);
}

fn sd_ellipsoid(p: vec3f, r: vec3f) -> f32 {
    let k0 = length(p / r);
    let k1 = length(p / (r * r));
    return k0 * (k0 - 1.0) / max(k1, 1e-5);
}

// Rounded cylinder; `a` is the radial coordinate, `h` the axial one.
fn sd_wheel(a: f32, h: f32, radius: f32, half_w: f32, round: f32) -> f32 {
    let q = vec2f(a - radius + round, abs(h) - half_w + round);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2f(0.0))) - round;
}

fn hash2(p: vec2f) -> f32 {
    return fract(sin(dot(p, vec2f(127.1, 311.7))) * 43758.5453);
}

// ---------------------------------------------------------------- the mouse

const XS: f32 = -0.37;                      // the line the two main buttons split on
const WHEEL_C: vec3f = vec3f(-0.37, 2.2, 3.75);
const WHEEL_R: f32 = 1.15;
const TW_C: vec3f = vec3f(-2.72, 3.86, 0.15);
const TW_R: f32 = 0.58;
const TW_TILT: vec2f = vec2f(0.342, 0.940);  // sin, cos: the thumb wheel climbs towards the rear
const ROW_O: vec2f = vec2f(-0.02, 2.86);     // (z, y) of the middle thumb button
const ROW_E: vec2f = vec2f(-0.937, 0.349);   // direction of the thumb button row in (z, y)
const ICON: vec3f = vec3f(-3.75, 1.62, 0.1); // the dotted ring printed on the haptic panel

const P_LEFT: f32 = 1.0;
const P_RIGHT: f32 = 2.0;
const P_WHEEL: f32 = 3.0;
const P_MODE: f32 = 4.0;
const P_THUMBWHEEL: f32 = 5.0;
const P_BACK: f32 = 6.0;
const P_FORWARD: f32 = 7.0;
const P_GESTURE: f32 = 8.0;
const P_HAPTIC: f32 = 9.0;
const P_SHELL: f32 = 20.0;   // refined into the ids below once a ray has landed
const P_PALM: f32 = 21.0;
const P_THUMB: f32 = 22.0;
const P_CHASSIS: f32 = 23.0;
const P_BASE: f32 = 24.0;
const P_SLOT: f32 = 25.0;
const P_PORT: f32 = 26.0;
const P_LED: f32 = 27.0;

fn ridge_x(z: f32) -> f32 {
    return mix(-2.0, -2.6, smoothstep(-2.0, 5.0, z));
}

// Height of the top surface, with its slope in x and z. The hump peaks behind
// the middle and leans towards the thumb, as the real one does.
fn top(x: f32, z: f32) -> vec3f {
    let dz = z + 1.6;
    var h: f32;
    var hz: f32;
    if (dz > 0.0) {
        let s = sqrt(dz * dz + 0.526);
        h = 5.12 - 0.435 * (s - 0.725);
        hz = -0.435 * dz / s;
    } else {
        h = 5.12 - 0.13 * dz * dz;
        hz = -0.26 * dz;
    }
    let dx = x - ridge_x(z);
    let k = select(mix(0.088, 0.034, smoothstep(-1.0, 5.5, z)), 0.06, dx < 0.0);
    return vec3f(h - k * dx * dx, -2.0 * k * dx, hz);
}

// Footprint seen from above, without the thumb wing.
fn sd_outline(p: vec2f) -> f32 {
    // the right button's front edge is swept back
    let rx = p.x - XS;
    let sweep = 0.38 * smoothstep(1.5, 4.5, p.y) * 0.5 * (rx + sqrt(rx * rx + 0.09));
    var q = vec2f(p.x + 0.05, p.y + sweep);
    // the pinky side narrows towards the front
    if (q.x > 0.0) { q.x *= 1.0 + 0.022 * max(q.y + 2.0, 0.0); }
    var r = 2.95;
    if (q.y > 0.0) { r = select(0.9, 0.45, q.x < 0.0); }
    let d = abs(q) - vec2f(3.05, 6.36) + r;
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2f(0.0))) - r;
}

fn z_seam(x: f32) -> f32 { return 1.83 + 0.13 * (x - XS); }

fn wing_plan(p: vec3f) -> f32 {
    return ellipse2(p.xz - vec2f(-3.0, -1.5), vec2f(2.67, 3.65));
}

fn d_panel(p: vec3f) -> f32 {
    let y_top = min(2.3 - 0.37 * p.z, 3.1);
    var d = smax(wing_plan(p) + 0.45, (p.y - y_top) * 0.9, 0.45);
    d = smax(d, p.z - 1.3, 0.5);
    d = smax(d, -4.3 - p.z, 0.6);
    return d;
}

// Thumb wheel space: (x, across, along the axle).
fn tw_local(p: vec3f) -> vec3f {
    let q = p - TW_C;
    return vec3f(q.x, q.y * TW_TILT.y + q.z * TW_TILT.x, q.y * TW_TILT.x - q.z * TW_TILT.y);
}

// Thumb button row space: (along the row, across it).
fn row_local(p: vec3f) -> vec2f {
    let q = p.zy - ROW_O;
    return vec2f(dot(q, ROW_E), q.x * ROW_E.y - q.y * ROW_E.x) * vec2f(1.0, -1.0);
}

fn pill(uv: vec2f, c: f32) -> f32 {
    return rbox2(uv, vec2f(c, 0.0), vec2f(0.55, 0.2), 0.2);
}

fn slot2(p: vec3f) -> f32 {
    return rbox2(p.xz, vec2f(XS, 3.75), vec2f(0.5, 1.28), 0.2);
}

fn port2(p: vec3f) -> f32 {
    return rbox2(p.xy, vec2f(XS, 0.78), vec2f(0.46, 0.17), 0.17);
}

// The pocket the thumb wheel turns in. The shell covers the inner half of the
// wheel from above, so only a strip of it shows from the top.
fn tw_pocket(l: vec3f) -> f32 {
    let well = sd_wheel(length(l.xy), l.z, TW_R + 0.05, 0.975, 0.04);
    let open = max(max(abs(l.z) - 0.975, l.x - 0.05), -l.y);
    return min(well, open);
}

fn groove(d: f32, w: f32) -> f32 {
    return 1.0 - smoothstep(0.0, w, abs(d));
}

fn sd_scroll(p: vec3f) -> f32 {
    let q = p - WHEEL_C;
    let rad = length(q.yz);
    let ang = atan2(q.y, q.z);
    let knurl = 0.011 * (0.5 + 0.5 * cos(ang * 84.0));
    let rims = sd_wheel(rad + knurl, abs(q.x) - 0.2, WHEEL_R, 0.15, 0.035);
    let hub = sd_wheel(rad, q.x, WHEEL_R - 0.075, 0.12, 0.02);
    return min(rims, hub);
}

fn sd_thumbwheel(p: vec3f) -> f32 {
    let l = tw_local(p);
    let rad = length(l.xy);
    let ang = atan2(l.y, l.x);
    let knurl = 0.011 * (0.5 + 0.5 * cos(ang * 48.0));
    let halves = sd_wheel(rad + knurl, abs(l.z) - 0.49, TW_R, 0.44, 0.045);
    let hub = sd_wheel(rad, l.z, TW_R - 0.075, 0.1, 0.02);
    return min(halves, hub);
}

// Distance to the nearest surface and the id of the piece it belongs to.
fn scene(p: vec3f) -> vec2f {
    let t = top(p.x, p.z);
    let inv = inverseSqrt(1.0 + t.y * t.y + t.z * t.z);
    let dt = (p.y - t.x) * inv;
    let o = sd_outline(p.xz);
    let zs = p.z - z_seam(p.x);

    // --- shell: the palm rest, and the chassis that carries the buttons
    let front = smoothstep(-0.02, 0.1, zs);
    let lower = front * (0.2 + 0.3 * smoothstep(-0.36, -0.26, o));
    let tuck = 0.32 * (1.0 - smoothstep(0.0, 0.9, p.y));
    // the heel is undercut: the rear end hangs over the desk
    let heel = 1.15 * smoothstep(-3.0, -6.0, p.z) * pow(1.0 - clamp(p.y / 2.1, 0.0, 1.0), 2.0);
    let k_far = mix(0.75, 1.7, smoothstep(2.3, -1.5, p.z));
    let k_edge = mix(mix(0.5, k_far, smoothstep(-2.6, 0.8, p.x)), 0.3, front);
    var shell = smax(dt + lower * inv, o + tuck + heel + 0.07 * front, k_edge);
    // the nose under the buttons slants back towards the desk
    let nose = (p.z - 4.85 - 0.8 * p.y) * 0.78;
    shell = smax(shell, nose, 0.15);

    if (p.x < -0.6) {
        // the wing the thumb rests on
        let shelf = 1.75 + 0.42 * min(p.x + 3.3, 0.0) + 0.3 * max(-(p.z + 2.2), 0.0);
        let wing = smax(wing_plan(p) + tuck * 0.6, (p.y - shelf) * 0.9, 0.4);
        let k_wing = (0.85 + 0.6 * smoothstep(-2.0, -4.5, p.z)) * smoothstep(-0.7, -2.2, p.x) + 0.001;
        shell = smin(shell, wing, k_wing);
        // the fairing the thumb wheel sits in
        let l = tw_local(p);
        shell = smin(shell, sd_ellipsoid(l - vec3f(0.0, 0.0, 0.9), vec3f(0.6, 0.6, 1.4)), 0.22);
        shell = smin(shell, sd_ellipsoid(l + vec3f(0.0, 0.0, 0.92), vec3f(0.58, 0.58, 0.42)), 0.12);
        shell = max(shell, -tw_pocket(l));
    }
    shell = smax(shell, -p.y, 0.15);

    // wells and sockets
    shell = max(shell, -max(slot2(p), 1.0 - p.y));
    if (p.z > 4.4 && p.y < 1.4) {
        shell = max(shell, -max(port2(p), -nose - 0.22));
    }

    var best = vec2f(shell, P_SHELL);
    if (shell < 0.3) {
        if (p.x < -2.4) {
            // seam around the haptic panel, and the three raised thumb buttons
            best.x += 0.022 * groove(d_panel(p), 0.035);
            let uv = row_local(p);
            let f_back = pill(uv, 1.22);
            let f_fwd = pill(uv, 0.0);
            let f_gest = pill(uv, -1.42);
            let f_all = min(f_back, min(f_fwd, f_gest));
            if (f_all < 0.3 && p.y > 1.9) {
                best.x += 0.03 * groove(f_all - 0.05, 0.05);
                let raised = smax(f_all, shell - 0.11, 0.09);
                if (raised < best.x) {
                    var id = P_GESTURE;
                    if (f_back <= f_all) { id = P_BACK; } else if (f_fwd <= f_all) { id = P_FORWARD; }
                    best = vec2f(raised, id);
                }
            }
        }
        // the mode shift button behind the seam
        let f_mode = rbox2(p.xz, vec2f(XS, 1.2), vec2f(0.24, 0.24), 0.08);
        if (f_mode < 0.2 && p.y > 3.0) {
            best.x += 0.03 * groove(f_mode - 0.035, 0.035);
            let raised = smax(f_mode, shell - 0.045, 0.04);
            if (raised < best.x) { best = vec2f(raised, P_MODE); }
        }
    }

    // --- the two main buttons: one plate, split down the middle
    if (zs > -0.3 && dt > -0.8) {
        var plate = smax(dt, o, 0.3);
        plate = smax(plate, -(dt + 0.33), 0.05);
        plate = smax(plate, 0.045 - zs, 0.05);
        plate = smax(plate, 0.028 - abs(p.x - XS), 0.035);
        plate = smax(plate, -slot2(p), 0.05);
        if (plate < best.x) { best = vec2f(plate, select(P_RIGHT, P_LEFT, p.x < XS)); }
    }

    // --- wheels
    if (abs(p.x - XS) < 0.9) {
        let w = sd_scroll(p);
        if (w < best.x) { best = vec2f(w, P_WHEEL); }
    }
    if (p.x < -1.6) {
        let w = sd_thumbwheel(p);
        if (w < best.x) { best = vec2f(w, P_THUMBWHEEL); }
    }
    return best;
}

fn map(p: vec3f) -> f32 {
    return scene(p).x;
}

// Which part of the shell a point lies on.
fn classify(p: vec3f) -> f32 {
    if (slot2(p) < 0.03 && p.z > z_seam(p.x)) { return P_SLOT; }
    let l = tw_local(p);
    if (tw_pocket(l) < 0.03) { return P_SLOT; }
    let nose = (p.z - 4.85 - 0.8 * p.y) * 0.78;
    if (p.z > 4.4 && p.y < 1.4 && port2(p) < 0.045) {
        if (port2(p) < 0.0 && nose < -0.03) { return P_SLOT; }
        return P_PORT;
    }
    if (p.y < 0.2) { return P_BASE; }
    let t = top(p.x, p.z);
    if (p.z > z_seam(p.x) + 0.02) { return P_CHASSIS; }
    if (p.y > t.x - 0.25 && length(p.xz - vec2f(XS, 0.44)) < 0.05) { return P_LED; }
    if (p.x < -2.4 && d_panel(p) < 0.0) { return P_HAPTIC; }
    if (p.x < -2.9 && p.y < t.x - 0.7) { return P_THUMB; }
    return P_PALM;
}

fn normal_at(p: vec3f) -> vec3f {
    let e = vec2f(1.0, -1.0) * 0.004;
    return normalize(
        e.xyy * map(p + e.xyy) + e.yyx * map(p + e.yyx) +
        e.yxy * map(p + e.yxy) + e.xxx * map(p + e.xxx));
}

fn soft_shadow(ro: vec3f, rd: vec3f) -> f32 {
    var res = 1.0;
    var t = 0.08;
    for (var i = 0; i < 20; i++) {
        let d = map(ro + rd * t);
        res = min(res, 5.0 * d / t);
        t += clamp(d, 0.06, 0.7);
        if (res < 0.01 || t > 9.0) { break; }
    }
    return clamp(res, 0.0, 1.0);
}

fn ambient_occlusion(p: vec3f, n: vec3f) -> f32 {
    var occ = 0.0;
    var w = 1.0;
    for (var i = 1; i <= 4; i++) {
        let h = 0.1 * f32(i);
        occ += (h - map(p + n * h)) * w;
        w *= 0.62;
    }
    return clamp(1.0 - 1.9 * occ, 0.0, 1.0);
}

// ---------------------------------------------------------------- lighting

fn to_cam(v: vec3f) -> vec3f {
    return vec3f(dot(v, c_right), dot(v, c_up), dot(v, c_fwd));
}

fn from_cam(v: vec3f) -> vec3f {
    return c_right * v.x + c_up * v.y + c_fwd * v.z;
}

// A product photographer's set, described in camera space so the lights stay
// put while the mouse turns: a wide overhead softbox, a tall strip on the
// left, a weaker card on the right, and a white sweep underneath. `blur`
// widens every edge, which is how a rougher surface sees the same room.
fn studio(d: vec3f, blur: f32) -> vec3f {
    let w = 0.06 + blur;
    var c = mix(vec3f(0.2, 0.2, 0.205), vec3f(0.07, 0.07, 0.073), smoothstep(-0.6, 0.5, d.y));
    let top = smoothstep(0.42 - w, 0.42 + w, d.y)
        * smoothstep(0.78 + w, 0.78 - w, abs(d.x + 0.1))
        * smoothstep(0.55 + w, 0.55 - w, d.z);
    c += vec3f(2.3, 2.28, 2.24) * top / (1.0 + 2.2 * blur);
    let strip = smoothstep(0.16 + w, 0.16 - w, abs(d.x + 0.86))
        * smoothstep(0.62 + w, 0.62 - w, abs(d.y - 0.05));
    c += vec3f(1.25, 1.28, 1.36) * strip / (1.0 + 3.0 * blur);
    let card = smoothstep(0.2 + w, 0.2 - w, abs(d.x - 0.9))
        * smoothstep(0.5 + w, 0.5 - w, abs(d.y - 0.0));
    c += vec3f(0.5, 0.49, 0.47) * card / (1.0 + 3.0 * blur);
    return c;
}

fn ggx(n: vec3f, v: vec3f, l: vec3f, rough: f32, f0: vec3f) -> vec3f {
    let h = normalize(v + l);
    let nh = max(dot(n, h), 0.0);
    let nv = max(dot(n, v), 1e-3);
    let nl = max(dot(n, l), 0.0);
    let a = rough * rough;
    let a2 = a * a;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let ndf = a2 / (3.14159 * dd * dd);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let g = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
    let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
    return ndf * g * f / (4.0 * nv * max(nl, 1e-3)) * nl;
}

struct Material {
    albedo: vec3f,
    rough: f32,
    f0: vec3f,
    metal: f32,
    glow: vec3f,
    sheen: f32,
}

// Tiny moulded dots, as on the rubber of the real palm rest. `foot` is the
// size of a pixel on the surface; the pattern fades out before it can alias.
fn micro(p: vec3f, n: vec3f, foot: f32) -> f32 {
    let a = abs(n);
    var q = p.xz;
    if (a.x > a.y && a.x > a.z) { q = p.zy; } else if (a.z > a.y) { q = p.xy; }
    let g = q * 21.0;
    let cell = fract(vec2f(g.x + 0.5 * floor(g.y), g.y)) - 0.5;
    let dotv = smoothstep(0.34, 0.16, length(cell));
    return dotv * smoothstep(0.02, 0.007, foot);
}

fn material(part: f32, p: vec3f, n: vec3f, foot: f32) -> Material {
    let base = u.body.rgb;
    let lum = dot(base, vec3f(0.2126, 0.7152, 0.0722));
    var m: Material;
    m.albedo = base;
    m.rough = 0.62;
    m.f0 = vec3f(0.04);
    m.metal = 0.0;
    m.glow = vec3f(0.0);
    m.sheen = 0.35;
    if (part == P_LEFT || part == P_RIGHT) {
        // smooth plastic with a lighter, slightly translucent rim
        m.albedo = base * 1.1 + 0.002;
        m.rough = 0.5;
        let t = top(p.x, p.z);
        let rim = max(smoothstep(-0.3, -0.06, sd_outline(p.xz)), smoothstep(0.03, 0.12, t.x - p.y));
        m.albedo = mix(m.albedo, base * 0.92 + 0.11, rim * 0.85);
        m.rough = mix(m.rough, 0.34, rim);
        m.sheen = 0.2;
    } else if (part == P_PALM || part == P_THUMB) {
        let dots = micro(p, n, foot);
        m.albedo = base * (0.9 + 0.07 * dots);
        m.rough = 0.72 - 0.05 * dots;
        m.sheen = 0.5;
    } else if (part == P_HAPTIC) {
        // rings of dots rippling out from the printed icon
        let q = p - ICON;
        let w = vec2f(q.z, dot(q.xy, vec2f(-0.83, -0.55)));
        let rho = length(w);
        let th = atan2(w.y, w.x) / 6.2832;
        let fade = smoothstep(0.034, 0.014, foot);
        let k = max(floor(rho / 0.15 + 0.5), 2.0);
        let count = floor(6.2832 * k + 0.5);
        let arc = (fract(th * count + 0.5 * k) - 0.5) * (0.9425 * k / count);
        let bead = smoothstep(0.052, 0.022, length(vec2f(rho - k * 0.15, arc)));
        let ripple = bead * fade * smoothstep(0.3, 0.42, rho) * (0.45 + 0.55 * exp(-rho * 0.45));
        // light dots on a dark shell, dark dots on a light one
        let pol = select(1.0, -0.55, lum > 0.2);
        m.albedo = base * (0.95 + 0.38 * pol * ripple) + 0.004 * ripple;
        m.rough = 0.62 - 0.14 * ripple;
        m.sheen = 0.45;
        // the icon: a ring of eight dots
        let arc8 = (fract(th * 8.0) - 0.5) * 0.157;
        let icon = smoothstep(0.05, 0.03, length(vec2f(rho - 0.2, arc8)));
        m.albedo = mix(m.albedo, select(base + 0.26, base * 0.45, lum > 0.2), icon);
    } else if (part == P_BACK || part == P_FORWARD || part == P_GESTURE) {
        m.albedo = base * 0.62;
        m.rough = 0.3;
        m.sheen = 0.1;
    } else if (part == P_MODE) {
        m.albedo = base * 0.7;
        m.rough = 0.36;
        m.sheen = 0.1;
    } else if (part == P_WHEEL || part == P_THUMBWHEEL) {
        // machined steel; the knurling reads as fine dark lines
        var ang: f32;
        var teeth: f32;
        var tread: f32;
        if (part == P_WHEEL) {
            let q = p - WHEEL_C;
            ang = atan2(q.y, q.z);
            teeth = 84.0;
            tread = smoothstep(WHEEL_R - 0.06, WHEEL_R - 0.03, length(q.yz));
        } else {
            let l = tw_local(p);
            ang = atan2(l.y, l.x);
            teeth = 48.0;
            tread = smoothstep(TW_R - 0.06, TW_R - 0.03, length(l.xy));
        }
        let cut = tread * mix(0.5, 0.5 + 0.5 * cos(ang * teeth), smoothstep(0.03, 0.012, foot));
        m.albedo = vec3f(0.5, 0.505, 0.51);
        m.rough = 0.32;
        m.f0 = vec3f(0.5, 0.505, 0.515) * mix(1.0, 0.3, cut);
        m.metal = 1.0;
        m.sheen = 0.0;
    } else if (part == P_CHASSIS) {
        m.albedo = base * 0.6;
        m.rough = 0.55;
        m.sheen = 0.15;
    } else if (part == P_BASE) {
        m.albedo = base * 0.5;
        m.rough = 0.6;
    } else if (part == P_SLOT) {
        m.albedo = base * 0.1 + 0.004;
        m.rough = 0.8;
        m.sheen = 0.0;
    } else if (part == P_PORT) {
        m.albedo = vec3f(0.45);
        m.rough = 0.32;
        m.f0 = vec3f(0.55);
        m.metal = 1.0;
        m.sheen = 0.0;
    } else if (part == P_LED) {
        m.albedo = vec3f(0.02, 0.2, 0.06);
        m.glow = vec3f(0.05, 0.95, 0.2);
        m.rough = 0.3;
    }
    // very dark shells would swallow their own shape without this floor
    m.albedo = max(m.albedo, vec3f(0.0035) * (1.0 - m.metal));
    m.sheen *= mix(1.0, 0.5, smoothstep(0.2, 0.6, lum));
    return m;
}

fn shade(p: vec3f, rd: vec3f, foot: f32) -> vec3f {
    let n = normal_at(p);
    let v = -rd;
    var part = scene(p).y;
    if (part == P_SHELL) { part = classify(p - n * 0.01); }
    var m = material(part, p, n, foot);

    // interaction state
    var glow = 0.0;
    var pressed = 0u;
    if (part < 10.0) {
        pressed = (u32(u.state.z) >> u32(part)) & 1u;
        if (part == u.state.y) { glow = 0.72 + 0.08 * u.state.w; }
        else if (part == u.state.x) { glow = 0.36; }
        if (pressed == 1u) { glow = 1.0; }
    }
    if (glow > 0.0) {
        // tint, but keep the moulded texture of whatever is underneath
        let grain = clamp(dot(m.albedo, vec3f(0.33)) / max(dot(u.body.rgb, vec3f(0.33)), 0.01), 0.75, 1.25);
        m.albedo = mix(m.albedo, u.accent.rgb * mix(1.0, grain, 0.5), glow);
        m.f0 = mix(m.f0, vec3f(0.045), glow);
        m.metal = m.metal * (1.0 - glow);
        m.rough = mix(m.rough, 0.5, glow);
    }

    let key_dir = normalize(from_cam(vec3f(0.3, 0.86, -0.36)));
    let fill_dir = normalize(from_cam(vec3f(-0.82, 0.28, -0.46)));
    let rim_dir = normalize(from_cam(vec3f(0.3, 0.5, 0.8)));
    let nc = to_cam(n);

    let ao = ambient_occlusion(p, n);
    let sh = soft_shadow(p + n * 0.03, key_dir);
    // the key is a big softbox, so it wraps round the form a little
    let nl = clamp((dot(n, key_dir) + 0.3) / 1.3, 0.0, 1.0);

    let diffuse_w = 1.0 - m.metal;
    var light = vec3f(1.2, 1.19, 1.17) * nl * nl * mix(0.3, 1.0, sh);
    light += vec3f(0.3, 0.305, 0.32) * clamp((dot(n, fill_dir) + 0.2) / 1.2, 0.0, 1.0) * ao;
    light += vec3f(0.2, 0.2, 0.205) * (0.55 + 0.45 * nc.y) * ao;
    light += vec3f(0.1, 0.1, 0.1) * max(-nc.y, 0.0) * ao;       // bounce off the sweep
    // a pale shell needs less exposure than a dark one to keep its shading
    let body_lum = dot(u.body.rgb, vec3f(0.2126, 0.7152, 0.0722));
    let expo = mix(1.0, 0.6, smoothstep(0.08, 0.6, body_lum));
    var col = m.albedo * diffuse_w * light * expo;

    // brushed metal scatters a little of everything that reaches it
    col += m.f0 * m.metal * light * 0.16;
    col += ggx(n, v, key_dir, m.rough, m.f0) * sh * vec3f(1.1, 1.09, 1.07);
    col += ggx(n, v, rim_dir, m.rough, m.f0) * vec3f(0.7, 0.71, 0.74) * ao;

    // reflections of the set
    let r = reflect(rd, n);
    let nv = max(dot(n, v), 0.0);
    let fres = m.f0 + (max(vec3f(1.0 - m.rough), m.f0) - m.f0) * pow(1.0 - nv, 5.0);
    let env = studio(to_cam(r), m.rough * m.rough * 1.6);
    col += env * fres * ao * mix(0.62, 1.0, m.metal);

    // soft-touch rubber catches light along its edges
    col += vec3f(0.1, 0.1, 0.103) * m.sheen * pow(1.0 - nv, 3.0) * (0.4 + 0.6 * clamp(nc.y + 0.6, 0.0, 1.0)) * ao;

    // lit-from-within feel on highlighted parts
    col += u.accent.rgb * glow * (0.06 + 0.4 * f32(pressed));
    col += m.glow;
    return col;
}

fn backdrop(uv: vec2f) -> vec3f {
    let asp = u.cam_right.w;
    let q = vec2f(uv.x * asp, uv.y - 0.12);
    var c = mix(u.bg_a.rgb, u.bg_b.rgb, smoothstep(0.1, 1.7, length(q)));
    // the shadow the floating mouse casts on the table far below
    let s = (uv - u.shadow.xy) / vec2f(u.shadow.z / asp, u.shadow.z * 0.2);
    let sd = dot(s, s);
    c *= 1.0 - u.shadow.w * exp(-sd * 1.6);
    return c;
}

fn encode(c: vec3f) -> vec3f {
    // filmic-ish shoulder, then sRGB when the surface is not an sRGB format
    let x = max(c, vec3f(0.0));
    let t = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let lin = clamp(t, vec3f(0.0), vec3f(1.0));
    if (u.cam_fwd.w > 0.5) {
        return pow(lin, vec3f(1.0 / 2.2));
    }
    return lin;
}

fn encode_flat(c: vec3f) -> vec3f {
    if (u.cam_fwd.w > 0.5) {
        return pow(clamp(c, vec3f(0.0), vec3f(1.0)), vec3f(1.0 / 2.2));
    }
    return c;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4f {
    let asp = u.cam_right.w;
    c_right = u.cam_right.xyz * MIRROR;
    c_up = u.cam_up.xyz * MIRROR;
    c_fwd = u.cam_fwd.xyz * MIRROR;
    let ro = u.cam_pos.xyz * MIRROR;
    let rd = normalize(c_fwd * u.cam_pos.w + c_right * in.uv.x * asp + c_up * in.uv.y);
    var out = encode_flat(backdrop(in.uv));

    // bounding sphere
    let centre = vec3f(-0.7, 2.3, 0.0);
    let oc = ro - centre;
    let b = dot(oc, rd);
    let c = dot(oc, oc) - 7.5 * 7.5;
    let disc = b * b - c;
    if (disc > 0.0) {
        let sq = sqrt(disc);
        var t = max(-b - sq, 0.0);
        let t_max = -b + sq;
        let px = 2.0 / (u.viewport.y * u.cam_pos.w);   // pixel footprint per unit distance
        var hit = false;
        var cover = 0.0;
        var t_near = t;
        for (var i = 0; i < 128; i++) {
            let d = map(ro + rd * t);
            let pr = px * t;
            if (d < pr * 0.35) { hit = true; break; }
            let cv = 1.0 - d / pr;
            if (cv > cover) { cover = cv; t_near = t; }
            t += d * 0.8;
            if (t > t_max) { break; }
        }
        if (hit) {
            out = encode(shade(ro + rd * t, rd, px * t));
        } else if (cover > 0.0) {
            // the ray grazed the silhouette: blend for a soft edge
            let edge = encode(shade(ro + rd * t_near, rd, px * t_near));
            out = mix(out, edge, clamp(cover, 0.0, 1.0));
        }

        if (u.viewport.w > 0.5) {
            for (var i = 0; i < 12; i++) {
                let a = u.anchors[i];
                if (a.w < 0.5) { continue; }
                let o2 = ro - a.xyz * MIRROR;
                let b2 = dot(o2, rd);
                let c2 = dot(o2, o2) - 0.012;
                let h2 = b2 * b2 - c2;
                if (h2 > 0.0 && (!hit || (-b2 - sqrt(h2)) < t + 0.05)) {
                    out = vec3f(1.0, 0.1, 0.2);
                }
            }
        }
    }
    return vec4f(out, 1.0);
}
