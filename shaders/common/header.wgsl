// Shared visualizer header.
// Prepended to every shader body.
// Declares uniforms, bind-group resources, the fullscreen vertex shader,
// and prefixed helper functions (`vis_*`).
// Shaders only need to define `@fragment fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32>`.
//
// Normalization and frequency notes:
// - `vis_spectrum`, `bass`, `mids`, `treble`, `rms`, `energy_smooth`,
//   `vis_history`, and `vis_spectrum_history` are not auto-gain-normalized.
//   They preserve absolute loudness in [0, 1],
//   so quiet passages and loud tracks remain distinct.
//   Typical musical values sit around 0.02-0.25,
//   so shaders should apply gain or pow() shaping as needed.
// - `vis_chroma` is peak-normalized per frame to [0, 1]
//   and band-limited to ~100-4000 Hz.
// - `theme_bg`, `theme_fg`, and `theme_accent` carry linear RGB values
//   matching the active application theme (`theme_is_light != 0u` for light themes).

const VIS_PI: f32 = 3.14159265;
const VIS_TAU: f32 = 6.28318530;
const VIS_CHROMA_LEN: u32 = 12u;
const VIS_HISTORY_LEN: u32 = 128u;
const VIS_WAVE_LEN: u32 = 256u;
const VIS_SPECTRUM_LEN: u32 = 64u;
const VIS_SPECTRUM_HISTORY_SIZE: u32 = 8192u; // VIS_SPECTRUM_LEN * VIS_HISTORY_LEN

struct VisUniforms {
    size: vec2<f32>,         // physical pixel dimensions of the widget
    time: f32,               // elapsed wall-clock time in seconds
    dt: f32,                 // delta time since last frame in seconds (clamped to 1/30 s)
    bass: f32,               // average magnitude of bins 0..6, absolute [0, 1]
    mids: f32,               // average magnitude of bins 6..32, absolute [0, 1]
    treble: f32,             // average magnitude of bins 32..64, absolute [0, 1]
    progress: f32,           // track playback progress [0, 1]
    audio_time: f32,         // monotonic clock integrated by dt * (0.2 + energy * 2.5)
    bass_time: f32,          // monotonic clock integrated by dt * (0.2 + bass * 3.5)
    mid_time: f32,           // monotonic clock integrated by dt * (0.2 + mids * 3.0)
    beat_pulse: f32,         // 1.0 -> 0.0 transient decay envelope on debounced kick beats
    beat_count: f32,         // cumulative debounced beat count (min 0.25s between beats)
    onset: f32,              // raw, undebounced per-frame kick-flux gate (0.0 or 1.0)
    centroid: f32,           // spectral center of mass [0, 1] (low -> bright)
    flatness: f32,           // spectral noise-vs-tone ratio [0, 1] (0 = tonal, 1 = noisy)
    rms: f32,                // instantaneous loudness = sqrt(mean(spectrum)) [0, 1]
    mouse_x: f32,            // normalized cursor X [0, 1], or -1.0 if outside
    mouse_y: f32,            // normalized cursor Y [0, 1], or -1.0 if outside
    history_frame: f32,      // monotonic row counter for history/spectrum_history (mod 2^24)
    treble_time: f32,        // monotonic clock integrated by dt * (0.2 + treble * 3.0)
    energy_time: f32,        // smooth tempo- and intensity-scaled clock (halts in silence)
    energy_smooth: f32,      // EMA-smoothed loudness (~0.6s window), absolute [0, 1]
    flux: f32,               // instantaneous positive full-spectrum flux [0, 1]
    bpm: f32,                // windowed, octave-folded BPM estimate [60, 180) (default 120.0)
    beat_phase: f32,         // continuous phase within current beat [0, 1)
    dominant_pitch: f32,     // argmax of chroma in 0..11 (0 = C, ..., 11 = B; -1.0 if silent)
    seed: f32,               // deterministic per-track seed in [0, 1)
    theme_bg: vec4<f32>,     // linear UI background RGBA
    theme_fg: vec4<f32>,     // linear UI foreground/text RGBA
    theme_accent: vec4<f32>, // linear UI primary accent RGBA
    theme_is_light: u32,     // 1u if light theme, 0u if dark theme
}

@group(0) @binding(0)
var<uniform> vis_uniforms: VisUniforms;

// 64 quadratically spaced RMS FFT magnitude bins in [0, 1] (skipping DC).
@group(0) @binding(1)
var<storage, read> vis_spectrum: array<f32, 64>;

// 128 frames of vec4(bass, mids, treble, energy), newest first (index 0).
@group(0) @binding(2)
var<storage, read> vis_history: array<vec4<f32>, 128>;

