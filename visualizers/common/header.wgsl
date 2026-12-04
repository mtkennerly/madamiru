// Shared visualizer header.
// Prepended to every shader body.
// Declares uniforms, bind-group resources, the fullscreen vertex shader,
// and prefixed helper functions (`vis_*`).
// Shaders only need to define `@fragment fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32>`.
//
// Supported `// @vis` comment directives (unknown directives are ignored):
// - `// @vis name: <Title>`       display name in the UI (defaults to filename stem)
// - `// @vis particles`           enable GPU compute particles (default 200000)
// - `// @vis particles: <count>`  enable GPU compute particles with custom count (1..=500000)
//
// Conventions:
// - The `Vis`, `vis_`, and `VIS_` identifier prefixes are reserved by this header.
// - `fs_main` output is blitted with alpha blending: return `alpha = 1.0` for opaque output
//   (lower alpha blends over the application background).
// - Spectral and loudness values (`bass`, `mids`, `treble`, `rms`, `energy_smooth`,
//   `vis_audio.spectrum`, `vis_audio.history`, `vis_audio.spectrum_history`) are not
//   auto-gain-normalized. They preserve absolute loudness in [0, 1] so quiet passages and loud
//   tracks remain distinct; typical musical values sit around 0.02-0.25, so apply gain or
//   `pow()` shaping as needed.

const VIS_PI: f32 = 3.14159265;
const VIS_TAU: f32 = 6.28318530;
const VIS_CHROMA_LEN: u32 = 12u;
const VIS_HISTORY_LEN: u32 = 128u;
const VIS_WAVE_LEN: u32 = 256u;
const VIS_SPECTRUM_LEN: u32 = 64u;
// VIS_SPECTRUM_LEN * VIS_HISTORY_LEN
const VIS_SPECTRUM_HISTORY_SIZE: u32 = 8192u;

struct VisUniforms {
    // Physical pixel dimensions of the widget.
    size: vec2<f32>,
    // Elapsed playback time in seconds.
    time: f32,
    // Delta time since last frame in seconds (clamped to 1/30 s).
    dt: f32,

    // Average magnitude of spectrum bins 0..6, absolute [0, 1].
    bass: f32,
    // Average magnitude of spectrum bins 6..32, absolute [0, 1].
    mids: f32,
    // Average magnitude of spectrum bins 32..64, absolute [0, 1].
    treble: f32,

    // Track playback progress in [0, 1].
    progress: f32,

    // Monotonic clock integrated by `dt * (0.2 + energy * 2.5)`.
    audio_time: f32,
    // Monotonic clock integrated by `dt * (0.2 + bass * 3.5)`.
    bass_time: f32,
    // Monotonic clock integrated by `dt * (0.2 + mids * 3.0)`.
    mid_time: f32,

    // Transient decay envelope (1.0 -> 0.0) on debounced kick beats.
    beat_pulse: f32,
    // Cumulative debounced beat count (minimum 0.25 s between beats).
    beat_count: f32,
    // Raw, undebounced per-frame kick-flux gate (0.0 or 1.0).
    onset: f32,

    // Spectral center of mass in [0, 1] (low -> bright).
    centroid: f32,
    // Spectral noise-vs-tone ratio in [0, 1] (0 = tonal, 1 = noisy).
    flatness: f32,
    // Instantaneous spectral loudness = `sqrt(mean(vis_audio.spectrum))` in [0, 1]
    // (not raw PCM RMS).
    rms: f32,

    // Normalized cursor X in [0, 1] (Y-down, matching `in.uv`), or -1.0 if outside.
    // Use `vis_has_mouse()` and `vis_mouse_iso()` for Y-up isotropic coordinates.
    mouse_x: f32,
    // Normalized cursor Y in [0, 1] (Y-down, matching `in.uv`), or -1.0 if outside.
    mouse_y: f32,

    // Monotonic audio-row counter for `vis_audio.history` and `vis_audio.spectrum_history`.
    history_frame: u32,

