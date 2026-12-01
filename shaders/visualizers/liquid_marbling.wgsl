// Liquid Marbling
// Full-frame interconnected watercolor and tie-dye currents.
// Asynchronous, anisotropic eddies shift which regions expand, pinch, or shear
// on each hit, while `vis_uniforms.seed` varies zoom, pleat density, and
// color harmony per track while staying deterministic on seek.
// Adapts to dark themes (jewel-tone washes) and light themes (watercolor on paper).

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);

    let a = vis_hash22(i + vec2<f32>(0.0, 0.0)).x;
    let b = vis_hash22(i + vec2<f32>(1.0, 0.0)).x;
    let c = vis_hash22(i + vec2<f32>(0.0, 1.0)).x;
    let d = vis_hash22(i + vec2<f32>(1.0, 1.0)).x;

    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm4(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.5;
    let rot = vis_rot2(0.62);
    for(var i: u32 = 0u; i < 4u; i = i + 1u) {
        val += amp * vnoise(p);
        p = rot * p * 2.04 + vec2<f32>(17.3, 9.2);
        amp *= 0.5;
    }
    return val;
}

// Anisotropic fluid eddy: twists continuously while stretching along a rotating axis.
fn apply_eddy(
    p: vec2<f32>,
    center: vec2<f32>,
    cum_twist: f32,
    push_amp: f32,
    shear_amp: f32,
    axis_ang: f32,
    radius: f32,
) -> vec2<f32> {
    let d = p - center;
    let r2 = dot(d, d);
    let fall = exp(-r2 / max(radius * radius, 0.08));

    let d_loc = vis_rot2(axis_ang) * d;
    let sx = 1.0 - (push_amp + shear_amp) * fall;
    let sy = 1.0 - (push_amp - shear_amp) * fall;
    let d_str = vec2<f32>(d_loc.x * sx, d_loc.y * sy);

    let d_rot = vis_rot2(cum_twist * fall - axis_ang) * d_str;
    return center + d_rot;
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms = clamp(vis_uniforms.rms, 0.0, 1.5);
    let flux = clamp(vis_uniforms.flux, 0.0, 1.0);
    let energy_smooth = clamp(vis_uniforms.energy_smooth, 0.0, 1.0);
    let activity = smoothstep(0.002, 0.025, rms);
    let kick = clamp(vis_uniforms.beat_pulse, 0.0, 1.0) * activity;
    let is_light = vis_is_light();

    let sb = vis_smooth_bands();
    let s_bass = clamp(pow(sb.x * 2.5, 0.74), 0.0, 1.35) * activity;
    let s_mids = clamp(pow(sb.y * 3.4, 0.74), 0.0, 1.35) * activity;
    let s_treble = clamp(pow(sb.z * 4.8, 0.74), 0.0, 1.35) * activity;

    // Per-track visual identity from seed.
    let s_raw = vis_uniforms.seed * 97.31;
    let seed_vec = vis_hash22(vec2<f32>(s_raw, s_raw * 0.618 + 3.7));
    let seed_pal = vis_hash11(s_raw + 11.4);
    let seed_angle = vis_hash11(s_raw + 27.9) * VIS_TAU;
    let seed_phase = vis_hash11(s_raw + 43.2) * VIS_TAU;
    let seed_zoom = mix(1.12, 1.68, vis_hash11(s_raw + 59.1));
    let seed_pleat = mix(1.70, 2.55, vis_hash11(s_raw + 71.8));
    let seed_spread = mix(0.14, 0.36, vis_hash11(s_raw + 83.5));
    let seed_rad = mix(0.82, 1.18, vis_hash11(s_raw + 91.2));
    let seed_pos = (seed_vec - vec2<f32>(0.5)) * 18.0;

    let bounds = vis_bounds();
    let p = vis_iso_pos(in.uv);
    let bg = vis_theme_backdrop(in.uv);

    let seek_phase = vis_uniforms.progress * 20.0;
    let t_flow = seek_phase * 0.50 + vis_uniforms.energy_time * 0.52
        + vis_uniforms.bass_time * 0.48;
    let t_swirl = seek_phase * 0.42 + vis_uniforms.energy_time * 0.68
        + vis_uniforms.mid_time * 0.52;
    let t_grain = seek_phase * 0.30 + vis_uniforms.energy_time * 0.45
        + vis_uniforms.treble_time * 0.36;

    // # Four Asynchronous Anisotropic Eddies
    var p_warp = p;

    let b_focus0 = 0.55 + 0.45 * sin(vis_uniforms.bass_time * 0.95 + seed_phase);
    let b_focus1 = 0.55 + 0.45 * cos(vis_uniforms.bass_time * 0.78 - seed_phase * 1.2);
    let b_sign0 = sin(vis_uniforms.bass_time * 0.52 + seed_phase * 0.6);
    let b_sign1 = cos(vis_uniforms.bass_time * 0.47 + seed_phase * 1.4);

    let e0 = vec2<f32>(
            sin(t_flow * 0.29 + 0.4 + seed_phase) * bounds.x * 0.58,
            cos(t_flow * 0.24 + 1.1 + seed_phase * 0.7) * bounds.y * 0.52,
        );
    let e1 = vec2<f32>(
            cos(t_flow * 0.26 + 3.2 - seed_phase) * bounds.x * 0.56,
            sin(t_flow * 0.31 + 2.5 + seed_phase * 1.3) * bounds.y * 0.54,
        );
    let bass_hit = 0.17 * s_bass + 0.16 * kick;
    let bass_twist = 1.45 * sin(t_flow * 0.38 + seed_phase) + vis_uniforms.bass_time * 0.22;

    p_warp = apply_eddy(
            p_warp,
            e0,
            bass_twist,
            bass_hit * b_focus0 * (0.45 + 0.55 * b_sign0),
            bass_hit * (0.65 * cos(vis_uniforms.bass_time * 0.83 + seed_phase)),
            t_flow * 0.45 + seed_angle,
            0.92 * seed_rad,
        );
    p_warp = apply_eddy(
            p_warp,
            e1,
            -bass_twist * 0.92,
            bass_hit * b_focus1 * (0.45 - 0.55 * b_sign1),
            bass_hit * (0.65 * sin(vis_uniforms.bass_time * 0.71 - seed_phase)),
            -t_flow * 0.39 + seed_angle * 0.7,
            0.88 * seed_rad,
        );

    let m_focus2 = 0.50 + 0.50 * sin(vis_uniforms.mid_time * 1.12 + seed_phase * 1.5);
    let m_focus3 = 0.50 + 0.50 * cos(vis_uniforms.mid_time * 0.94 - seed_phase * 0.8);
    let e2 = vec2<f32>(
            cos(t_swirl * 0.34 + 1.8 + seed_phase * 1.1) * bounds.x * 0.62,
            sin(t_swirl * 0.27 + 4.0 - seed_phase * 0.9) * bounds.y * 0.50,
        );
    let e3 = vec2<f32>(
            sin(t_swirl * 0.30 + 5.1 - seed_phase * 0.8) * bounds.x * 0.52,
            cos(t_swirl * 0.36 + 0.3 + seed_phase * 1.4) * bounds.y * 0.58,
        );
    let mids_twist = 1.35 * cos(t_swirl * 0.44 - seed_phase) + vis_uniforms.mid_time * 0.26;

    p_warp = apply_eddy(
            p_warp,
            e2,
            mids_twist,
            0.15 * s_mids * m_focus2 * sin(vis_uniforms.mid_time * 0.64 + seed_phase),
            0.13 * s_mids * cos(vis_uniforms.mid_time * 0.88 - seed_phase),
            t_swirl * 0.55 - seed_angle,
            0.72 * seed_rad,
        );
    p_warp = apply_eddy(
            p_warp,
            e3,
            -mids_twist * 0.94,
            0.15 * s_mids * m_focus3 * cos(vis_uniforms.mid_time * 0.59 + seed_phase),
            0.13 * s_mids * sin(vis_uniforms.mid_time * 0.79 + seed_phase),
            -t_swirl * 0.48 + seed_angle * 1.3,
            0.70 * seed_rad,
        );

    // # 2-Stage FBM Watercolor Domain Warp
    let p_oriented = vis_rot2(seed_angle) * p_warp;
    let q_base = p_oriented * seed_zoom + seed_pos + vec2<f32>(t_flow * 0.28, -t_flow * 0.20);
    let warp_1 = vec2<f32>(
            fbm4(q_base + vec2<f32>(t_flow * 0.14, 0.0)),
            fbm4(q_base + vec2<f32>(5.2, 1.3 - t_flow * 0.12)),
        ) - vec2<f32>(0.5);

    let q_mid = q_base + warp_1 * (1.35 + 0.55 * s_bass + 0.18 * kick);
    let warp_2 = vec2<f32>(
            fbm4(q_mid * 1.45 + vec2<f32>(t_swirl * 0.44, 3.1)),
            fbm4(q_mid * 1.45 + vec2<f32>(2.4, -t_swirl * 0.40)),
        ) - vec2<f32>(0.5);

    let q_final = q_mid + warp_2 * (0.98 + 0.52 * s_mids + 0.22 * s_treble);
    let grain = fbm4(q_final * 3.6 + vec2<f32>(t_grain * 0.30, -t_grain * 0.24));

    // # Tie-Dye Pleats & Watercolor Channels
    let dye_n1 = fbm4(q_final * 1.18 + vec2<f32>(1.7 + t_flow * 0.16, 9.2));
    let dye_n2 = fbm4(q_final * 1.62 - vec2<f32>(t_swirl * 0.22, 4.8));

    let pleat_a = 0.5 + 0.5 * sin(
            q_final.x * seed_pleat + q_final.y * (seed_pleat * 0.68) + (dye_n1 - 0.5) * 6.0
            + (grain - 0.5) * 1.5 - t_swirl * 0.62,
        );
    let pleat_b = 0.5 + 0.5 * cos(
            q_final.y * (seed_pleat * 0.95) - q_final.x * (seed_pleat * 0.62) + dye_n2 * 5.2 + 1.1
            + t_flow * 0.54,
        );

    let wash_a = smoothstep(0.22 - 0.08 * s_bass, 0.78, pleat_a * 0.65 + dye_n1 * 0.55);
    let wash_b = smoothstep(0.26 - 0.08 * s_mids, 0.82, pleat_b * 0.60 + dye_n2 * 0.55);
    let wash_c = smoothstep(0.42 - 0.10 * s_treble, 0.88, dye_n1 * dye_n2 * 2.2 + grain * 0.30);

    let rim_a = exp(-abs(wash_a - 0.52) * 10.0) * (0.55 + 0.45 * grain);
    let rim_b = exp(-abs(wash_b - 0.50) * 10.0) * (0.55 + 0.45 * grain);

    // # Theme-Anchored Dye Palette
    let pal_shift = seed_pal + vis_uniforms.progress * 0.55 + vis_uniforms.energy_time * 0.028;
    let accent = vis_theme_accent();

    let dye_a = clamp(vis_hue_shift(accent, pal_shift * VIS_TAU), vec3<f32>(0.08), vec3<f32>(1.0));
    let dye_b = clamp(
            vis_hue_shift(accent, (pal_shift + seed_spread) * VIS_TAU),
            vec3<f32>(0.08),
            vec3<f32>(1.0),
        );
    let dye_c = clamp(
            vis_hue_shift(accent, (pal_shift + seed_spread * 2.0) * VIS_TAU),
            vec3<f32>(0.08),
            vec3<f32>(1.0),
        );

    let rim_energy = 0.22 + 0.36 * s_treble + 0.26 * s_bass + 0.28 * kick + 0.22 * flux;

    if is_light {
        // Luminous watercolor washes over textured paper.
        let p_a = mix(bg, dye_a, 0.72);
        let p_b = mix(bg, dye_b, 0.76);
        let p_c = mix(bg, dye_c, 0.78);

        var col = mix(bg, p_a, wash_a * (0.68 + 0.16 * s_bass));
        col = mix(col, p_b, wash_b * (0.48 + 0.28 * s_mids));
        col = mix(col, p_c, wash_c * (0.34 + 0.32 * s_treble));

        // Subtle paper granulation and deeper wet-edge pigment rims.
        col *= 0.90 + 0.14 * grain;
        let rim_ink =
            (rim_a * (vec3<f32>(1.0) - dye_a * 0.80) + rim_b * (vec3<f32>(1.0) - dye_b * 0.80))
            * rim_energy * (0.28 + 0.36 * activity);
        col = clamp(col - rim_ink, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(col, 1.0);
    }

    var col = mix(bg, dye_a * (0.86 + 0.14 * activity), wash_a * (0.82 + 0.14 * s_bass));
    col = mix(col, dye_b * (0.88 + 0.12 * activity), wash_b * (0.52 + 0.32 * s_mids));
    col = mix(col, dye_c * (0.90 + 0.10 * activity), wash_c * (0.36 + 0.36 * s_treble));

    col *= 0.82 + 0.32 * grain;
    let rim_glow = (rim_a * dye_a + rim_b * dye_b) * rim_energy * (0.45 + 0.55 * activity);
    col += rim_glow
        + mix(dye_c, vec3<f32>(1.0), 0.35)
        * (rim_a * rim_b * (0.24 + 0.40 * kick + 0.25 * energy_smooth) * activity);

    let vig = 1.0 - smoothstep(0.65, 1.75, length(p / bounds)) * 0.30;
    col *= vig;

    return vec4<f32>(vis_tonemap(col, 0.22) + vis_dither(in.position.xy), 1.0);
}