// Previous frame's rendered output (Rgba16Float ping-pong feedback texture).
@group(0) @binding(3)
var vis_prev_frame: texture_2d<f32>;

@group(0) @binding(4)
var vis_prev_sampler: sampler;

// 256 stereo PCM samples in [-1, 1] (x = left, y = right), zero-crossing aligned.
@group(0) @binding(5)
var<storage, read> vis_waveform: array<vec2<f32>, 256>;

// 12 pitch classes (C, C#, D, ..., B),
// band-limited to 100-4000 Hz and peak-normalized per frame to [0, 1].
@group(0) @binding(6)
var<storage, read> vis_chroma: array<f32, 12>;

// Row-major 2D spectrum history: index = frame * 64 + bin
// (frame 0 = newest, lockstep with `vis_history[0]`).
@group(0) @binding(7)
var<storage, read> vis_spectrum_history: array<f32, 8192>;

struct VisVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VisVertexOutput {
    var pos: array<vec2<f32>, 6> = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );

    var out: VisVertexOutput;
    out.position = vec4<f32>(pos[vertex_index], 0.0, 1.0);
    out.uv = vec2<f32>(pos[vertex_index].x * 0.5 + 0.5, 0.5 - pos[vertex_index].y * 0.5);
    return out;
}

// # Math, RNG, and geometry helpers.

fn vis_hash11(p: f32) -> f32 {
    var x = fract(p * 0.1031);
    x *= x + 33.33;
    x *= x + x;
    return fract(x);
}

fn vis_hash22(p: vec2<f32>) -> vec2<f32> {
    let p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let d  = dot(p3, p3.yzx + vec3<f32>(33.33));
    let q  = p3 + vec3<f32>(d);
    return fract((q.xx + q.yz) * q.zy);
}

fn vis_pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn vis_rand3(id: u32, salt: u32) -> vec3<f32> {
    let a = vis_pcg(id ^ vis_pcg(salt + 0x9E3779B9u));
    let b = vis_pcg(a + 1013904223u);
    let c = vis_pcg(b + 1013904223u);
    return vec3<f32>(f32(a >> 8u), f32(b >> 8u), f32(c >> 8u)) * (1.0 / 16777216.0);
}

// 2D rotation matrix.
// WGSL mat2x2 is column-major,
// so `vis_rot2(angle) * p` rotates `p` clockwise in Y-up coordinates.
fn vis_rot2(angle: f32) -> mat2x2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return mat2x2<f32>(c, -s, s, c);
}

fn vis_smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / max(k, 1e-5);
    return min(a, b) - h * h * k * 0.25;
}

// Squared Euclidean distance from point `p` to line segment `a`..`b`.
fn vis_seg_dist_sq(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa    = p - a;
    let ba    = b - a;
    let denom = dot(ba, ba);
    let h     = select(clamp(dot(pa, ba) / denom, 0.0, 1.0), 0.0, denom < 1e-8);
    let d     = pa - ba * h;
    return dot(d, d);
}

// Isotropic half-extents of the widget (shorter axis = 1.0).
fn vis_bounds() -> vec2<f32> {
    let m = max(min(vis_uniforms.size.x, vis_uniforms.size.y), 1.0);
    return vis_uniforms.size / m;
}

// Physical size of one pixel in isotropic coordinates.
fn vis_px() -> f32 {
    return 2.0 / max(min(vis_uniforms.size.x, vis_uniforms.size.y), 1.0);
}

// Centered, Y-up isotropic position for fragment coordinate `uv` in [0, 1]^2.
fn vis_iso_pos(uv: vec2<f32>) -> vec2<f32> {
    let b = vis_bounds();
    return vec2<f32>((uv.x - 0.5) * 2.0 * b.x, (0.5 - uv.y) * 2.0 * b.y);
}

// # Audio sampling helpers.

// Fast 2-frame RMS (~33ms) from `vis_history[0..1]`;
// drops promptly on brief breaks.
fn vis_fast_rms() -> f32 {
    let e = max(vis_history[0].w, 0.0) * 0.65 + max(vis_history[1].w, 0.0) * 0.35;
    return sqrt(e);
}

// 4-frame averaged vec4(bass, mids, treble, energy) for jitter-free band drive.
fn vis_smooth_bands() -> vec4<f32> {
    return (vis_history[0] + vis_history[1] + vis_history[2] + vis_history[3]) * 0.25;
}

// Linearly interpolated lookup into `vis_history[128]` at normalized age `t` in [0, 1].
fn vis_sample_history(t: f32) -> vec4<f32> {
    let idx_f = clamp(t, 0.0, 1.0) * f32(VIS_HISTORY_LEN - 1u);
    let i0    = u32(floor(idx_f));
    let i1    = min(i0 + 1u, VIS_HISTORY_LEN - 1u);
    return mix(vis_history[i0], vis_history[i1], fract(idx_f));
}

