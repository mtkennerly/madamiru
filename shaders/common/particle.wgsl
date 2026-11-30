// Particle system (opt-in via `// @vis: particles` on its own line).
// Unlocks:
// - `vis_particle_frame_counter`: per-frame counter uniform (independent of `history_frame`).
// - `vis_particles`: persistent read-write buffer (xy = Y-down clip pos in [-1, 1]^2, zw = state).
// - A compute pass entry point `sim` with `@workgroup_size(64)` that runs before the render pass,
//   which must be defined in the consuming shader.
// - A particle render pipeline with additive blending (dark mode) or alpha blending (light mode).
//
// `VIS_PARTICLE_COUNT` is fixed at 200000.
// Each particle is a vec4<f32>:
// - x, y: position in [-1, 1]^2 (Y-down, stretched by aspect ratio; see `vis_iso_to_particle`)
// - z: brightness / opacity in [0, 1]
// - w: user-defined state (e.g., seed, velocity, packed state)

const VIS_PARTICLE_COUNT: u32 = 200000u;

// Particle resources live in bind group 1,
// so `sim` can read group 0 alongside them.
@group(1) @binding(0)
var<storage, read_write> vis_particles: array<vec4<f32>, VIS_PARTICLE_COUNT>;

// Per-frame counter for RNG seeding (independent of `history_frame`).
// Rust increments this each frame before submitting the compute pass.
@group(1) @binding(1)
var<uniform> vis_particle_frame_counter: u32;

// # Particle entry points.

// Convert centered, Y-up isotropic coordinates (matching `vis_iso_pos`)
// to particle buffer coordinates ([-1, 1]^2, Y-down).
fn vis_iso_to_particle(iso: vec2<f32>) -> vec2<f32> {
    let b = vis_bounds();
    return vec2<f32>(iso.x / b.x, -iso.y / b.y);
}

// Convert particle buffer coordinates ([-1, 1]^2, Y-down)
// to centered, Y-up isotropic coordinates (matching `vis_iso_pos`).
fn vis_particle_to_iso(p: vec2<f32>) -> vec2<f32> {
    let b = vis_bounds();
    return vec2<f32>(p.x * b.x, -p.y * b.y);
}

struct VisParticleVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) pstate: vec4<f32>,
}

@vertex
fn vis_particle_vs_main(@location(0) p: vec4<f32>) -> VisParticleVertexOutput {
    var out: VisParticleVertexOutput;
    out.position = vec4<f32>(p.x, -p.y, 0.0, 1.0);
    out.pstate = p;
    return out;
}

@fragment
fn vis_particle_fs_main(in: VisParticleVertexOutput) -> @location(0) vec4<f32> {
    let lum = clamp(in.pstate.z, 0.0, 1.0);
    if (vis_is_light()) {
        return vec4<f32>(vis_uniforms.theme_fg.rgb, min(lum * 0.80, 1.0));
    }
    return vec4<f32>(vec3<f32>(1.0), lum);
}
