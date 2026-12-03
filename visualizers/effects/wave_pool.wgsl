// Wave Pool
// Topographic rendering of a reflecting acoustic tank.
// Combines a centered bass anchor, a counter-orbiting mid-range dipole,
// and phase-locked wall rebounds rendered as nested iso-height contours.
// `vis_uniforms.seed` varies orbit tilt/angle, direction, eccentricity,
// wavelengths, reflectivity, and contour density per track,
// while B-spline history drives smooth wave continuity and flux, flatness,
// treble, and beat phase animate contour light and crest glow.
// Adapts to dark themes (luminous contours) and light themes (cartographic ink),
// anchored to the active accent hue.

// Cubic B-spline history lookup for smooth finite-difference gradients.
fn sample_history_smooth(age_t: f32) -> vec4<f32> {
    let max_idx = i32(VIS_HISTORY_LEN - 1u);
    let af = clamp(age_t, 0.0, 1.0) * f32(max_idx);
    let i = i32(floor(af));
    let t = fract(af);
    let t2 = t * t;
    let t3 = t2 * t;

    let h0 = vis_audio.history[u32(clamp(i - 1, 0, max_idx))];
    let h1 = vis_audio.history[u32(clamp(i, 0, max_idx))];
    let h2 = vis_audio.history[u32(clamp(i + 1, 0, max_idx))];
    let h3 = vis_audio.history[u32(clamp(i + 2, 0, max_idx))];

    let w0 = (1.0 - 3.0 * t + 3.0 * t2 - t3) / 6.0;
    let w1 = (4.0 - 6.0 * t2 + 3.0 * t3) / 6.0;
    let w2 = (1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3) / 6.0;
    let w3 = t3 / 6.0;

    return h0 * w0 + h1 * w1 + h2 * w2 + h3 * w3;
}

fn wave_params(
    r: f32,
    speed: f32,
    freq: f32,
    phase_speed: f32,
    decay: f32,
    band: u32,
) -> vec2<f32> {
    let age_t = r * speed;
    if age_t >= 1.0 {
        return vec2<f32>(0.0, 0.0);
    }

    let h = sample_history_smooth(age_t);
    let amp = select(h.x, h.y, band == 1u);

    // Smooth compression keeps quiet passages legible without flattening loud hits.
    let swell = pow(clamp(amp, 0.0, 1.8), 0.78);
    let core_fade = smoothstep(0.0, 0.08, r);
    let tail_fade = smoothstep(1.0, 0.72, age_t);
    let env = swell * exp(-r * decay) * core_fade * tail_fade;
    let phase = r * freq - vis_uniforms.energy_time * phase_speed;
    return vec2<f32>(env, phase);
}

struct WaveConfig {
    e_mid1: vec2<f32>,
    e_mid2: vec2<f32>,
    bounds: vec2<f32>,
    bass_freq: f32,
    mid_freq: f32,
    refl: f32,
    coupling: f32,
    activity: f32,
}

// Phase-locked wall reflections with taut nonlinear coupling.
fn reflected_emitter(
    p: vec2<f32>,
    e: vec2<f32>,
    bounds: vec2<f32>,
    speed: f32,
    freq: f32,
    phase_speed: f32,
    decay: f32,
    refl: f32,
    coupling: f32,
    band: u32,
) -> f32 {
    let d_wp = wave_params(length(p - e), speed, freq, phase_speed, decay, band);

    let e_left = vec2<f32>(-2.0 * bounds.x - e.x, e.y);
    let e_right = vec2<f32>(2.0 * bounds.x - e.x, e.y);
    let e_top = vec2<f32>(e.x, 2.0 * bounds.y - e.y);
    let e_bottom = vec2<f32>(e.x, -2.0 * bounds.y - e.y);

    let l_wp = wave_params(length(p - e_left), speed, freq, phase_speed, decay, band);
    let r_wp = wave_params(length(p - e_right), speed, freq, phase_speed, decay, band);
    let t_wp = wave_params(length(p - e_top), speed, freq, phase_speed, decay, band);
    let b_wp = wave_params(length(p - e_bottom), speed, freq, phase_speed, decay, band);

    let h_dir_raw = d_wp.x * cos(d_wp.y);
    let h_ref_raw =
        (l_wp.x * cos(l_wp.y) + r_wp.x * cos(r_wp.y) + t_wp.x * cos(t_wp.y) + b_wp.x * cos(b_wp.y))
        * refl;

    let h_dir = d_wp.x * cos(d_wp.y + h_ref_raw * coupling);
    let h_ref =
        (l_wp.x * cos(l_wp.y + h_dir_raw * coupling) + r_wp.x * cos(r_wp.y + h_dir_raw * coupling)
            + t_wp.x * cos(t_wp.y + h_dir_raw * coupling)
            + b_wp.x * cos(b_wp.y + h_dir_raw * coupling)) * refl;

    return h_dir + h_ref;
}