// Bilinear lookup into `vis_spectrum_history[8192]` at normalized `(bin_t, frame_t)`.
fn vis_sample_spectrum_history(bin_t: f32, frame_t: f32) -> f32 {
    let bf    = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0    = u32(floor(bf));
    let b1    = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let fb    = fract(bf);

    let rf    = clamp(frame_t, 0.0, 1.0) * f32(VIS_HISTORY_LEN - 1u);
    let r0    = u32(floor(rf));
    let r1    = min(r0 + 1u, VIS_HISTORY_LEN - 1u);
    let fr    = fract(rf);

    let base0 = r0 * VIS_SPECTRUM_LEN;
    let base1 = r1 * VIS_SPECTRUM_LEN;
    let v0    = mix(vis_spectrum_history[base0 + b0], vis_spectrum_history[base0 + b1], fb);
    let v1    = mix(vis_spectrum_history[base1 + b0], vis_spectrum_history[base1 + b1], fb);
    return mix(v0, v1, fr);
}

// # Color, tone-mapping, and theme helpers.

fn vis_palette(t: f32, a: vec3<f32>, b: vec3<f32>, c: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    return a + b * cos(VIS_TAU * (c * t + d));
}

// Rodrigues hue rotation around (1, 1, 1) (angle in radians).
// Preserves RGB channel mean (not Rec.709 luminance) and may exceed [0, 1].
fn vis_hue_shift(col: vec3<f32>, angle: f32) -> vec3<f32> {
    let k = vec3<f32>(0.57735027);
    let c = cos(angle);
    let s = sin(angle);
    return col * c + cross(k, col) * s + k * (dot(k, col) * (1.0 - c));
}

fn vis_is_light() -> bool {
    return vis_uniforms.theme_is_light != 0u;
}

// Peak-normalized primary theme accent (falls back cleanly if unset or black).
fn vis_theme_accent() -> vec3<f32> {
    let raw = max(vis_uniforms.theme_accent.rgb, vec3<f32>(0.0));
    let mx  = max(raw.r, max(raw.g, raw.b));
    return select(vec3<f32>(0.14, 0.72, 0.96), raw / mx, mx > 0.05);
}

// Softly vignetted studio surface anchored to the active theme's background.
fn vis_theme_backdrop(uv: vec2<f32>) -> vec3<f32> {
    let c   = uv * 2.0 - vec2<f32>(1.0);
    let vig = 1.0 - smoothstep(0.25, 1.55, length(c)) * 0.35;
    let bg  = max(vis_uniforms.theme_bg.rgb, vec3<f32>(0.0));
    if (vis_is_light()) {
        // Subtle paper vignette keeping high contrast for ink traces.
        let edge_shade = mix(bg * 0.88, bg, vig);
        return clamp(edge_shade, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    // Deepen dark UI chrome slightly into a studio stage so glow stands out.
    let dark_base = max(bg * 0.48, vec3<f32>(0.008, 0.010, 0.015));
    return dark_base * (0.72 + 0.28 * vig);
}

// Soft highlight compression with controllable shoulder roll-off.
fn vis_tonemap(col: vec3<f32>, shoulder: f32) -> vec3<f32> {
    return col / (vec3<f32>(1.0) + col * shoulder);
}

// Perceptually tilted, sqrt-compressed spectrum lookup at normalized `bin_t` in [0, 1].
fn vis_band_level(bin_t: f32) -> f32 {
    let idx  = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let i0   = u32(floor(idx));
    let i1   = min(i0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let raw  = mix(vis_spectrum[i0], vis_spectrum[i1], fract(idx));
    let tilt = mix(1.0, 3.2, clamp(bin_t, 0.0, 1.0));
    return sqrt(clamp(raw * tilt * 2.5, 0.0, 1.0));
}

// Theme-aware glow: adds luminous tint on dark themes, inks/mixes on light themes.
fn vis_glow(base: vec3<f32>, tint: vec3<f32>, amount: f32) -> vec3<f32> {
    let a = max(amount, 0.0);
    if (vis_is_light()) {
        return mix(base, tint, clamp(a, 0.0, 1.0));
    }
    return base + tint * a;
}

// Interleaved gradient noise dither in [-0.5/255, +0.5/255] to reduce 8-bit dark banding.
fn vis_dither(frag_coord: vec2<f32>) -> f32 {
    let n = fract(52.9829189 * fract(dot(frag_coord, vec2<f32>(0.06711056, 0.00583715))));
    return (n - 0.5) / 255.0;
}
