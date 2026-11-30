// Tectonic Mosaic
// Exact-distance 2-pass Voronoi mosaic driven by propagating seismic waves.
// Calm tracks stay sculptural and restrained;
// heavy tracks unlock sharp shockwave fronts, radial and tangential plate wrenching,
// smoothed bass recoil, and wide glowing fault seams.
// Spatial frequency mapping: center = bass, mid-ring = mids, outer = highs.

// 4-frame smoothed spectrum lookup for punchy response without 60 Hz strobing.
fn sample_spectrum_4(bin_t: f32) -> f32 {
    let bf = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0 = u32(floor(bf));
    let b1 = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let f  = fract(bf);

    var acc = 0.0;
    for (var frame: u32 = 0u; frame < 4u; frame = frame + 1u) {
        let base = frame * VIS_SPECTRUM_LEN;
        acc += mix(vis_spectrum_history[base + b0], vis_spectrum_history[base + b1], f);
    }
    return acc * 0.25;
}

fn sample_chroma(t: f32) -> f32 {
    let cf = fract(t) * 12.0;
    let i0 = u32(floor(cf)) % 12u;
    let i1 = (i0 + 1u) % 12u;
    return mix(vis_chroma[i0], vis_chroma[i1], fract(cf));
}

// Returns vec2(wave_swell, shockwave_front) at a grid position.
fn seismic_wave(grid_pos: vec2<f32>, scale: f32) -> vec2<f32> {
    let r     = length(grid_pos) / scale;
    let age_t = r * 0.34;
    if (age_t >= 1.0) {
        return vec2<f32>(0.0);
    }

    let h_now  = vis_sample_history(age_t);
    let h_prev = vis_sample_history(min(age_t + 0.045, 1.0));

    let p_now  = h_now.x  * 0.95 + h_now.w  * 0.55;
    let p_prev = h_prev.x * 0.95 + h_prev.w * 0.55;

    let fade  = smoothstep(1.0, 0.68, age_t) * exp(-r * 0.20);
    let swell = pow(clamp(p_now * 1.15, 0.0, 1.6), 1.25) * fade;
    let front = clamp((p_now - p_prev) * 2.8, 0.0, 1.8) * fade;

    return vec2<f32>(swell, front);
}

