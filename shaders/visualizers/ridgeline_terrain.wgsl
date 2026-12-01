// Ridgeline Terrain
// 25 occluded 3D wireframe ridges traveling toward the horizon,
// locked 1:1 to their spectrum history rows (stride 5 = 125 frames).
// `vis_uniforms.seed` varies aurora curtain structure, horizon framing,
// perspective width, and wireframe rib density per track, while beat pulse,
// flux, flatness, and stereo imaging animate sky and crest light.
// Adapts to dark themes (aurora night sky and luminous ridges)
// and light themes (daylight atmospheric wash and etched ink ridges).

const NUM_RIDGES: u32 = 25u;
const STRIDE: u32 = 5u;

fn sample_row(bin_t: f32, row: u32) -> f32 {
    let bf = clamp(bin_t, 0.0, 1.0) * f32(VIS_SPECTRUM_LEN - 1u);
    let b0 = u32(floor(bf));
    let b1 = min(b0 + 1u, VIS_SPECTRUM_LEN - 1u);
    let base = min(row, VIS_HISTORY_LEN - 1u) * VIS_SPECTRUM_LEN;
    return mix(
            vis_audio.spectrum_history[base + b0],
            vis_audio.spectrum_history[base + b1],
            fract(bf),
        );
}

fn elevation_color(elev: f32, centroid: f32, depth: f32) -> vec3<f32> {
    let c = clamp(centroid, 0.0, 1.0);
    let e = clamp(elev, 0.0, 1.25);
    let accent = vis_theme_accent();

    let valley = clamp(vis_hue_shift(accent, -0.25 * c), vec3<f32>(0.08), vec3<f32>(1.0));
    let mid = mix(
            clamp(vis_hue_shift(accent, 2.15), vec3<f32>(0.08), vec3<f32>(1.0)),
            clamp(vis_hue_shift(accent, -1.05), vec3<f32>(0.08), vec3<f32>(1.0)),
            c,
        );
    let peak = mix(
            mix(mid, vec3<f32>(1.00, 0.82, 0.34), 0.55),
            mix(mid, vec3<f32>(0.80, 0.95, 1.00), 0.65),
            c,
        );

    var col = mix(valley, mid, smoothstep(0.12, 0.46, e));
    col = mix(col, peak, smoothstep(0.42, 0.88, e));

    let horizon_tint = mix(valley * 0.55, mid * 0.55, c);
    return mix(col, mix(col, horizon_tint, 0.40), depth);
}

