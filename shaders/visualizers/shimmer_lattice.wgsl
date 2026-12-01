// Shimmer Lattice
// Full-viewport triangular Tonnetz pitch lattice where every vertex is one of
// the 12 pitch classes in `vis_audio.chroma`.
// Upward triangles represent major triads; downward triangles represent minor triads.
// Adapts to dark themes (crystalline glow) and light themes (stained vellum).

const SQRT3: f32          = 1.7320508;
const INV_SQRT3_HALF: f32 = 1.1547005; // 2.0 / sqrt(3)
const SQRT3_HALF: f32     = 0.8660254; // sqrt(3) / 2

fn mod12(n: i32) -> u32 {
    return u32(((n % 12) + 12) % 12);
}

// Tonnetz pitch-class mapping: +1 in q = perfect 5th (+7), +1 in r = major 3rd (+4).
fn tonnetz_pitch(q: i32, r: i32) -> u32 {
    return mod12(q * 7 + r * 4);
}

// Theme-anchored harmonic color sweeping around the circle of fifths.
fn harmonic_color(pitch: u32, centroid: f32) -> vec3<f32> {
    let fifth_pos = f32((pitch * 7u) % 12u) / 12.0;
    let accent    = vis_theme_accent();
    let shift     = (clamp(centroid, 0.0, 1.0) - 0.5) * 1.4 + (fifth_pos - 0.5) * 1.85;
    return clamp(vis_hue_shift(accent, shift), vec3<f32>(0.08), vec3<f32>(1.0));
}

