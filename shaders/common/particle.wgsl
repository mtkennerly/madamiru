// Particle system (opt-in via `// @vis particles` or `// @vis particles: <count>`).
// Unlocks:
// - `vis_particles`: persistent read-write storage buffer of `VisParticle` elements.
// - `vis_particle_count()`: returns the active particle count for this shader.
// - A compute pass entry point `sim` with `@workgroup_size(64)` that runs before the render pass,
//   which must be defined in the consuming shader.
// - A particle render pipeline with additive blending (dark mode) or alpha blending (light mode).

struct VisParticle {
    // Position in [-1, 1]^2 (Y-down, stretched by aspect ratio; see `vis_iso_to_particle`).
    pos: vec2<f32>,
    // Velocity (or arbitrary 2D simulation state).
    vel: vec2<f32>,
    // Linear RGBA (`a <= 0.0` hides/culls the particle; see `vis_particle_default_color`).
    color: vec4<f32>,
    // Arbitrary user-defined simulation state.
    state: vec4<f32>,
}

// Particle buffer lives in bind group 1,
// so `sim` can read group 0 alongside it.
@group(1) @binding(0)
var<storage, read_write> vis_particles: array<VisParticle>;

// Active number of particles allocated for this shader.
fn vis_particle_count() -> u32 {
    return arrayLength(&vis_particles);
}

// # Particle helpers and entry points.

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

// Theme-aware default particle RGB (white on dark themes, theme foreground on light themes).
fn vis_particle_default_color() -> vec3<f32> {
    return select(vec3<f32>(1.0), max(vis_uniforms.theme_fg.rgb, vec3<f32>(0.0)), vis_is_light());
}

struct VisParticleVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vis_particle_vs_main(
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
) -> VisParticleVertexOutput {
    var out: VisParticleVertexOutput;
    if (color.a <= 0.0) {
        // Cull invisible particles outside clip space.
        out.position = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    } else {
        out.position = vec4<f32>(pos.x, -pos.y, 0.0, 1.0);
    }
    out.color = color;
    return out;
}

@fragment
fn vis_particle_fs_main(in: VisParticleVertexOutput) -> @location(0) vec4<f32> {
    let a = clamp(in.color.a, 0.0, 1.0);
    return vec4<f32>(max(in.color.rgb, vec3<f32>(0.0)), a);
}