    // Monotonic clock integrated by `dt * (0.2 + treble * 3.0)`.
    treble_time: f32,
    // Smooth tempo- and intensity-scaled clock (halts cleanly in silence).
    energy_time: f32,
    // EMA-smoothed loudness (~0.6 s window), absolute [0, 1].
    energy_smooth: f32,
    // Instantaneous positive full-spectrum flux in [0, 1].
    flux: f32,
    // Windowed, octave-folded BPM estimate in [60, 180) (default 120.0).
    bpm: f32,
    // Continuous phase within the current beat in [0, 1).
    beat_phase: f32,
    // Argmax of `vis_audio.chroma` in 0..11 (0 = C, ..., 11 = B; -1 if silent).
    dominant_pitch: i32,
    // Per-track random seed in [0, 1).
    seed: f32,

    // Active UI theme background color (linear RGBA).
    theme_bg: vec4<f32>,
    // Active UI theme foreground/text color (linear RGBA).
    theme_fg: vec4<f32>,
    // Active UI theme primary accent color (linear RGBA).
    theme_accent: vec4<f32>,
    // 1u for light themes, 0u for dark themes (see `vis_is_light()`).
    theme_is_light: u32,

    // Render frame counter (starts at 0u on shader init or reload).
    frame: u32,
    // Active audio track sample rate in Hz (e.g. 44100.0, 48000.0).
    sample_rate: f32,
    // Display DPI scale factor (physical / logical pixels).
    scale_factor: f32,
    // Total track duration in seconds (0.0 if unknown).
    duration: f32,
    // Current playback position in seconds (seek-accurate).
    position: f32,
    // Instantaneous stereo L/R balance in [-1, 1] (-1 = left, 0 = center, +1 = right).
    stereo_balance: f32,
    // Instantaneous stereo side-to-total ratio in [0, 1] (0 = mono, 1 = wide).
    stereo_width: f32,
}

struct VisAudio {
    // 128 frames of `vec4(bass, mids, treble, energy)`, newest first (index 0).
    history: array<vec4<f32>, 128>,
    // 256 stereo PCM samples in [-1, 1] (`x` = left, `y` = right), zero-crossing aligned.
    waveform: array<vec2<f32>, 256>,
    // 64 quadratically spaced RMS FFT magnitude bins in [0, 1] (skipping DC).
    spectrum: array<f32, 64>,
    // 12 pitch classes (C, C#, D, ..., B),
    // band-limited to ~100-4000 Hz and peak-normalized per frame to [0, 1].
    chroma: array<f32, 12>,
    // Row-major 2D spectrum history: `index = frame * 64 + bin`
    // (frame 0 = newest, lockstep with `vis_audio.history[0]`).
    spectrum_history: array<f32, 8192>,
}

@group(0) @binding(0)
var<uniform> vis_uniforms: VisUniforms;

@group(0) @binding(1)
var<storage, read> vis_audio: VisAudio;

// Previous frame's rendered output (Rgba16Float ping-pong feedback texture).
// Cleared to `vec4(0.0)` on frame 0 and after resizes;
// use `vis_sample_prev(uv, fallback)` to avoid a dark flash on uninitialized frames.
@group(0) @binding(2)
var vis_prev_frame: texture_2d<f32>;

@group(0) @binding(3)
var vis_prev_sampler: sampler;

struct VisVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VisVertexOutput {
    var pos: array<vec2<f32>, 6> = array<vec2<f32>, 6>(
            vec2<f32>(-1.0, -1.0),
            vec2<f32>(1.0, -1.0),
            vec2<f32>(-1.0, 1.0),
            vec2<f32>(1.0, -1.0),
            vec2<f32>(1.0, 1.0),
            vec2<f32>(-1.0, 1.0),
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
    let d = dot(p3, p3.yzx + vec3<f32>(33.33));
    let q = p3 + vec3<f32>(d);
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
    return mat2x2<f32>(
            c, -s,
            s, c,
        );
}

fn vis_smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / max(k, 1e-5);
    return min(a, b) - h * h * k * 0.25;
}

