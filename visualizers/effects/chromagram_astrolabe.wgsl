// Chromagram Astrolabe
// A 12-sector harmonic instrument driven by live pitch-class energy.
// Combines radial wedges, backlit inner sectors, pairwise chord constellations,
// and a 360-degree von Mises harmonic center lens.
// `vis_uniforms.seed` varies dial orientation, spin direction, ring proportion,
// and lens curvature per track, while flatness, stereo width, and treble refine
// lens glow, chord lift, and rim sparkle.
// Adapts to dark themes (luminous instrument) and light themes (ink astrolabe),
// anchored to the active accent hue.

fn pitch_color(pc_norm: f32, centroid: f32) -> vec3<f32> {
    let accent = vis_theme_accent();
    let angle = (pc_norm + centroid * 0.22 - 0.5) * VIS_TAU;
    return clamp(vis_hue_shift(accent, angle), vec3<f32>(0.08), vec3<f32>(1.0));
}

// Continuous 360-degree circular Gaussian (von Mises) projection of vis_audio.chroma[12],
// returning vec2(radius, dr_dangle) for analytic slope-corrected anti-aliasing.
fn lens_chroma_r(ang: f32, base_r: f32, max_dev: f32, energy_scale: f32, kappa: f32) -> vec2<f32> {
    var num = 0.0;
    var dnum = 0.0;
    var den = 0.0;
    var dden = 0.0;

    for(var i: u32 = 0u; i < 12u; i = i + 1u) {
        let a_i = (f32(i) + 0.5) / 12.0 * VIS_TAU;
        let d = ang - a_i;
        let w = exp(kappa * (cos(d) - 1.0));
        let dw = -kappa * sin(d) * w;
        let c_i = pow(clamp(vis_audio.chroma[i], 0.0, 1.0), 1.35);

        num += c_i * w;
        dnum += c_i * dw;
        den += w;
        dden += dw;
    }

    let inv_den = 1.0 / max(den, 1e-5);
    let val = num * inv_den;
    let dval = (dnum * den - num * dden) * (inv_den * inv_den);

    let gain = 1.25 * energy_scale;
    let t = tanh(val * gain);
    let dt = (1.0 - t * t) * (dval * gain);

    return vec2<f32>(base_r + max_dev * t, max_dev * dt);
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms = clamp(vis_uniforms.rms, 0.0, 1.5);
    let bass = clamp(vis_uniforms.bass, 0.0, 1.5);
    let treble = clamp(vis_uniforms.treble, 0.0, 1.5);
    let centroid = clamp(vis_uniforms.centroid, 0.0, 1.0);
    let flatness = clamp(vis_uniforms.flatness, 0.0, 1.0);
    let flux = clamp(vis_uniforms.flux, 0.0, 1.0);
    let energy_smooth = clamp(vis_uniforms.energy_smooth, 0.0, 1.0);
    let stereo_width = clamp(vis_uniforms.stereo_width, 0.0, 1.0);
    let activity = smoothstep(0.002, 0.028, rms);
    let kick = clamp(vis_uniforms.beat_pulse, 0.0, 1.0) * activity;
    let is_light = vis_is_light();

    // Per-track dial orientation, spin direction, and instrument proportions.
    let s_raw = vis_uniforms.seed * 61.37;
    let seed_ang = vis_hash11(s_raw + 5.7) * VIS_TAU;
    let seed_dir = select(-1.0, 1.0, vis_hash11(s_raw + 33.1) > 0.5);
    let seed_inner_ratio = mix(0.39, 0.47, vis_hash11(s_raw + 47.9));
    let seed_kappa = mix(5.5, 9.0, vis_hash11(s_raw + 71.3));

    let p_raw = vis_iso_pos(in.uv);
    let px = vis_px();
    let bg = vis_theme_backdrop(in.uv);

    // Seek-locked dial rotation that halts cleanly in silence.
    let dial_angle = seed_ang
        + seed_dir * (vis_uniforms.progress * 3.0 + vis_uniforms.energy_time * 0.14);
    let p = vis_rot2(dial_angle) * p_raw;

    let r = length(p);
    let ang = atan2(p.y, p.x);
    let u_ang = fract(ang / VIS_TAU);

    let beat_breath = pow(1.0 - vis_uniforms.beat_phase, 2.5)
        * smoothstep(0.01, 0.12, energy_smooth);
    let dial_r = 0.64 + bass * 0.045 + beat_breath * 0.022;
    let inner_r = dial_r * (seed_inner_ratio + bass * 0.08 + kick * 0.03 + energy_smooth * 0.10);
    let max_petal_r = dial_r + 0.27;

    let has_dom = vis_uniforms.dominant_pitch >= 0 && activity > 0.05;
    let dom_idx = u32(clamp(vis_uniforms.dominant_pitch, 0, 11));
    let dom_col = pitch_color(f32(dom_idx) / 12.0, centroid);
    let ring_tint = mix(vec3<f32>(0.24, 0.34, 0.52), vis_theme_accent(), 0.28);

    // Accumulate light in dark mode, or ink density in light mode.
    var acc = vec3<f32>(0.0);

    // # Sectors & Outer Wedges
    let sector_f = u_ang * 12.0;
    let sector_idx = u32(floor(sector_f)) % 12u;
    let sector_loc = fract(sector_f) - 0.5;
    let edge_dist = (0.5 - abs(sector_loc)) * (VIS_TAU / 12.0) * r;

    let c_val = clamp(vis_audio.chroma[sector_idx], 0.0, 1.0) * activity;
    let is_dom = select(0.0, 1.0, has_dom && dom_idx == sector_idx);
    let pc_col = pitch_color(f32(sector_idx) / 12.0, centroid);

    let gap = max(px * 3.2, 0.007);
    let ang_pad = smoothstep(gap, gap + px * 1.5, edge_dist);

    let inner_t = clamp((r - inner_r) / max(dial_r - inner_r, 1e-4), 0.0, 1.0);
    let in_inner_sector =
        smoothstep(inner_r - px * 1.2, inner_r + px * 1.2, r)
        * smoothstep(dial_r + px * 1.2, dial_r - px * 1.2, r) * ang_pad;
    let inner_wash = pow(inner_t, 1.8) * (0.04 + 0.24 * c_val + 0.14 * is_dom)
        * smoothstep(0.05, 0.30, c_val);

    let petal_r = dial_r + c_val * (0.21 + 0.06 * is_dom);
    let in_petal =
        smoothstep(dial_r - px * 1.2, dial_r + px * 1.2, r)
        * smoothstep(petal_r + px * 1.2, petal_r - px * 1.2, r) * ang_pad;
    let tip_arc = (1.0 - smoothstep(px * 0.6, px * 1.9, abs(r - petal_r))) * ang_pad
        * smoothstep(0.08, 0.35, c_val);

    let pc_draw = select(pc_col, max(vec3<f32>(1.0) - pc_col * 0.85, vec3<f32>(0.10)), is_light);
    acc += pc_draw * (in_inner_sector * inner_wash);
    acc += pc_draw
        * (in_petal * (0.14 + 0.34 * c_val + 0.18 * is_dom)
            + tip_arc * (0.85 + 0.45 * is_dom + 0.35 * treble));

    // # Dividing Spokes & Rings
    let adj_idx = select((sector_idx + 11u) % 12u, (sector_idx + 1u) % 12u, sector_loc >= 0.0);
    let adj_val = clamp(vis_audio.chroma[adj_idx], 0.0, 1.0) * activity;
    let adj_dom = select(0.0, 1.0, has_dom && dom_idx == adj_idx);
    let spoke_e = max(c_val, adj_val);
    let spoke_dom = max(is_dom, adj_dom);
    let spoke_raw = mix(
            ring_tint,
            mix(
                pc_col,
                pitch_color(f32(adj_idx) / 12.0, centroid),
                select(0.0, 1.0, adj_val > c_val),
            ),
            clamp(spoke_e * 0.85, 0.0, 1.0),
        );
    let spoke_draw = select(
            spoke_raw,
            max(vec3<f32>(1.0) - spoke_raw * 0.85, vec3<f32>(0.12)),
            is_light,
        );
    let ring_draw = select(ring_tint, vec3<f32>(0.42, 0.44, 0.50), is_light);

    let spoke_w = px * (1.2 + spoke_e * 0.7 + spoke_dom * 0.5);
    let spoke_mask =
        (1.0 - smoothstep(spoke_w * 0.35, spoke_w * 1.35, edge_dist))
        * smoothstep(inner_r - px, inner_r + px * 2.0, r)
        * smoothstep(max_petal_r, max_petal_r - 0.04, r);
    acc += spoke_draw * (spoke_mask * (0.16 + 0.52 * spoke_e + 0.28 * spoke_dom));

    let dial_ring = 1.0 - smoothstep(px * 0.6, px * 1.7, abs(r - dial_r));
    let inner_d = abs(r - inner_r);
    let inner_core = 1.0 - smoothstep(px * 0.6, px * 1.8, inner_d);
    let inner_glow =
        exp(-inner_d / max(px * 7.0, 0.014))
        * (0.08 + bass * 0.34 + kick * 0.22 + beat_breath * 0.16) * activity;
    let inner_raw = mix(ring_tint, dom_col, 0.55 * activity);
    let inner_draw = select(
            inner_raw,
            max(vec3<f32>(1.0) - inner_raw * 0.85, vec3<f32>(0.12)),
            is_light,
        );

    acc += ring_draw * (dial_ring * 0.30);
    acc += inner_draw * (inner_core * (0.20 + 0.50 * bass * activity + 0.22 * kick) + inner_glow);

    // # 360-Degree Harmonic Center Lens
    let ring_base = inner_r * (0.40 + bass * 0.08 + kick * 0.05);
    let max_dev = max(inner_r - ring_base - px * 5.0, 0.02);
    let energy_scale = activity * (0.35 + 0.65 * clamp(rms * 2.2, 0.0, 1.0));
    let lc = lens_chroma_r(ang, ring_base, max_dev, energy_scale, seed_kappa);
    let slope_corr = sqrt(1.0 + pow(lc.y / max(lc.x, 0.04), 2.0));
    let d_wave = abs(r - lc.x) / slope_corr;

    let wave_w = px * (1.10 + kick * 0.40 + flatness * 0.30);
    let wave_core = 1.0 - smoothstep(wave_w * 0.45, wave_w * 1.55, d_wave);
    let wave_glow = exp(-d_wave / max(px * (7.0 + flatness * 2.5), 0.013))
        * (0.16 + 0.32 * activity + 0.18 * kick);
    let local_raw = mix(dom_col, pitch_color(u_ang, centroid), 0.55);
    let wave_raw = mix(ring_tint, local_raw, 0.82 * activity);
    let local_draw = select(
            local_raw,
            max(vec3<f32>(1.0) - local_raw * 0.85, vec3<f32>(0.10)),
            is_light,
        );
    let wave_draw = select(
            wave_raw,
            max(vec3<f32>(1.0) - wave_raw * 0.85, vec3<f32>(0.10)),
            is_light,
        );
    let hot_draw = select(vec3<f32>(1.0), vec3<f32>(0.84), is_light);
    let lens_mask = smoothstep(inner_r + px, inner_r - px * 2.5, r);

    let in_fill = smoothstep(lc.x + px * 1.5, lc.x - px * 2.5, r);
    let fill_grad = pow(clamp(r / max(lc.x, 0.04), 0.0, 1.0), 1.7);
    let fill_heat = (0.05 + 0.18 * bass + 0.16 * kick + 0.14 * flux) * activity;
    let core_glow = exp(-r * r * 28.0) * (0.07 + bass * 0.26 + kick * 0.22 + flux * 0.18)
        * activity;

    acc += local_draw * (core_glow + in_fill * (0.30 + 0.70 * fill_grad) * fill_heat) * lens_mask;
    acc += (wave_draw * (wave_core * (0.38 + 0.78 * activity + 0.22 * kick) + wave_glow)
            + hot_draw * (wave_core * (0.24 + 0.22 * kick) * activity)) * lens_mask;

    // # Pairwise Chord Constellations & Pitch Nodes
    var node_pos: array<vec2<f32>, 12>;
    var node_col: array<vec3<f32>, 12>;
    var node_e: array<f32, 12>;

    for(var i: u32 = 0u; i < 12u; i = i + 1u) {
        let e = clamp(vis_audio.chroma[i], 0.0, 1.0) * activity;
        let a = (f32(i) + 0.5) / 12.0 * VIS_TAU;
        let pos = vec2<f32>(cos(a), sin(a)) * dial_r;
        let nc = pitch_color(f32(i) / 12.0, centroid);
        let nd = select(nc, max(vec3<f32>(1.0) - nc * 0.85, vec3<f32>(0.10)), is_light);

        node_pos[i] = pos;
        node_col[i] = nd;
        node_e[i] = e;

        let d_node = length(p - pos);
        let node_r = 0.012 + e * 0.014 + select(0.0, 0.008, has_dom && i == dom_idx);
        let node_core = 1.0 - smoothstep(node_r * 0.55, node_r + px * 1.5, d_node);
        let node_glow = exp(-d_node / max(0.030 + e * 0.022, 1e-4)) * (0.16 + 0.48 * e);
        acc += nd * (node_core * (0.35 + 0.85 * e + 0.30 * treble) + node_glow);
    }

    if activity > 0.05 {
        let chord_lift = 0.86 + 0.30 * stereo_width;
        for(var i: u32 = 0u; i < 11u; i = i + 1u) {
            let ei = node_e[i];
            if ei <= 0.30 {
                continue;
            }
            for(var j: u32 = i + 1u; j < 12u; j = j + 1u) {
                let ej = node_e[j];
                if ej <= 0.30 {
                    continue;
                }
                let involves_dom = has_dom && (i == dom_idx || j == dom_idx);
                let pair_e = sqrt(ei * ej);
                let strength = smoothstep(0.30, 0.92, pair_e) * select(0.55, 1.0, involves_dom);
                if strength <= 0.01 {
                    continue;
                }

                let d_seg = sqrt(vis_seg_dist_sq(p, node_pos[i], node_pos[j]));
                let line_w = px * (0.95 + strength * 1.25);
                let seg_core = 1.0 - smoothstep(line_w * 0.35, line_w * 1.45, d_seg);
                let seg_glow = exp(-d_seg / max(px * 5.5, 0.010)) * 0.20;
                let chord_col = mix(node_col[i], node_col[j], 0.5);
                acc += chord_col * (seg_core * 0.78 + seg_glow) * strength * chord_lift;
            }
        }
    }

    if is_light {
        let mapped_ink = vis_tonemap(acc * 0.88, 0.36);
        return vec4<f32>(clamp(bg - mapped_ink, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    return vec4<f32>(vis_tonemap(bg + acc, 0.24) + vis_dither(in.position.xy), 1.0);
}
