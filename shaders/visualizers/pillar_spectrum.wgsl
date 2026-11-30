// Pillar Spectrum
// Architectural 28-band spectrum analyzer with 4-frame smoothed columns,
// 24-frame decaying peak-hold capstones, and subtle vertical drop-trails.
// Adapts to dark themes (basalt columns with luminous rims)
// and light themes (architectural ink columns on paper).

const NUM_BARS: f32 = 28.0;

// 4-frame smoothed spectrum lookup.
fn sample_spec_smooth(bin_t: f32) -> f32 {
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

// 24-frame decaying peak-hold lookup.
fn sample_spec_peak(bin_t: f32) -> f32 {
    let bf = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0 = u32(floor(bf));
    let b1 = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let f  = fract(bf);

    var best = 0.0;
    for (var frame: u32 = 0u; frame < 24u; frame = frame + 1u) {
        let base  = frame * VIS_SPECTRUM_LEN;
        let val   = mix(vis_spectrum_history[base + b0], vis_spectrum_history[base + b1], f);
        let decay = 1.0 - f32(frame) * 0.028;
        best = max(best, val * decay);
    }
    return best;
}

// Theme-anchored elevation palette sweeping from deep accent to warm or cool highlights.
fn pillar_color(elev: f32, centroid: f32) -> vec3<f32> {
    let c      = clamp(centroid, 0.0, 1.0);
    let e      = clamp(elev, 0.0, 1.25);
    let accent = vis_theme_accent();

    let low  = clamp(vis_hue_shift(accent, -0.30 * c), vec3<f32>(0.08), vec3<f32>(1.0));
    let mid  = mix(
        clamp(vis_hue_shift(accent,  2.20), vec3<f32>(0.08), vec3<f32>(1.0)),
        clamp(vis_hue_shift(accent, -1.05), vec3<f32>(0.08), vec3<f32>(1.0)),
        c,
    );
    let high = mix(
        mix(mid, vec3<f32>(1.00, 0.88, 0.50), 0.55),
        mix(mid, vec3<f32>(0.86, 0.98, 1.00), 0.65),
        c,
    );

    var col = mix(low, mid, smoothstep(0.10, 0.52, e));
    col = mix(col, high, smoothstep(0.50, 0.96, e));
    return col;
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms      = clamp(vis_uniforms.rms, 0.0, 1.5);
    let bass     = clamp(vis_uniforms.bass, 0.0, 1.5);
    let treble   = clamp(vis_uniforms.treble, 0.0, 1.5);
    let centroid = clamp(vis_uniforms.centroid, 0.0, 1.0);
    let flux     = clamp(vis_uniforms.flux, 0.0, 1.0);
    let activity = smoothstep(0.002, 0.028, rms);
    let kick     = clamp(vis_uniforms.beat_pulse, 0.0, 1.0) * activity;
    let is_light = vis_is_light();

    let px_x = 1.0 / max(vis_uniforms.size.x, 1.0);
    let px_y = 1.0 / max(vis_uniforms.size.y, 1.0);
    let uv_x = in.uv.x;
    let uv_y = 1.0 - in.uv.y; // 0 = bottom, 1 = top

    let base_y = 0.12;
    let top_y  = 0.88;
    let span_y = top_y - base_y;

    let bg        = vis_theme_backdrop(in.uv);
    let grid_tint = select(
        mix(vec3<f32>(0.20, 0.28, 0.44), vis_theme_accent(), 0.25),
        vec3<f32>(0.55, 0.58, 0.64),
        is_light,
    );

    var col = bg;

    // # Calibration Grid & Baseline Rail
    let y_norm = (uv_y - base_y) / span_y;
    if (y_norm >= 0.0 && y_norm <= 1.0) {
        let tick_f = y_norm * 8.0;
        let d_tick = abs(fract(tick_f + 0.5) - 0.5) * (span_y / 8.0);
        let tick_l = 1.0 - smoothstep(px_y * 0.5, px_y * 1.4, d_tick);
        if (is_light) {
            col = mix(col, bg * 0.82, tick_l * 0.55);
        } else {
            col += grid_tint * (tick_l * 0.075);
        }
    }

    let d_base    = abs(uv_y - base_y);
    let base_core = 1.0 - smoothstep(px_y * 0.6, px_y * 1.8, d_base);
    let base_glow = exp(-d_base / max(px_y * 8.0, 0.012)) * (0.08 + 0.22 * bass + 0.18 * kick) * (0.40 + 0.60 * activity);
    let base_col  = pillar_color(0.45, centroid);

    if (is_light) {
        col = mix(col, vec3<f32>(0.22, 0.24, 0.28), base_core * 0.55);
    } else {
        col += grid_tint * (base_core * 0.38) + base_col * base_glow;
    }

    // # 28 Precision Spectrum Columns
    let margin_x = 0.06;
    let span_x   = (uv_x - margin_x) / (1.0 - 2.0 * margin_x);

    if (span_x >= 0.0 && span_x <= 1.0) {
        let bar_f   = span_x * NUM_BARS;
        let bar_idx = floor(bar_f);
        let local_x = fract(bar_f) - 0.5;
        let norm_i  = (bar_idx + 0.5) / NUM_BARS;

        let bin_t   = pow(norm_i, 1.45) * 0.80;
        let eq_gain = mix(1.15, 3.55, norm_i);

        let val_e  = clamp(pow(sample_spec_smooth(bin_t) * eq_gain, 0.70), 0.0, 1.25) * activity;
        let peak_e = clamp(pow(sample_spec_peak(bin_t)   * eq_gain, 0.70), 0.0, 1.28) * activity;

        let bar_h  = 0.018 + clamp(val_e, 0.0, 1.08) * span_y * 0.90;
        let bar_y  = base_y + bar_h;
        let peak_y = max(bar_y + 0.012, base_y + 0.018 + clamp(peak_e, 0.0, 1.10) * span_y * 0.90 + 0.012);

        let half_w = 0.36;
        let aa_x   = px_x * NUM_BARS * 1.25;
        let in_x   = 1.0 - smoothstep(half_w - aa_x, half_w + aa_x, abs(local_x));
        let in_y   = smoothstep(base_y - px_y, base_y + px_y, uv_y)
                   * (1.0 - smoothstep(bar_y - px_y * 1.2, bar_y + px_y * 1.2, uv_y));
        let mask   = in_x * in_y;

        let elev_here = clamp((uv_y - base_y) / span_y, 0.0, 1.0);
        let bar_col   = pillar_color(elev_here * 0.85 + val_e * 0.25, centroid);
        let peak_col  = pillar_color(clamp((peak_y - base_y) / span_y, 0.0, 1.0) + 0.15, centroid);

        if (mask > 0.001) {
            let h_t      = clamp((uv_y - base_y) / max(bar_h, 0.001), 0.0, 1.0);
            let seg_y    = fract((uv_y - base_y) * 52.0);
            let seg_mask = smoothstep(0.08, 0.22, seg_y) * smoothstep(0.96, 0.82, seg_y);
            let d_side   = max(half_w - abs(local_x), 0.0);
            let d_top    = max(bar_y - uv_y, 0.0);

            if (is_light) {
                let side_edge = exp(-d_side / max(aa_x * 2.2, 0.018));
                let top_edge  = exp(-d_top  / max(px_y * 4.5, 0.007));
                var slab      = mix(bg * 0.84, bar_col * 0.78, 0.28 + 0.56 * pow(h_t, 1.15) * (0.45 + 0.55 * val_e));
                slab         *= 0.92 + 0.08 * seg_mask;
                slab          = mix(slab, bar_col * 0.45, side_edge * 0.35 + top_edge * 0.55);
                col           = mix(col, slab, mask);
            } else {
                let core_base = vec3<f32>(0.018, 0.022, 0.036) * (0.75 + 0.35 * h_t);
                let fill_lit  = bar_col * (0.14 + 0.42 * pow(h_t, 1.35) * (0.35 + 0.85 * val_e));
                let side_rim  = exp(-d_side / max(aa_x * 2.2, 0.018)) * (0.24 + 0.55 * val_e);
                let top_cap   = exp(-d_top  / max(px_y * 4.5, 0.007)) * (0.45 + 0.85 * val_e + 0.25 * kick);

                var slab = core_base + fill_lit * (0.72 + 0.28 * seg_mask);
                slab    += bar_col * side_rim;
                slab    += mix(bar_col, vec3<f32>(1.0), 0.45) * top_cap;
                col      = mix(col, slab, mask);
            }
        }

        let in_trail = in_x * smoothstep(bar_y, bar_y + px_y * 2.0, uv_y)
                     * (1.0 - smoothstep(peak_y - px_y * 2.0, peak_y, uv_y));
        let trail_t  = clamp((uv_y - bar_y) / max(peak_y - bar_y, 0.001), 0.0, 1.0);

        let cap_h   = max(px_y * 2.6, 0.0045);
        let d_peak  = abs(uv_y - peak_y);
        let cap_m   = in_x * (1.0 - smoothstep(cap_h * 0.35, cap_h * 1.15, d_peak));
        let cap_vis = smoothstep(0.02, 0.16, peak_e) * activity;

        if (is_light) {
            col = mix(col, peak_col * 0.72, in_trail * pow(trail_t, 1.6) * 0.22 * peak_e);
            col = mix(col, peak_col * 0.52, cap_m * cap_vis * 0.90);
        } else {
            let d_top_out = max(uv_y - bar_y, 0.0);
            let top_halo  = in_x * exp(-d_top_out / max(px_y * 16.0, 0.024))
                          * smoothstep(base_y, base_y + 0.02, uv_y)
                          * (0.06 + 0.20 * val_e + 0.14 * kick) * activity;
            let cap_g = in_x * exp(-d_peak / max(cap_h * 4.5, 0.014)) * (0.22 + 0.42 * peak_e);

            col += bar_col * top_halo;
            col += peak_col * (in_trail * pow(trail_t, 1.6) * 0.12 * peak_e);
            col += (mix(peak_col, vec3<f32>(1.0), 0.52) * cap_m * (0.70 + 0.55 * peak_e + 0.30 * flux + 0.25 * treble)
                  + peak_col * cap_g) * cap_vis;
        }
    }

    if (is_light) {
        return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    return vec4<f32>(vis_tonemap(col, 0.24), 1.0);
}