fn lattice_to_cart(q: f32, r: f32) -> vec2<f32> {
    return vec2<f32>(q + 0.5 * r, r * SQRT3_HALF);
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms      = clamp(vis_uniforms.rms, 0.0, 1.5);
    let bass     = clamp(vis_uniforms.bass, 0.0, 1.5);
    let treble   = clamp(vis_uniforms.treble, 0.0, 1.5);
    let centroid = clamp(vis_uniforms.centroid, 0.0, 1.0);
    let activity = smoothstep(0.002, 0.03, rms);
    let kick     = clamp(vis_uniforms.beat_pulse, 0.0, 1.0) * activity;
    let is_light = vis_is_light();

    let p_screen = vis_iso_pos(in.uv);
    let bg       = vis_theme_backdrop(in.uv);

    // Seeded starting lattice offset with seek-locked, silence-halting glide.
    let s_raw    = vis_uniforms.seed * 73.19;
    let seed_off = (vis_hash22(vec2<f32>(s_raw, s_raw * 0.618 + 2.3)) - vec2<f32>(0.5)) * 12.0;
    let scale    = 3.8 - bass * 0.22;
    let px       = vis_px() * scale;
    let drift    = seed_off + vec2<f32>(
        vis_uniforms.progress * 6.0 + vis_uniforms.energy_time * 0.22,
        vis_uniforms.progress * 3.2 + vis_uniforms.energy_time * 0.11,
    );
    let p = p_screen * scale + drift;

    // Skewed triangular grid coordinates (u, v).
    let v  = p.y * INV_SQRT3_HALF;
    let u  = p.x - 0.5 * v;
    let qi = i32(floor(u));
    let ri = i32(floor(v));
    let fu = fract(u);
    let fv = fract(v);

    let is_upper = (fu + fv) > 1.0;

    var q0: i32; var r0: i32;
    var q1: i32; var r1: i32;
    var q2: i32; var r2: i32;
    var w0: f32; var w1: f32; var w2: f32;

    if (!is_upper) {
        q0 = qi;     r0 = ri;
        q1 = qi + 1; r1 = ri;
        q2 = qi;     r2 = ri + 1;
        w0 = 1.0 - fu - fv;
        w1 = fu;
        w2 = fv;
    } else {
        q0 = qi + 1; r0 = ri + 1;
        q1 = qi + 1; r1 = ri;
        q2 = qi;     r2 = ri + 1;
        w0 = fu + fv - 1.0;
        w1 = 1.0 - fv;
        w2 = 1.0 - fu;
    }

    let p0 = tonnetz_pitch(q0, r0);
    let p1 = tonnetz_pitch(q1, r1);
    let p2 = tonnetz_pitch(q2, r2);

    let c0 = clamp(vis_audio.chroma[p0], 0.0, 1.5);
    let c1 = clamp(vis_audio.chroma[p1], 0.0, 1.5);
    let c2 = clamp(vis_audio.chroma[p2], 0.0, 1.5);

    let raw0 = harmonic_color(p0, centroid);
    let raw1 = harmonic_color(p1, centroid);
    let raw2 = harmonic_color(p2, centroid);

    let col0 = select(raw0, max(vec3<f32>(1.0) - raw0 * 0.84, vec3<f32>(0.10)), is_light);
    let col1 = select(raw1, max(vec3<f32>(1.0) - raw1 * 0.84, vec3<f32>(0.10)), is_light);
    let col2 = select(raw2, max(vec3<f32>(1.0) - raw2 * 0.84, vec3<f32>(0.10)), is_light);

    // # Faceted Triad Illumination
    let triad_sync   = pow(max(c0 * c1 * c2, 0.0), 0.3333);
    let triad_avg    = (c0 + c1 + c2) * 0.3333;
    let facet_energy = (triad_sync * 0.72 + triad_avg * 0.35) * activity;

    let facet_tint = (col0 * (c0 * w0 + 0.15) + col1 * (c1 * w1 + 0.15) + col2 * (c2 * w2 + 0.15))
                   / (c0 * w0 + c1 * w1 + c2 * w2 + 0.45);

    let min_w     = min(w0, min(w1, w2));
    let bevel     = smoothstep(0.0, 0.14, min_w) * (0.82 + 0.18 * select(w2 - w1, w1 - w2, is_upper));
    let facet_col = facet_tint * facet_energy * bevel * (0.65 + 0.35 * bass);

    // # Harmonic Interval Edges
    let d_e0 = w0 * SQRT3_HALF;
    let d_e1 = w1 * SQRT3_HALF;
    let d_e2 = w2 * SQRT3_HALF;

    let e0_energy = sqrt(max(c1 * c2, 0.0)) * 0.75 + (c1 + c2) * 0.25;
    let e1_energy = sqrt(max(c2 * c0, 0.0)) * 0.75 + (c2 + c0) * 0.25;
    let e2_energy = sqrt(max(c0 * c1, 0.0)) * 0.75 + (c0 + c1) * 0.25;

    let edge_w = px * (1.35 + bass * 0.9 + kick * 0.8);
    let m_e0   = 1.0 - smoothstep(0.0, edge_w, d_e0);
    let m_e1   = 1.0 - smoothstep(0.0, edge_w, d_e1);
    let m_e2   = 1.0 - smoothstep(0.0, edge_w, d_e2);

    let wire_base = max(m_e0, max(m_e1, m_e2)) * 0.065;
    let edge_col  = mix(col1, col2, 0.5) * m_e0 * e0_energy
                  + mix(col2, col0, 0.5) * m_e1 * e1_energy
                  + mix(col0, col1, 0.5) * m_e2 * e2_energy;

    let edge_core = (m_e0 * e0_energy * e0_energy + m_e1 * e1_energy * e1_energy + m_e2 * e2_energy * e2_energy)
                  * (0.35 + 0.40 * treble + 0.35 * kick);

    // # Pitch-Class Vertices
    let v0_pos = lattice_to_cart(f32(q0), f32(r0));
    let v1_pos = lattice_to_cart(f32(q1), f32(r1));
    let v2_pos = lattice_to_cart(f32(q2), f32(r2));

    let d_v0 = length(p - v0_pos);
    let d_v1 = length(p - v1_pos);
    let d_v2 = length(p - v2_pos);

    let r0_node = 0.035 + c0 * 0.065;
    let r1_node = 0.035 + c1 * 0.065;
    let r2_node = 0.035 + c2 * 0.065;

    let n0 = (1.0 - smoothstep(r0_node - px * 1.5, r0_node + px * 1.5, d_v0)) * c0;
    let n1 = (1.0 - smoothstep(r1_node - px * 1.5, r1_node + px * 1.5, d_v1)) * c1;
    let n2 = (1.0 - smoothstep(r2_node - px * 1.5, r2_node + px * 1.5, d_v2)) * c2;

    let h0 = exp(-d_v0 * d_v0 * 28.0) * c0 * 0.45;
    let h1 = exp(-d_v1 * d_v1 * 28.0) * c1 * 0.45;
    let h2 = exp(-d_v2 * d_v2 * 28.0) * c2 * 0.45;

    let hot_col  = select(vec3<f32>(1.0), vec3<f32>(0.84), is_light);
    let node_col = col0 * (n0 * 1.2 + h0) + col1 * (n1 * 1.2 + h1) + col2 * (n2 * 1.2 + h2)
                 + hot_col * (n0 * n0 + n1 * n1 + n2 * n2) * 0.55;

    // # Polarity-Aware Composite
    if (is_light) {
        let wire_ink  = vec3<f32>(0.36, 0.38, 0.44) * (wire_base * 2.2);
        let total_ink = wire_ink + facet_col * 0.52 + (edge_col * 0.85 + hot_col * edge_core * 0.65 + node_col * 0.85) * activity;
        let mapped    = vis_tonemap(total_ink, 0.38);
        return vec4<f32>(clamp(bg - mapped, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    let wire_col  = vec3<f32>(0.18, 0.24, 0.30) * wire_base;
    let final_col = bg + wire_col + facet_col + (edge_col * 0.95 + hot_col * edge_core + node_col) * activity;
    return vec4<f32>(vis_tonemap(final_col, 0.30), 1.0);
}