fn aurora_sky(
    uv: vec2<f32>,
    bg: vec3<f32>,
    hor_y: f32,
    s_raw: f32,
    centroid: f32,
    treble: f32,
    kick: f32,
    flux: f32,
    stereo_width: f32,
    stereo_bal: f32,
    activity: f32,
    is_light: bool,
) -> vec3<f32> {
    let x = uv.x;
    let y = uv.y;
    let accent = vis_theme_accent();

    let sky_top = select(bg * 0.65, bg, is_light);
    let sky_hor = select(
            mix(bg + accent * 0.06, bg + vis_hue_shift(accent, -0.7) * 0.08, centroid),
            mix(bg, mix(bg, accent, 0.14), 0.75),
            is_light,
        );
    var col = mix(sky_hor, sky_top, smoothstep(hor_y - 0.09, 1.0, y));

    let sky_mask = smoothstep(hor_y - 0.11, hor_y + 0.05, y);
    if sky_mask <= 0.001 {
        return col;
    }

    let seed_phase = vis_uniforms.seed * VIS_TAU;
    let drift_dir = select(-1.0, 1.0, vis_hash11(s_raw + 7.3) > 0.5);
    let drift = (vis_uniforms.progress * 0.85 + vis_uniforms.energy_time * 0.06) * drift_dir
        + seed_phase;

    let f1a = mix(5.5, 9.5, vis_hash11(s_raw + 19.1));
    let f1b = mix(10.0, 16.5, vis_hash11(s_raw + 31.4));
    let f2a = mix(4.8, 8.2, vis_hash11(s_raw + 43.8));
    let f2b = mix(12.5, 19.5, vis_hash11(s_raw + 57.2));
    let ray_f1 = mix(52.0, 86.0, vis_hash11(s_raw + 69.5));
    let ray_f2 = mix(64.0, 98.0, vis_hash11(s_raw + 81.9));
    let c1_off = mix(-0.01, 0.03, vis_hash11(s_raw + 93.3));
    let c2_off = mix(0.02, 0.07, vis_hash11(s_raw + 107.6));

    let flux_flare = 1.0 + 0.40 * flux + 0.18 * stereo_width;

    let wave1 = sin(x * f1a + drift * 2.2) * 0.035 + cos(x * f1b - drift * 1.4) * 0.018;
    let c1 = clamp(vis_sample_chroma(x + drift * 0.25), 0.0, 1.5);
    let dist1 = y - (hor_y + 0.01 + c1_off + wave1);
    let curtain1 = smoothstep(-0.025, 0.015, dist1)
        * exp(-max(dist1, 0.0) * (10.5 - c1 * 4.5 - flux * 1.6));
    let rays1 = 0.65 + 0.35 * sin(x * ray_f1 + drift * 4.0 + wave1 * 18.0);
    let tint1 = clamp(
            vis_hue_shift(accent, -0.55 + centroid * 0.45),
            vec3<f32>(0.08),
            vec3<f32>(1.0),
        );

    let wave2 = cos(x * f2a - drift * 1.8) * 0.040 + sin(x * f2b + drift * 2.5) * 0.015;
    let c2 = clamp(vis_sample_chroma(x * 1.5 - drift * 0.18 + 0.35), 0.0, 1.5);
    let dist2 = y - (hor_y + 0.01 + c2_off + wave2);
    let curtain2 = smoothstep(-0.025, 0.015, dist2)
        * exp(-max(dist2, 0.0) * (12.0 - c2 * 4.5 - flux * 1.4));
    let rays2 = 0.65 + 0.35 * cos(x * ray_f2 - drift * 3.2);
    let tint2 = clamp(
            vis_hue_shift(accent, 1.95 - centroid * 0.55),
            vec3<f32>(0.08),
            vec3<f32>(1.0),
        );

    // Subtle left/right horizon sheen tracks stereo panning cleanly without moving geometry.
    let pan_sheen = clamp(1.0 + 0.38 * stereo_bal * (x * 2.0 - 1.0), 0.65, 1.38);
    let hor_glow =
        exp(-pow((y - (hor_y + 0.01)) * 7.0, 2.0))
        * (0.12 + 0.22 * treble + 0.24 * kick + 0.14 * flux) * pan_sheen * activity;

    if is_light {
        let wash1 = curtain1 * rays1 * (0.14 + c1 * 0.36) * flux_flare * activity * sky_mask;
        let wash2 = curtain2 * rays2 * (0.10 + c2 * 0.30) * flux_flare * activity * sky_mask;
        col = mix(col, tint1, clamp(wash1, 0.0, 0.45));
        col = mix(col, tint2, clamp(wash2, 0.0, 0.40));
        return col;
    }

    let col1 = tint1 * curtain1 * rays1 * (0.25 + c1 * 0.95) * flux_flare;
    let col2 = tint2 * curtain2 * rays2 * (0.18 + c2 * 0.80) * flux_flare;
    let glow_col = mix(tint2, tint1, centroid) * (hor_glow * 0.55);

    return col + (col1 + col2) * activity * sky_mask + glow_col;
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let rms = clamp(vis_uniforms.rms, 0.0, 1.5);
    let treble = clamp(vis_uniforms.treble, 0.0, 1.5);
    let centroid = clamp(vis_uniforms.centroid, 0.0, 1.0);
    let flatness = clamp(vis_uniforms.flatness, 0.0, 1.0);
    let flux = clamp(vis_uniforms.flux, 0.0, 1.0);
    let stereo_width = clamp(vis_uniforms.stereo_width, 0.0, 1.0);
    let stereo_bal = clamp(vis_uniforms.stereo_balance, -1.0, 1.0);
    let activity = smoothstep(0.002, 0.03, rms);
    let kick = clamp(vis_uniforms.beat_pulse, 0.0, 1.0) * activity;
    let is_light = vis_is_light();

    // Per-track horizon framing, perspective width, and rib spacing from seed.
    let s_raw = vis_uniforms.seed * 67.83;
    let hor_y = mix(0.71, 0.78, vis_hash11(s_raw + 41.9));
    let persp_pow = mix(0.72, 0.86, vis_hash11(s_raw + 56.3));
    let persp_x_far = mix(1.18, 1.30, vis_hash11(s_raw + 63.1));
    let rib_count = round(mix(12.0, 20.0, vis_hash11(s_raw + 68.5)));

    let y_up = 1.0 - in.uv.y;
    let x_norm = (in.uv.x - 0.5) * 2.0;
    let py = 1.0 / max(vis_uniforms.size.y, 1.0);
    let bg = vis_theme_backdrop(in.uv);

    // # Chroma-Driven Sky
    var col = aurora_sky(
            vec2<f32>(in.uv.x, y_up),
            bg,
            hor_y,
            s_raw,
            centroid,
            treble,
            kick,
            flux,
            stereo_width,
            stereo_bal,
            activity,
            is_light,
        );

    let phase = vis_uniforms.history_frame % STRIDE;
    let max_span = f32(NUM_RIDGES * STRIDE - 1u);

    // # Back-to-Front Occluded Traveling Ridges
    for(var step_i: u32 = 0u; step_i < NUM_RIDGES; step_i = step_i + 1u) {
        let idx = NUM_RIDGES - 1u - step_i;
        let row = idx * STRIDE + phase;
        let depth = f32(row) / max_span;

        let persp = pow(depth, persp_pow);
        let base_y = mix(-0.02, hor_y, persp);
        let persp_x_scale = mix(1.0, persp_x_far, depth);
        let x_persp = x_norm * persp_x_scale;

        let u = x_persp * 0.5 + 0.5;
        let in_bounds = smoothstep(-0.04, 0.03, u) * (1.0 - smoothstep(0.97, 1.04, u));

        let u_clamped = clamp(u, 0.0, 1.0);
        let bin_t = pow(u_clamped, 1.55) * 0.80;
        let raw_v = sample_row(bin_t, row);

        let tilt = mix(1.10, 3.40, u_clamped);
        let boosted = max(raw_v * tilt, 0.0);
        let elev = clamp(pow(boosted, 0.66) * 1.28, 0.0, 1.55) * in_bounds;

        let amp_scale = mix(0.36, 0.14, depth);
        let ridge_y = base_y + elev * amp_scale;

        let fill_mask = 1.0 - smoothstep(ridge_y - py * 1.0, ridge_y + py * 1.0, y_up);
        let crest_tint = elevation_color(elev, centroid, depth);

        if fill_mask > 0.001 {
            let dist_below = max(ridge_y - y_up, 0.0);
            let slope_glow = exp(-dist_below * mix(18.0, 38.0, depth)) * (0.22 + 0.38 * elev);

            let grid_u = u * rib_count;
            let grid_dist = abs(fract(grid_u + 0.5) - 0.5) / rib_count;
            let grid_w = py * mix(1.5, 0.85, depth) * persp_x_scale;
            let rib_boost = 0.85 + 0.55 * flatness;
            let rib_line =
                (1.0 - smoothstep(0.0, grid_w, grid_dist))
                * exp(-dist_below * mix(12.0, 26.0, depth)) * (0.16 + 0.36 * elev)
                * (1.0 - 0.42 * depth) * rib_boost * in_bounds;

            if is_light {
                let slope_base = mix(bg * 0.94, bg, depth);
                let fill_col = mix(
                        slope_base,
                        crest_tint * 0.72,
                        clamp(
                            slope_glow * (1.0 - 0.35 * depth) * 0.55 + rib_line * 0.45,
                            0.0,
                            0.75,
                        ),
                    );
                col = mix(col, fill_col, fill_mask);
            } else {
                let slope_base = bg * (0.85 + 0.30 * depth);
                let fill_col = slope_base
                    + crest_tint * (slope_glow * (1.0 - 0.38 * depth) + rib_line);
                col = mix(col, fill_col, fill_mask);
            }
        }

        let d_line = abs(y_up - ridge_y);
        let line_w = py * mix(2.0, 1.0, depth);
        let line_core = 1.0 - smoothstep(0.0, line_w, d_line);
        let depth_fade = (1.0 - 0.42 * depth) * smoothstep(1.0, 0.93, depth);
        let near_kick = kick * (1.0 - depth) * 0.38;

        if is_light {
            let ink_col = mix(
                    crest_tint * 0.52,
                    vec3<f32>(0.10, 0.12, 0.16),
                    clamp(elev - 0.40 + near_kick * 0.4, 0.0, 0.55),
                );
            col = mix(col, ink_col, line_core * depth_fade * clamp(0.45 + elev * 0.55, 0.0, 0.95));
        } else {
            let line_tight_glow = exp(-d_line * d_line / max(line_w * line_w * 3.5, 1e-8)) * 0.22;
            let energy_boost = 0.36 + elev * 0.95 + near_kick;
            let crest_hot = vec3<f32>(1.0)
                * (line_core * clamp(elev - 0.42 + near_kick * 0.5 + flux * 0.14, 0.0, 1.0) * 0.60);
            let line_col = (crest_tint * (line_core + line_tight_glow) * energy_boost + crest_hot)
                * depth_fade;
            col += line_col;
        }
    }

    if is_light {
        return vec4<f32>(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    return vec4<f32>(vis_tonemap(col, 0.24) + vis_dither(in.position.xy), 1.0);
}