// Tectonic seed position with tempo-paced roam, radial shove, and tangential wrench.
fn cell_point(
    cell_id: vec2<f32>,
    seed_vec: vec2<f32>,
    timeline: f32,
    motion_amp: f32,
    heavy: f32,
    scale: f32,
) -> vec2<f32> {
    let h     = vis_hash22(cell_id + seed_vec);
    let h2    = vis_hash22(cell_id + seed_vec + vec2<f32>(37.1, 19.7));
    let phase = h * VIS_TAU;
    let dir   = select(-1.0, 1.0, h2.x > 0.5);

    let spd_x = (0.55 + h.x * 0.65) * dir;
    let spd_y = (0.60 + h.y * 0.60) * -dir;

    let reach    = 0.16 + 0.14 * motion_amp;
    let base_off = vec2<f32>(
        sin(timeline * spd_x + phase.x) * reach,
        cos(timeline * spd_y + phase.y) * reach,
    );

    let center_pos = cell_id + vec2<f32>(0.5);
    let dist       = length(center_pos);
    let radial_dir = select(vec2<f32>(0.0), center_pos / dist, dist > 1e-4);
    let tang_dir   = vec2<f32>(-radial_dir.y, radial_dir.x) * dir;

    let sw        = seismic_wave(center_pos, scale);
    let push_gain = 0.24 + 0.16 * heavy;
    let shove     = radial_dir * (sw.x * push_gain + sw.y * (0.14 + 0.14 * heavy));
    let wrench    = tang_dir   * (sw.y * (0.08 + 0.12 * heavy));

    return clamp(vec2<f32>(0.5) + base_off + shove + wrench, vec2<f32>(0.02), vec2<f32>(0.98));
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms           = clamp(vis_uniforms.rms, 0.0, 1.5);
    let treble        = clamp(vis_uniforms.treble, 0.0, 1.5);
    let centroid      = clamp(vis_uniforms.centroid, 0.0, 1.0);
    let energy_smooth = clamp(vis_uniforms.energy_smooth, 0.0, 1.0);
    let activity      = smoothstep(0.002, 0.03, rms);
    let is_light      = vis_is_light();

    let motion_amp = smoothstep(0.005, 0.16, energy_smooth);
    let heavy      = smoothstep(0.06, 0.26, energy_smooth);

    let seed_vec = vis_hash22(vec2<f32>(vis_uniforms.seed * 89.13, vis_uniforms.seed * 53.71 + 4.2)) * 64.0;

    let bounds = vis_bounds();
    var p      = vis_iso_pos(in.uv);

    // Subtle smoothed bass recoil on heavy hits.
    let center_bass = vis_smooth_bands().x;
    let recoil      = 1.0 - clamp(center_bass, 0.0, 1.2) * (0.025 + 0.045 * heavy);
    p *= recoil;

    let scale   = 3.2;
    let px      = vis_px() * scale;
    let uv_grid = p * scale;
    let cell_n  = floor(uv_grid);
    let cell_f  = fract(uv_grid);

    let timeline = vis_uniforms.progress * 26.0 + vis_uniforms.energy_time * (1.10 + 0.55 * heavy);

    // # Pass 1: Closest Tectonic Plate
    var min_dist_sq = 100.0;
    var best_r      = vec2<f32>(0.0);
    var best_cell   = vec2<f32>(0.0);

    for (var j: i32 = -1; j <= 1; j = j + 1) {
        for (var i: i32 = -1; i <= 1; i = i + 1) {
            let neighbor = vec2<f32>(f32(i), f32(j));
            let cid      = cell_n + neighbor;
            let pt       = cell_point(cid, seed_vec, timeline, motion_amp, heavy, scale);
            let r        = neighbor + pt - cell_f;
            let d2       = dot(r, r);
            if (d2 < min_dist_sq) {
                min_dist_sq = d2;
                best_r      = r;
                best_cell   = cid;
            }
        }
    }

    // # Pass 2: Exact Perpendicular Distance to Nearest Fault Seam
    var edge_dist = 100.0;
    for (var j: i32 = -1; j <= 1; j = j + 1) {
        for (var i: i32 = -1; i <= 1; i = i + 1) {
            let neighbor = vec2<f32>(f32(i), f32(j));
            let cid      = cell_n + neighbor;
            let pt       = cell_point(cid, seed_vec, timeline, motion_amp, heavy, scale);
            let r        = neighbor + pt - cell_f;
            let diff     = r - best_r;
            if (dot(diff, diff) > 1e-5) {
                let d_bisector = dot(0.5 * (best_r + r), normalize(diff));
                edge_dist = min(edge_dist, d_bisector);
            }
        }
    }

    // # Spatial Frequency & Seismic Energy
    let plate_hash = vis_hash22(best_cell + seed_vec);
    let plate_pos  = (best_cell + vec2<f32>(0.5)) / scale;
    let plate_r    = length(plate_pos);
    let radial_t   = clamp(plate_r / 1.45, 0.0, 1.0);

    let bin_t      = clamp(pow(radial_t, 1.25) * 0.72 + (plate_hash.x - 0.5) * 0.08, 0.0, 0.85);
    let eq_boost   = mix(1.0, 2.8, radial_t);
    let plate_spec = sample_spectrum_4(bin_t) * eq_boost;

    let ang_t      = fract(atan2(plate_pos.y, plate_pos.x) / VIS_TAU + 0.5);
    let plate_note = clamp(sample_chroma(ang_t), 0.0, 1.2);

    let sw_here    = seismic_wave(best_cell + vec2<f32>(0.5), scale);
    let wave_here  = sw_here.x;
    let front_here = sw_here.y;

    let raw_e        = plate_spec * 0.68 + wave_here * 0.45 + front_here * 0.65 + plate_note * 0.20 * motion_amp;
    let plate_energy = smoothstep(0.08, 0.82, raw_e) * (1.25 + 0.45 * heavy) * activity;

    // # Theme-Anchored Palette
    let pitch_shift = select(0.0, vis_uniforms.dominant_pitch / 12.0, vis_uniforms.dominant_pitch >= 0.0);
    let hue_mix     = clamp(centroid * 0.78 + pitch_shift * 0.22, 0.0, 1.0);
    let accent      = vis_theme_accent();

    let seam_warm = clamp(vis_hue_shift(accent,  2.35), vec3<f32>(0.08), vec3<f32>(1.0));
    let seam_cool = clamp(vis_hue_shift(accent, -0.95), vec3<f32>(0.08), vec3<f32>(1.0));
    let seam_base = mix(seam_warm, seam_cool, hue_mix);
    let seam_alt  = clamp(vis_hue_shift(seam_base, 0.68), vec3<f32>(0.08), vec3<f32>(1.0));
    let seam_hot  = mix(
        mix(seam_base, vec3<f32>(1.00, 0.92, 0.56), 0.58),
        mix(seam_cool, vec3<f32>(0.92, 0.99, 1.00), 0.68),
        hue_mix,
    );

    let radial_dir  = select(vec2<f32>(0.0, 1.0), plate_pos / plate_r, plate_r > 1e-4);
    let tilt_dir    = normalize(mix(
        vec2<f32>(plate_hash.x - 0.5, plate_hash.y - 0.5) + vec2<f32>(0.001),
        radial_dir,
        clamp(wave_here * 0.65 + front_here * 0.85, 0.0, 0.95),
    ));
    let facet_light = clamp(dot(best_r, tilt_dir) * 0.65 + 0.5, 0.0, 1.0);
    let plate_tint  = mix(seam_base, seam_alt, radial_t);

    let bevel_band = smoothstep(0.095, 0.018, edge_dist) * smoothstep(0.006, 0.024, edge_dist);
    let bevel_heat = 0.06 + 0.30 * plate_energy + front_here * (0.45 + 0.35 * heavy) + 0.18 * treble * radial_t;
    let local_heat = clamp(0.10 + plate_energy * 0.68 + wave_here * 0.75 + front_here * (0.95 + 0.55 * heavy), 0.0, 2.2);

    let seam_w    = px * (1.25 + local_heat * (0.85 + 0.65 * heavy) + front_here * 1.45 * heavy);
    let seam_core = 1.0 - smoothstep(seam_w * 0.35, seam_w * 1.45, edge_dist);
    let seam_glow = exp(-edge_dist / max(px * (7.5 + 5.0 * heavy), 0.025)) * (0.10 + local_heat * (0.38 + 0.22 * heavy));
    let groove    = smoothstep(0.0, 0.048, edge_dist);
    let r_norm    = length(p / bounds);

    // # Polarity-Aware Composite
    if (is_light) {
        let bg         = vis_theme_backdrop(in.uv);
        let stone_hi   = bg;
        let stone_lo   = bg * 0.86;
        let plate_dye  = max(vec3<f32>(1.0) - plate_tint * 0.85, vec3<f32>(0.10));
        let deep_ink   = vec3<f32>(0.84);

        var slab = mix(stone_lo, stone_hi, facet_light * (0.55 + 0.45 * (1.0 - plate_energy * 0.35)));
        slab    -= plate_dye * (plate_energy * (0.14 + 0.10 * heavy) * (0.45 + 0.55 * facet_light));
        slab    -= plate_dye * (bevel_band * bevel_heat * 0.32 * activity);

        let seam_ink = (plate_dye * (seam_core * (0.36 + local_heat * 0.72) + seam_glow * 0.55)
                      + deep_ink  * (seam_core * smoothstep(0.55, 1.55, local_heat) * 0.52))
                     * (0.24 + 0.76 * activity);

        let carved = mix(slab * 0.84, slab, groove);
        let col    = clamp(carved - vis_tonemap(seam_ink, 0.35), vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(col, 1.0);
    }

    let bg        = vis_theme_backdrop(in.uv);
    let slab_dark = mix(bg, vec3<f32>(0.012, 0.022, 0.034), hue_mix * 0.35);
    let slab_lit  = mix(vec3<f32>(0.085, 0.068, 0.125), vec3<f32>(0.044, 0.120, 0.162), hue_mix);

    var slab_col = mix(slab_dark, slab_lit, facet_light * (0.40 + 0.60 * plate_energy));
    slab_col    += plate_tint * (plate_energy * (0.28 + 0.18 * heavy) * (0.35 + 0.65 * facet_light));
    slab_col    += plate_tint * (bevel_band * bevel_heat * activity);

    let magma = (plate_tint * (seam_core * (0.30 + local_heat * 0.95) + seam_glow)
               + seam_hot   * (seam_core * smoothstep(0.55, 1.55, local_heat) * (0.85 + 0.45 * heavy)))
              * (0.16 + 0.84 * activity);

    var col = slab_col * (0.38 + 0.62 * groove) + magma;
    col    *= 1.0 - 0.18 * smoothstep(0.55, 1.45, r_norm);

    return vec4<f32>(vis_tonemap(col, 0.25), 1.0);
}