// Centered bass anchor paired with two symmetric orbiting mid-range emitters.
fn wave_height(p: vec2<f32>, cfg: WaveConfig) -> f32 {
    let w_b = reflected_emitter(
            p,
            vec2<f32>(0.0, 0.0),
            cfg.bounds,
            0.28,
            cfg.bass_freq,
            7.5,
            0.20,
            cfg.refl,
            cfg.coupling,
            0u,
        ) * 1.15;
    let w_m1 = reflected_emitter(
            p,
            cfg.e_mid1,
            cfg.bounds,
            0.34,
            cfg.mid_freq,
            11.0,
            0.30,
            cfg.refl,
            cfg.coupling,
            1u,
        ) * 0.62;
    let w_m2 = reflected_emitter(
            p,
            cfg.e_mid2,
            cfg.bounds,
            0.34,
            cfg.mid_freq,
            11.0,
            0.30,
            cfg.refl,
            cfg.coupling,
            1u,
        ) * 0.62;

    return (w_b + w_m1 + w_m2) * cfg.activity;
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms = clamp(vis_uniforms.rms, 0.0, 1.5);
    let treble = clamp(vis_uniforms.treble, 0.0, 1.5);
    let centroid = clamp(vis_uniforms.centroid, 0.0, 1.0);
    let flatness = clamp(vis_uniforms.flatness, 0.0, 1.0);
    let flux = clamp(vis_uniforms.flux, 0.0, 1.0);
    let energy_smooth = clamp(vis_uniforms.energy_smooth, 0.0, 1.0);
    let activity = smoothstep(0.002, 0.03, rms);
    let kick = clamp(vis_uniforms.beat_pulse, 0.0, 1.0) * activity;
    let beat_breath =
        pow(1.0 - vis_uniforms.beat_phase, 2.5) * smoothstep(0.01, 0.12, energy_smooth) * activity;
    let is_light = vis_is_light();

    // Per-track centered dipole angles and tank acoustics from seed.
    let s_raw = vis_uniforms.seed * 83.47;
    let seed_ang = vis_hash11(s_raw + 3.1) * VIS_TAU;
    let seed_dir = select(-1.0, 1.0, vis_hash11(s_raw + 11.7) > 0.5);
    let seed_tilt = (vis_hash11(s_raw + 37.9) - 0.5) * VIS_PI;
    let seed_ecc = mix(0.78, 1.20, vis_hash11(s_raw + 49.2));
    let seed_orbit = mix(0.38, 0.50, vis_hash11(s_raw + 55.6));
    let seed_freq_scale = mix(0.86, 1.20, vis_hash11(s_raw + 61.8));
    let seed_refl = mix(0.44, 0.66, vis_hash11(s_raw + 73.5));
    let seed_coupling = mix(0.36, 0.56, vis_hash11(s_raw + 81.1));
    let seed_spacing = mix(0.095, 0.132, vis_hash11(s_raw + 89.3));

    let bounds = vis_bounds();
    let p = vis_iso_pos(in.uv);
    let px = vis_px();
    let bg = vis_theme_backdrop(in.uv);

    let ang = seed_ang + seed_dir * (vis_uniforms.progress * 4.0 + vis_uniforms.energy_time * 0.24);
    let orbit_unit = vis_rot2(seed_tilt)
        * vec2<f32>(cos(ang) * seed_ecc, sin(ang) / sqrt(seed_ecc));
    let e_mid1 = orbit_unit * vec2<f32>(bounds.x * seed_orbit, bounds.y * (seed_orbit * 0.91));
    let e_mid2 = -e_mid1;

    let cfg = WaveConfig(
            e_mid1,
            e_mid2,
            bounds,
            8.5 * seed_freq_scale,
            13.5 * seed_freq_scale,
            seed_refl,
            seed_coupling,
            activity,
        );

    // # Wave Field & Gradient
    let eps = 0.007;
    let h_c = wave_height(p, cfg);
    let h_r = wave_height(p + vec2<f32>(eps, 0.0), cfg);
    let h_l = wave_height(p + vec2<f32>(-eps, 0.0), cfg);
    let h_u = wave_height(p + vec2<f32>(0.0, eps), cfg);
    let h_d = wave_height(p + vec2<f32>(0.0, -eps), cfg);

    let grad = vec2<f32>(h_r - h_l, h_u - h_d) / (2.0 * eps);
    let grad_mag = max(length(grad), 0.14);

    // # Theme-Anchored Topographic Palette
    let accent = vis_theme_accent();
    let trough_col = clamp(
            mix(accent, vis_hue_shift(accent, -0.35), centroid),
            vec3<f32>(0.08),
            vec3<f32>(1.0),
        );
    let crest_warm = clamp(vis_hue_shift(accent, 2.25), vec3<f32>(0.08), vec3<f32>(1.0));
    let crest_cool = clamp(vis_hue_shift(accent, -1.15), vec3<f32>(0.08), vec3<f32>(1.0));
    let crest_col = mix(crest_warm, crest_cool, centroid);
    let peak_col = mix(
            mix(crest_col, vec3<f32>(1.00, 0.92, 0.65), 0.55),
            mix(crest_col, vec3<f32>(0.90, 0.99, 1.00), 0.65),
            centroid,
        );

    // # Iso-Height Contours & Elevation Bands
    let spacing = seed_spacing;
    let phase = h_c / spacing;
    let dist_to_line = abs(fract(phase + 0.5) - 0.5) * spacing / grad_mag;

    let line_w = px * (1.55 + 0.25 * beat_breath);
    let contour_core = 1.0 - smoothstep(line_w * 0.35, line_w * 1.25, dist_to_line);
    let contour_halo = exp(-dist_to_line / max(px * (4.2 + flatness * 1.4), 1e-5))
        * (0.24 + 0.12 * treble + 0.16 * flux);

    let abs_h = abs(h_c);
    let is_crest = smoothstep(-0.04, 0.04, h_c);
    let line_tint = mix(
            trough_col,
            mix(crest_col, peak_col, smoothstep(0.28, 0.90, h_c)),
            is_crest,
        );
    let contour_vis = smoothstep(0.02, 0.10, abs_h) * (0.58 + 0.85 * clamp(abs_h, 0.0, 1.2));

    let band_level = floor(abs_h / spacing) * spacing;
    let band_fill = clamp(band_level * 0.18, 0.0, 0.26);

    let nodal_dist = abs(h_c) / grad_mag;
    let nodal =
        (1.0 - smoothstep(px * 0.45, px * 1.5, nodal_dist)) * smoothstep(0.20, 1.0, grad_mag)
        * (0.45 + 0.16 * beat_breath) * activity;

    let peak_glow = smoothstep(0.45, 1.25, h_c)
        * (0.32 + 0.28 * kick + 0.24 * flux + 0.14 * beat_breath);

    // # Polarity-Aware Composite
    if is_light {
        let trough_dye = max(vec3<f32>(1.0) - trough_col * 0.86, vec3<f32>(0.10));
        let crest_dye = max(vec3<f32>(1.0) - crest_col * 0.86, vec3<f32>(0.10));
        let deep_ink = vec3<f32>(0.84);
        let nodal_ink = vec3<f32>(0.36, 0.38, 0.44);

        let dye = mix(
                trough_dye,
                mix(crest_dye, deep_ink, smoothstep(0.35, 1.05, h_c) * 0.45),
                is_crest,
            );

        var ink = dye * (band_fill * 0.55);
        ink += nodal_ink * (nodal * 0.65);
        ink += dye * ((contour_core * 0.95 + contour_halo * 0.55) * contour_vis);
        ink += mix(crest_dye, deep_ink, 0.35) * (peak_glow * 0.45);

        let mapped_ink = vis_tonemap(ink, 0.35);
        return vec4<f32>(clamp(bg - mapped_ink, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    let nodal_col = mix(vec3<f32>(0.16, 0.24, 0.38), trough_col, 0.22);

    var col = bg;
    col += line_tint * band_fill;
    col += nodal_col * nodal;
    col += line_tint * ((contour_core + contour_halo) * contour_vis);
    col += peak_col * peak_glow;

    return vec4<f32>(vis_tonemap(col, 0.22) + vis_dither(in.position.xy), 1.0);
}
