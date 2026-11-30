// Phosphor Vectorscope
// Full-viewport XY stereo oscilloscope surrounded by 64 radial spectrum rays
// and a live radial ripple field.
// Calibrated for 256-sample stereo waveforms with analog soft-knee deflection containment.
// Adapts automatically to dark themes (emissive CRT phosphor)
// and light themes (high-contrast ink oscillograph),
// anchored to the active accent hue.

// Mid/Side XY projection with smooth radial soft-knee limiting,
// so loud signals kiss the scope perimeter instead of flying off-screen.
fn stereo_to_xy(lr: vec2<f32>, gain: f32, max_r: f32) -> vec2<f32> {
    let raw = vec2<f32>(lr.x - lr.y, lr.x + lr.y) * (0.70710678 * gain);
    let len = length(raw);
    if (len < 1e-5) {
        return vec2<f32>(0.0);
    }
    let limited = max_r * tanh(len / max_r);
    return raw * (limited / len);
}

// Theme-anchored phosphor or ink hue sweeping warm (low centroid) ->
// accent (mid centroid) -> cool luminous tint (high centroid).
fn trace_color(centroid: f32, is_light: bool) -> vec3<f32> {
    let c      = clamp(centroid, 0.0, 1.0);
    let accent = vis_theme_accent();

    // Give the primary accent balanced green/luma energy for CRT readability.
    let mid_tint  = select(
        mix(accent, vec3<f32>(0.16, 0.94, 0.68), 0.32),
        mix(accent, vec3<f32>(0.08, 0.36, 0.62), 0.18),
        is_light,
    );
    let warm_tint = clamp(vis_hue_shift(mid_tint,  2.05), vec3<f32>(0.06), vec3<f32>(1.0));
    let cool_tint = clamp(vis_hue_shift(mid_tint, -0.58), vec3<f32>(0.06), vec3<f32>(1.0));

    let low_mid = mix(warm_tint, mid_tint, smoothstep(0.08, 0.48, c));
    return mix(low_mid, cool_tint, smoothstep(0.46, 0.90, c));
}