// Squared Euclidean distance from point `p` to line segment `a`..`b`.
fn vis_seg_dist_sq(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = dot(ba, ba);
    let h = select(clamp(dot(pa, ba) / denom, 0.0, 1.0), 0.0, denom < 1e-8);
    let d = pa - ba * h;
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

// Whether the mouse cursor is currently inside the visualizer bounds.
fn vis_has_mouse() -> bool {
    return vis_uniforms.mouse_x >= 0.0 && vis_uniforms.mouse_y >= 0.0;
}

// Cursor position in centered, Y-up isotropic coordinates (matching `vis_iso_pos`).
// Check `vis_has_mouse()` first; returns `vec2(0.0)` when the cursor is outside.
fn vis_mouse_iso() -> vec2<f32> {
    if !vis_has_mouse() {
        return vec2<f32>(0.0);
    }
    return vis_iso_pos(vec2<f32>(vis_uniforms.mouse_x, vis_uniforms.mouse_y));
}

// Sample the previous frame feedback texture, returning `fallback` when uninitialized.
fn vis_sample_prev(uv: vec2<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let raw = textureSample(vis_prev_frame, vis_prev_sampler, uv);
    return select(fallback, raw.rgb, raw.a > 0.5);
}

// # Audio sampling helpers.

// Smooth [0, 1] activity gate that settles cleanly to 0 during silence.
fn vis_activity() -> f32 {
    return smoothstep(0.002, 0.028, vis_uniforms.rms);
}

// Fast 2-frame RMS (~33ms) from `vis_audio.history[0..1]`;
// drops promptly on brief breaks.
fn vis_fast_rms() -> f32 {
    let e = max(vis_audio.history[0].w, 0.0) * 0.65 + max(vis_audio.history[1].w, 0.0) * 0.35;
    return sqrt(e);
}

// 4-frame averaged vec4(bass, mids, treble, energy) for jitter-free band drive.
fn vis_smooth_bands() -> vec4<f32> {
    return (vis_audio.history[0] + vis_audio.history[1] + vis_audio.history[2]
            + vis_audio.history[3]) * 0.25;
}

// Raw linearly interpolated lookup into `vis_audio.spectrum[64]` at normalized `bin_t` in [0, 1].
fn vis_sample_spectrum(bin_t: f32) -> f32 {
    let bf = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0 = u32(floor(bf));
    let b1 = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    return mix(vis_audio.spectrum[b0], vis_audio.spectrum[b1], fract(bf));
}

// 4-frame averaged, linearly interpolated spectrum lookup at normalized `bin_t` in [0, 1].
fn vis_sample_spectrum_smooth(bin_t: f32) -> f32 {
    let bf = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0 = u32(floor(bf));
    let b1 = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let f = fract(bf);

    var acc = 0.0;
    for(var frame: u32 = 0u; frame < 4u; frame = frame + 1u) {
        let base = frame * VIS_SPECTRUM_LEN;
        acc += mix(vis_audio.spectrum_history[base + b0], vis_audio.spectrum_history[base + b1], f);
    }
    return acc * 0.25;
}

// Circularly wrapping, linearly interpolated lookup into `vis_audio.chroma[12]`.
fn vis_sample_chroma(t: f32) -> f32 {
    let cf = fract(t) * f32(VIS_CHROMA_LEN);
    let i0 = u32(floor(cf)) % VIS_CHROMA_LEN;
    let i1 = (i0 + 1u) % VIS_CHROMA_LEN;
    return mix(vis_audio.chroma[i0], vis_audio.chroma[i1], fract(cf));
}

// Linearly interpolated stereo PCM lookup into `vis_audio.waveform[256]` at normalized `t` in [0, 1].
fn vis_sample_waveform(t: f32) -> vec2<f32> {
    let wf = clamp(t, 0.0, 1.0) * f32(VIS_WAVE_LEN - 1u);
    let i0 = u32(floor(wf));
    let i1 = min(i0 + 1u, VIS_WAVE_LEN - 1u);
    return mix(vis_audio.waveform[i0], vis_audio.waveform[i1], fract(wf));
}

// Approximate center frequency in Hz for normalized spectrum coordinate `bin_t` in [0, 1],
// matching the audio engine's quadratic FFT bin mapping and active track sample rate.
fn vis_bin_freq(bin_t: f32) -> f32 {
    let sr = max(vis_uniforms.sample_rate, 1.0);
    let max_bin = clamp(round((22000.0 / sr) * 1024.0), f32(VIS_SPECTRUM_LEN + 1u), 512.0);
    let extra = max(max_bin - f32(VIS_SPECTRUM_LEN + 1u), 0.0);
    let k = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let t0 = k / f32(VIS_SPECTRUM_LEN);
    let t1 = (k + 1.0) / f32(VIS_SPECTRUM_LEN);
    let e0 = min(1.0 + k + t0 * t0 * extra, max_bin - 1.0);
    let e1 = min(max(1.0 + (k + 1.0) + t1 * t1 * extra, e0 + 1.0), max_bin);
    return 0.5 * (e0 + e1 - 1.0) * (sr / 1024.0);
}

// Linearly interpolated lookup into `vis_audio.history[128]` at normalized age `t` in [0, 1].
fn vis_sample_history(t: f32) -> vec4<f32> {
    let idx_f = clamp(t, 0.0, 1.0) * f32(VIS_HISTORY_LEN - 1u);
    let i0 = u32(floor(idx_f));
    let i1 = min(i0 + 1u, VIS_HISTORY_LEN - 1u);
    return mix(vis_audio.history[i0], vis_audio.history[i1], fract(idx_f));
}

// Bilinear lookup into `vis_audio.spectrum_history[8192]` at normalized `(bin_t, frame_t)`.
fn vis_sample_spectrum_history(bin_t: f32, frame_t: f32) -> f32 {
    let bf = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0 = u32(floor(bf));
    let b1 = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let fb = fract(bf);

    let rf = clamp(frame_t, 0.0, 1.0) * f32(VIS_HISTORY_LEN - 1u);
    let r0 = u32(floor(rf));
    let r1 = min(r0 + 1u, VIS_HISTORY_LEN - 1u);
    let fr = fract(rf);

    let base0 = r0 * VIS_SPECTRUM_LEN;
    let base1 = r1 * VIS_SPECTRUM_LEN;
    let v0 = mix(
            vis_audio.spectrum_history[base0 + b0],
            vis_audio.spectrum_history[base0 + b1],
            fb,
        );
    let v1 = mix(
            vis_audio.spectrum_history[base1 + b0],
            vis_audio.spectrum_history[base1 + b1],
            fb,
        );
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
    let mx = max(raw.r, max(raw.g, raw.b));
    return select(vec3<f32>(0.14, 0.72, 0.96), raw / mx, mx > 0.05);
}

// Softly vignetted studio surface anchored to the active theme's background.
fn vis_theme_backdrop(uv: vec2<f32>) -> vec3<f32> {
    let c = uv * 2.0 - vec2<f32>(1.0);
    let vig = 1.0 - smoothstep(0.25, 1.55, length(c)) * 0.35;
    let bg = max(vis_uniforms.theme_bg.rgb, vec3<f32>(0.0));
    if vis_is_light() {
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
    let raw = vis_sample_spectrum(bin_t);
    let tilt = mix(1.0, 3.2, clamp(bin_t, 0.0, 1.0));
    return sqrt(clamp(raw * tilt * 2.5, 0.0, 1.0));
}

// Theme-aware glow: adds luminous tint on dark themes, inks/mixes on light themes.
fn vis_glow(base: vec3<f32>, tint: vec3<f32>, amount: f32) -> vec3<f32> {
    let a = max(amount, 0.0);
    if vis_is_light() {
        return mix(base, tint, clamp(a, 0.0, 1.0));
    }
    return base + tint * a;
}

// Interleaved gradient noise dither in [-0.5/255, +0.5/255] to reduce 8-bit dark banding.
fn vis_dither(frag_coord: vec2<f32>) -> f32 {
    let n = fract(52.9829189 * fract(dot(frag_coord, vec2<f32>(0.06711056, 0.00583715))));
    return (n - 0.5) / 255.0;
}