@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    let dt       = clamp(vis_uniforms.dt, 0.001, 0.1);
    let rms      = clamp(vis_uniforms.rms, 0.0, 1.5);
    let bass     = clamp(vis_uniforms.bass, 0.0, 1.5);
    let mids     = clamp(vis_uniforms.mids, 0.0, 1.5);
    let treble   = clamp(vis_uniforms.treble, 0.0, 1.5);
    let flatness = clamp(vis_uniforms.flatness, 0.0, 1.0);
    let activity = smoothstep(0.002, 0.03, rms);
    let is_light = vis_is_light();

    let bounds    = vis_bounds();
    let px        = vis_px();
    let p         = vis_iso_pos(in.uv);
    let bg        = vis_theme_backdrop(in.uv);
    let base_tint = trace_color(vis_uniforms.centroid, is_light);

    // Feedback persistence sample.
    let expand    = 1.0 - dt * (0.28 * bass + 0.10 * rms);
    let twist     = dt * (0.08 * mids);
    let warped_uv = vis_rot2(-twist) * ((in.uv - 0.5) * expand) + 0.5;
    let prev_raw  = textureSample(vis_prev_frame, vis_prev_sampler, warped_uv);
    // Avoid a dark flash on frame 1 when the feedback texture is initially cleared to 0.
    let prev_rgb  = select(bg, prev_raw.rgb, prev_raw.a > 0.5);

    // Radial ripples and 64 spectrum rays.
    let r       = length(p);
    let rp      = vis_rot2(-vis_uniforms.energy_time * 0.22) * p;
    let scope_r = 0.54 + bass * 0.08;
    let max_r   = length(bounds);

    let hist_t    = clamp((r - scope_r) / max(max_r - scope_r, 0.01), 0.0, 1.0);
    let in_ripple = smoothstep(scope_r - px * 2.0, scope_r + px * 2.0, r);

    let h_curr = vis_sample_history(hist_t);
    let h_prev = vis_sample_history(hist_t - 0.018);
    let h_next = vis_sample_history(hist_t + 0.018);

    // Local crest detection pops individual kicks and snares even in loud mixes.
    let bass_wave  = clamp(h_curr.x, 0.0, 1.5);
    let bass_crest = max(0.0, h_curr.x - 0.5 * (h_prev.x + h_next.x)) * 5.5;
    let mid_crest  = max(0.0, h_curr.y - 0.5 * (h_prev.y + h_next.y)) * 4.0;
    let treb_spark = clamp(h_curr.z, 0.0, 1.5);

    let radial_fade = (1.0 - hist_t * 0.55) * in_ripple;
    let ripple_body = pow(clamp(bass_wave, 0.0, 1.0), 2.2) * 0.28;
    let ripple_edge = clamp(bass_crest + mid_crest * 0.6, 0.0, 1.4);

    // 64 radial spectrum rays radiating outward from the scope ring.
    let ang        = acos(clamp(-rp.y / max(r, 1e-5), -1.0, 1.0));
    let bin_f      = clamp((ang / VIS_PI) * 63.0, 0.0, 63.0);
    let bin_i      = u32(round(bin_f));
    let spec_mag   = clamp(vis_spectrum[bin_i], 0.0, 1.5);

    let tick_phase = abs(fract(bin_f + 0.5) - 0.5);
    let tick_aa    = clamp(px / max(r * (VIS_PI / 63.0), 1e-4), 0.02, 0.22);
    let spoke_mask = 1.0 - smoothstep(0.22 - tick_aa, 0.22 + tick_aa, tick_phase);

    let ray_outer = scope_r + 0.04 + spec_mag * 0.56;
    let ray_mask  = smoothstep(scope_r - px, scope_r + px, r)
                  * (1.0 - smoothstep(ray_outer - px, ray_outer + px, r));
    let ray_t     = clamp((r - scope_r) / max(ray_outer - scope_r, 0.01), 0.0, 1.0);
    let ray_val   = spoke_mask * ray_mask * (1.0 - 0.55 * ray_t) * (0.35 + spec_mag * 1.10);

    // Calibrated scope perimeter ring.
    let core_ring = (1.0 - smoothstep(0.0, px * (1.8 + bass * 1.4), abs(r - scope_r)))
                  * (0.35 + 0.55 * bass);

    // Primary stereo XY electron beam / ink stylus.
    let gain       = clamp(0.46 / max(0.32, rms * 1.10), 0.44, 0.90) * (1.0 + 0.12 * bass);
    let tube_limit = scope_r * 1.08;
    let core_r     = px * (1.25 + flatness * 0.50);
    let halo_r     = px * (5.2 + flatness * 2.8);
    let inv_core2  = 1.0 / (core_r * core_r);
    let inv_halo2  = 1.0 / (halo_r * halo_r);

    var core_acc = 0.0;
    var halo_acc = 0.0;
    var vel_acc  = 0.0;

    var prev_pt = stereo_to_xy(vis_waveform[0u], gain, tube_limit);
    for (var i = 1u; i < VIS_WAVE_LEN; i = i + 1u) {
        let curr_pt = stereo_to_xy(vis_waveform[i], gain, tube_limit);
        let bmin    = min(prev_pt, curr_pt) - vec2<f32>(halo_r * 3.0);
        let bmax    = max(prev_pt, curr_pt) + vec2<f32>(halo_r * 3.0);

        if (p.x >= bmin.x && p.x <= bmax.x && p.y >= bmin.y && p.y <= bmax.y) {
            let d2      = vis_seg_dist_sq(p, prev_pt, curr_pt);
            let seg_len = length(curr_pt - prev_pt);
            let dwell   = clamp(0.022 / (seg_len + 0.012), 0.20, 1.40);

            let c_hit = exp(-d2 * inv_core2) * dwell;
            core_acc += c_hit;
            halo_acc += exp(-d2 * inv_halo2) * dwell;
            vel_acc  += c_hit * clamp(seg_len * 5.0, 0.0, 1.0);
        }
        prev_pt = curr_pt;
    }

    let vel_ratio  = clamp(vel_acc / max(core_acc, 1e-4), 0.0, 1.0);
    let fast_tint  = select(
        mix(base_tint, vec3<f32>(0.78, 0.96, 1.0), 0.65),
        clamp(vis_hue_shift(base_tint, -0.45), vec3<f32>(0.05), vec3<f32>(0.90)),
        is_light,
    );
    let seg_tint   = mix(base_tint, fast_tint, vel_ratio);

    let beam_boost = (0.85 + 0.45 * bass + 0.30 * treble) * activity;
    let core_val   = 1.0 - exp(-core_acc * 0.40 * beam_boost);
    let halo_val   = 1.0 - exp(-halo_acc * 0.12 * beam_boost);
    let idle_dot   = exp(-dot(p, p) / max(px * px * 14.0, 1e-6)) * (1.0 - activity * 0.85) * 0.65;

    let decay_rate = mix(10.5, 6.2, clamp(rms * 0.85, 0.0, 1.0));
    let decay      = exp(-dt * decay_rate);

    // Polarity-aware composite (emissive dark CRT / subtractive light ink).
    if (is_light) {
        let base_dye = max(vec3<f32>(1.0) - base_tint * 0.82, vec3<f32>(0.12));
        let seg_dye  = max(vec3<f32>(1.0) - seg_tint  * 0.82, vec3<f32>(0.12));
        let dark_ink = vec3<f32>(0.82);

        let prev_ink = max(bg - prev_rgb, vec3<f32>(0.0));

        let ripple_ink = (
            base_dye * (ripple_body * 0.70 + ripple_edge * 0.65)
            + dark_ink * (ripple_edge * ripple_edge * 0.28 + treb_spark * ripple_edge * 0.20)
        ) * radial_fade;

        let field_ink = ripple_ink
                      + base_dye * (ray_val * 0.72)
                      + mix(base_dye, dark_ink, 0.35 + 0.25 * treble) * (core_ring * 0.75);

        let beam_ink  = seg_dye * (halo_val * 0.58 + core_val * 0.95)
                      + dark_ink * (core_val * core_val * 0.72)
                      + mix(base_dye, dark_ink, 0.45) * (idle_dot * 0.85);

        let total_ink  = prev_ink * decay + beam_ink + field_ink * 0.75;
        let mapped_ink = vis_tonemap(total_ink, 0.38);
        return vec4<f32>(clamp(bg - mapped_ink, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    let ripple_col = (
        base_tint * (ripple_body + ripple_edge * 0.85)
        + mix(base_tint, vec3<f32>(1.0), 0.65) * (ripple_edge * ripple_edge * 0.45 + treb_spark * ripple_edge * 0.35)
    ) * radial_fade;

    let field_col = ripple_col
                  + base_tint * (ray_val * 0.85)
                  + mix(base_tint, vec3<f32>(1.0), 0.35 + 0.35 * treble) * core_ring;

    let beam_col  = seg_tint * (halo_val * 0.68 + core_val * 0.98)
                  + vec3<f32>(1.0) * (core_val * core_val * 0.78)
                  + mix(base_tint, vec3<f32>(1.0), 0.45) * idle_dot;

    let trace     = prev_rgb * decay * vec3<f32>(0.94, 0.99, 0.97) + beam_col;
    let final_col = max(trace, bg) + field_col * 0.85;
    return vec4<f32>(vis_tonemap(final_col, 0.28) + vis_dither(in.position.xy), 1.0);
}
