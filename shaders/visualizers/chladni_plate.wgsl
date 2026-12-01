// @vis particles
// Chladni Plate
// 200,000 discrete sand grains filling the full viewport over an anodized plate.
// Fast 2-frame RMS freezes the sand cleanly on brief musical breaks.
// Balanced spectral-contrast extraction tracks both dynamic and dense mixes
// deterministically (same sound -> same shape, instant seek response)
// with Schmitt-trigger hysteresis and crisp downhill funneling.

const MAX_SPEED: f32       = 3.40;   // max packed grain speed (plate units / sec)
const SLOPE_ACCEL: f32     = 12.20;  // decisive downhill sweep into nodal valleys
const SCATTER_IMP: f32     = 1.65;   // controlled ballistic scatter on antinodes
const AIR_DRAG: f32        = 3.20;   // airborne flight damping
const VALLEY_DRAG: f32     = 34.0;   // crisp braking once settled on nodal lines
const KICK_LAUNCH: f32     = 0.95;   // extra antinode energy on beat_pulse
const RIDGE_WIDTH: f32     = 0.012;  // physical sand pile half-width
const SWITCH_DEADBAND: f32 = 0.84;   // steady hysteresis radius
const TRANSIENT_BAND: f32  = 0.62;   // tighter threshold on onsets or flux
const DEBOUNCE_FRAMES: u32 = 9u;     // ~0.15s anti-chatter guard
const NOISE_FLOOR: f32     = 0.0014; // suppresses faint high-bin hiss
const INV_SQRT2: f32       = 0.70710678;

var<workgroup> wg_bin_e: array<f32, 64>;
var<workgroup> wg_bin_f: array<f32, 64>;
var<workgroup> wg_target: vec4<f32>; // (gm [0..6], gdn [0..5], ga [0..12), gbeta [0..3])
var<workgroup> wg_total_e: f32;

// # Particle Lattice & Motion State (`p.vel` + `p.state`)
// p.vel:   exact grain velocity (plate units / sec)
// p.color: linear RGBA (`vis_particle_default_color()`, alpha = grain brightness)
// p.state: vec4(lm, ldn, la * 4 + lbeta, (seed_tag + 1) * 16 + debounce)
//          `state.w == 0.0` indicates a freshly cleared / uninitialized particle.
struct CellState {
    lm: u32,       // 0..6  -> m1 = 0.5 + lm * 0.5
    ldn: u32,      // 0..5  -> n1 = m1 + 0.5 + ldn * 0.5
    la: u32,       // 0..11 -> alpha = (la + 0.5) * VIS_PI / 12
    lbeta: u32,    // 0..3  -> beta = lbeta * 0.24 rad
    seed_tag: u32, // 0..127
    debounce: u32, // 0..15
    valid: bool,
}

fn current_seed_tag() -> u32 {
    return u32(floor(clamp(vis_uniforms.seed, 0.0, 0.9999) * 127.0)) & 127u;
}

fn grain_color(lum: f32) -> vec4<f32> {
    let a = select(lum, min(lum * 0.80, 1.0), vis_is_light());
    return vec4<f32>(vis_particle_default_color(), clamp(a, 0.0, 1.0));
}

fn pack_state(lm: u32, ldn: u32, la: u32, lbeta: u32, seed_tag: u32, debounce: u32) -> vec4<f32> {
    return vec4<f32>(
        f32(lm),
        f32(ldn),
        f32((la % 12u) * 4u + (lbeta & 3u)),
        f32(((seed_tag & 127u) + 1u) * 16u + (debounce & 15u)),
    );
}

fn unpack_state(s: vec4<f32>) -> CellState {
    let w = u32(round(max(s.w, 0.0)));
    if (w < 16u) {
        return CellState(1u, 1u, 3u, 0u, 0u, 0u, false);
    }
    let lm       = min(u32(round(max(s.x, 0.0))), 6u);
    let ldn      = min(u32(round(max(s.y, 0.0))), 5u);
    let ab       = u32(round(max(s.z, 0.0)));
    let la       = (ab / 4u) % 12u;
    let lbeta    = ab & 3u;
    let seed_tag = ((w / 16u) - 1u) & 127u;
    let debounce = w & 15u;
    return CellState(lm, ldn, la, lbeta, seed_tag, debounce, true);
}

fn plate_drive() -> f32 {
    let level = vis_fast_rms();
    let gate  = smoothstep(0.012, 0.042, level);
    return pow(clamp(level * 3.1, 0.0, 1.0), 0.62) * gate;
}

// Short-window (~110ms) perceptually equalized energy and center frequency per bin,
// matching the audio engine's quadratic FFT bin mapping and active track sample rate.
fn eval_bin_short(b: u32) -> vec2<f32> {
    if (b >= 52u) {
        return vec2<f32>(0.0, 16000.0);
    }
    let sr      = max(vis_uniforms.sample_rate, 1.0);
    let max_bin = clamp(round((22000.0 / sr) * 1024.0), f32(VIS_SPECTRUM_LEN + 1u), 512.0);
    let extra   = max(max_bin - f32(VIS_SPECTRUM_LEN + 1u), 0.0);
    let t0      = f32(b) / 64.0;
    let t1      = f32(b + 1u) / 64.0;
    let s0      = min(1.0 + f32(b) + round(t0 * t0 * extra), max_bin - 1.0);
    let s1      = min(max(1.0 + f32(b + 1u) + round(t1 * t1 * extra), s0 + 1.0), max_bin);
    let width   = s1 - s0;
    let c_idx   = 0.5 * (s0 + s1 - 1.0);
    let freq    = c_idx * (sr / 1024.0);

    let raw = vis_audio.spectrum_history[0u * VIS_SPECTRUM_LEN + b] * 0.26
            + vis_audio.spectrum_history[1u * VIS_SPECTRUM_LEN + b] * 0.22
            + vis_audio.spectrum_history[2u * VIS_SPECTRUM_LEN + b] * 0.18
            + vis_audio.spectrum_history[3u * VIS_SPECTRUM_LEN + b] * 0.14
            + vis_audio.spectrum_history[4u * VIS_SPECTRUM_LEN + b] * 0.10
            + vis_audio.spectrum_history[5u * VIS_SPECTRUM_LEN + b] * 0.06
            + vis_audio.spectrum_history[6u * VIS_SPECTRUM_LEN + b] * 0.04;

    let eq = sqrt(width) * min(pow(freq / 150.0, 0.52), 5.5);
    let e  = pow(clamp(max(raw - NOISE_FLOOR, 0.0) * eq * 1.35, 0.0, 2.5), 0.75);
    return vec2<f32>(e, freq);
}

// Open symmetric Chladni standing-wave field with exact analytical gradient.
fn eval_chladni_cell(pos: vec2<f32>, cs: CellState, plate_scale: f32) -> vec3<f32> {
    let m1    = 0.5 + f32(cs.lm) * 0.5;
    let n1    = m1 + 0.5 + f32(cs.ldn) * 0.5;
    let alpha = (f32(cs.la) + 0.5) * (VIS_PI / 12.0);
    let beta  = f32(cs.lbeta) * 0.24;

    let q  = pos * plate_scale;
    let ca = cos(alpha);
    let sa = sin(alpha);

    let a1 = n1 * VIS_PI * q.x;
    let a2 = m1 * VIS_PI * q.y;
    let b1 = m1 * VIS_PI * q.x;
    let b2 = n1 * VIS_PI * q.y;

    let ca1 = cos(a1); let sa1 = sin(a1);
    let ca2 = cos(a2); let sa2 = sin(a2);
    let cb1 = cos(b1); let sb1 = sin(b1);
    let cb2 = cos(b2); let sb2 = sin(b2);

    var u  = ca * (ca1 * ca2) + sa * (cb1 * cb2);
    var gx = ca * (-n1 * VIS_PI * sa1 * ca2) + sa * (-m1 * VIS_PI * sb1 * cb2);
    var gy = ca * (-m1 * VIS_PI * ca1 * sa2) + sa * (-n1 * VIS_PI * cb1 * sb2);

    if (cs.lbeta > 0u) {
        let cb = cos(beta);
        let sb = sin(beta);
        let m2 = m1 + 0.5;
        let n2 = n1 + 0.5;

        let rx = (q.x + q.y) * INV_SQRT2;
        let ry = (q.y - q.x) * INV_SQRT2;

        let d1 = n2 * VIS_PI * rx;
        let d2 = m2 * VIS_PI * ry;
        let e1 = m2 * VIS_PI * rx;
        let e2 = n2 * VIS_PI * ry;

        let cd1 = cos(d1); let sd1 = sin(d1);
        let cd2 = cos(d2); let sd2 = sin(d2);
        let ce1 = cos(e1); let se1 = sin(e1);
        let ce2 = cos(e2); let se2 = sin(e2);

        let u2  = INV_SQRT2 * (cd1 * cd2 + ce1 * ce2);
        let g2a = INV_SQRT2 * (-n2 * VIS_PI * sd1 * cd2 - m2 * VIS_PI * se1 * ce2);
        let g2b = INV_SQRT2 * (-m2 * VIS_PI * cd1 * sd2 - n2 * VIS_PI * ce1 * se2);
        let g2x = (g2a - g2b) * INV_SQRT2;
        let g2y = (g2a + g2b) * INV_SQRT2;

        u  = cb * u  + sb * u2;
        gx = cb * gx + sb * g2x;
        gy = cb * gy + sb * g2y;
    }

    return vec3<f32>(u, gx * plate_scale, gy * plate_scale);
}

// # Sand Grain Compute Simulation
@compute @workgroup_size(64)
fn sim(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let bf = eval_bin_short(lid.x);
    wg_bin_e[lid.x] = bf.x;
    wg_bin_f[lid.x] = bf.y;
    workgroupBarrier();

    if (lid.x == 0u) {
        var pref: array<f32, 53>;
        pref[0] = 0.0;
        for (var b: u32 = 0u; b < 52u; b = b + 1u) {
            pref[b + 1u] = pref[b] + wg_bin_e[b];
        }

        let total_raw  = pref[52];
        let global_avg = max(total_raw / 52.0, 1e-5);

        var sum_w   = 0.0;
        var sum_lf  = 0.0;
        var sum_lf2 = 0.0;
        var mid_w   = 0.0;
        var pc_e: array<f32, 12>;
        for (var i: u32 = 0u; i < 12u; i = i + 1u) {
            pc_e[i] = 0.0;
        }

        for (var b: u32 = 0u; b < 52u; b = b + 1u) {
            let e    = wg_bin_e[b];
            let freq = wg_bin_f[b];
            if (e <= 1e-5) {
                continue;
            }

            var lo = 0u;
            if (b >= 5u) {
                lo = b - 5u;
            }
            let hi        = min(b + 6u, 52u);
            let local_avg = (pref[hi] - pref[lo]) / f32(hi - lo);

            let floor_e = mix(global_avg * 0.45, local_avg * 0.72, 0.62);
            let prom    = max(e - floor_e, 0.0) / global_avg;
            let w_spec  = pow(prom, 1.12) * 0.68 + (e / global_avg) * 0.32;

            let lf = clamp((log2(freq) - 5.643856) / 7.906891, 0.0, 1.0);
            sum_w   += w_spec;
            sum_lf  += w_spec * lf;
            sum_lf2 += w_spec * lf * lf;

            if (freq >= 250.0 && freq <= 3600.0) {
                mid_w += w_spec;
            }

            if (freq >= 100.0 && freq <= 4000.0) {
                let midi = 69.0 + 12.0 * log2(freq / 440.0);
                let pc   = u32(max(round(midi), 0.0)) % 12u;
                pc_e[pc] += w_spec;
            }
        }

        let inv_w     = 1.0 / max(sum_w, 1e-5);
        let spec_c    = sum_lf * inv_w;
        let spec_var  = max(sum_lf2 * inv_w - spec_c * spec_c, 0.0);
        let spec_s    = sqrt(spec_var);
        let mid_share = clamp(mid_w * inv_w, 0.0, 1.0);

        let c_norm = clamp((spec_c - 0.20) / 0.52, 0.0, 1.0);
        let s_norm = clamp((spec_s - 0.09) / 0.21, 0.0, 1.0);

        var pc_sum = 0.0;
        for (var i: u32 = 0u; i < 12u; i = i + 1u) {
            pc_sum += pc_e[i];
        }
        let pc_mean = pc_sum / 12.0;

        var fx         = 0.0;
        var fy         = 0.0;
        var f_peak_sum = 0.0;
        for (var i: u32 = 0u; i < 12u; i = i + 1u) {
            let excess = max(pc_e[i] - pc_mean * 0.55, 0.0);
            let cw     = pow(excess, 1.15);
            let f_idx  = f32((i * 7u) % 12u);
            let ang    = f_idx * (VIS_TAU / 12.0);
            fx         += cw * cos(ang);
            fy         += cw * sin(ang);
            f_peak_sum += cw;
        }

        let tonal_coh = clamp(length(vec2<f32>(fx, fy)) / max(f_peak_sum, 1e-5), 0.0, 1.0);
        let anchor    = vec2<f32>(cos(c_norm * VIS_PI), sin(c_norm * VIS_PI)) * (f_peak_sum * 0.06 + 1e-4);
        let h_vec     = vec2<f32>(fx, fy) + anchor;
        let fifth_u   = fract(atan2(h_vec.y, h_vec.x) / VIS_TAU + 0.5 + vis_uniforms.seed);

        let k_total = mix(1.5, 7.5, c_norm);
        let aspect  = mix(0.17, 0.47, mid_share * 0.58 + s_norm * 0.42);

        let m1_f = clamp(k_total * aspect, 0.5, 3.5);
        let dn_f = clamp(k_total * (1.0 - 1.65 * aspect), 0.5, 3.0);

        let gm     = clamp((m1_f - 0.5) * 2.0, 0.0, 6.0);
        let gdn    = clamp((dn_f - 0.5) * 2.0, 0.0, 5.0);
        let ga     = fifth_u * 12.0;
        let beta_n = clamp((s_norm * 0.62 + (1.0 - tonal_coh) * 0.38 - 0.20) * 1.45, 0.0, 1.0);
        let gbeta  = beta_n * 3.0;

        wg_target  = vec4<f32>(gm, gdn, ga, gbeta);
        wg_total_e = total_raw;
    }
    workgroupBarrier();

    let id = gid.x;
    if (id >= vis_particle_count()) {
        return;
    }

    var p       = vis_particles[id];
    let bounds  = vis_bounds();
    let cur_tag = current_seed_tag();
    var cell    = unpack_state(p.state);

    // Pour sand evenly across the viewport on frame 0 or track change.
    if (!cell.valid || cell.seed_tag != cur_tag) {
        let r       = vis_rand3(id, bitcast<u32>(vis_uniforms.seed) ^ 0x51ED270Bu);
        let pos     = (r.xy * 2.0 - vec2<f32>(1.0)) * bounds;
        var init_m  = 1u;
        var init_dn = 2u;
        var init_a  = u32(floor(vis_uniforms.seed * 12.0)) % 12u;
        var init_b  = 0u;
        if (wg_total_e > 0.08) {
            init_m  = min(u32(round(wg_target.x)), 6u);
            init_dn = min(u32(round(wg_target.y)), 5u);
            init_a  = u32(floor(wg_target.z)) % 12u;
            init_b  = min(u32(round(wg_target.w)), 3u);
        }
        let init_lum = 0.32 + 0.14 * r.z;
        vis_particles[id] = VisParticle(
            vis_iso_to_particle(pos),
            vec2<f32>(0.0),
            grain_color(init_lum),
            pack_state(init_m, init_dn, init_a, init_b, cur_tag, 0u),
        );
        return;
    }

    let dt       = vis_uniforms.dt;
    let drive    = plate_drive();
    var vel      = p.vel;
    var debounce = cell.debounce;
    var pos      = vis_particle_to_iso(p.pos);

    // Immediately brake residual motion on brief breaks or silence.
    if (drive <= 0.002) {
        let grain_id = fract(f32(id) * 0.61803399);
        let rest_lum = 0.30 + 0.14 * grain_id;
        if (dot(vel, vel) < 1e-4) {
            vis_particles[id].color = grain_color(rest_lum);
            return;
        }
        vel *= exp(-32.0 * dt);
        pos  = clamp(pos + vel * dt, -bounds, bounds);
        vis_particles[id] = VisParticle(
            vis_iso_to_particle(pos),
            vel,
            grain_color(rest_lum),
            pack_state(cell.lm, cell.ldn, cell.la, cell.lbeta, cur_tag, debounce),
        );
        return;
    }

    // Schmitt-trigger hysteresis latch.
    if (debounce > 0u) {
        debounce = debounce - 1u;
    }

    let tgt    = wg_target;
    let dm     = abs(tgt.x - f32(cell.lm));
    let ddn    = abs(tgt.y - f32(cell.ldn));
    let da_raw = abs(tgt.z - (f32(cell.la) + 0.5));
    let da     = min(da_raw, 12.0 - da_raw);
    let db     = abs(tgt.w - f32(cell.lbeta));
    let shift  = sqrt(dm * dm + ddn * ddn + (da * 0.58) * (da * 0.58) + (db * 0.72) * (db * 0.72));

    let kick      = clamp(vis_uniforms.beat_pulse, 0.0, 1.0);
    let flux      = clamp(vis_uniforms.flux, 0.0, 1.0);
    let transient = (vis_uniforms.onset > 0.5) || (flux > 0.38);
    let band      = select(SWITCH_DEADBAND, TRANSIENT_BAND, transient);

    var switched = false;
    if (debounce == 0u && wg_total_e > 0.08 && drive > 0.12 && shift > band) {
        let nm = min(u32(round(tgt.x)), 6u);
        let nd = min(u32(round(tgt.y)), 5u);
        let na = u32(floor(tgt.z)) % 12u;
        let nb = min(u32(round(tgt.w)), 3u);
        if (nm != cell.lm || nd != cell.ldn || na != cell.la || nb != cell.lbeta) {
            cell.lm    = nm;
            cell.ldn   = nd;
            cell.la    = na;
            cell.lbeta = nb;
            debounce   = DEBOUNCE_FRAMES;
            switched   = true;
        }
    }

    let plate_scale = mix(0.90, 1.08, vis_hash11(vis_uniforms.seed * 47.3 + 2.1));

    let f        = eval_chladni_cell(pos, cell, plate_scale);
    let u        = f.x;
    let grad     = f.yz;
    let amp      = abs(u);
    let grad_len = length(grad);
    let d_node   = amp / max(grad_len, 0.45);

    let treble    = clamp(vis_uniforms.treble * 3.5, 0.0, 1.0);
    let grain_id  = fract(f32(id) * 0.61803399);
    let lightness = 0.72 + 0.56 * grain_id;

    let r        = vis_rand3(id, vis_uniforms.frame);
    let ang      = r.x * VIS_TAU;
    let rand_dir = vec2<f32>(cos(ang), sin(ang));

    if (switched) {
        let shatter_s = clamp(shift * 0.62, 0.50, 1.25);
        let shatter   = (0.20 + 1.85 * pow(amp, 0.72)) * shatter_s * (0.55 + 0.45 * drive) * lightness * (0.45 + 0.55 * r.y);
        vel += rand_dir * shatter;
    }

    let ridge_w = RIDGE_WIDTH * (0.82 + 0.36 * grain_id);
    let settle  = exp(-(d_node * d_node) / max(ridge_w * ridge_w, 1e-5));

    let down_dir    = select(vec2<f32>(0.0), -sign(u) * (grad / grad_len), grad_len > 0.05);
    let slope_gate  = smoothstep(0.0018, 0.026, d_node);
    let slope_force = down_dir * (SLOPE_ACCEL * drive * (1.0 + 0.65 * kick + 0.30 * flux) * slope_gate * (0.80 + 0.40 * lightness));

    let hilltop     = smoothstep(0.28, 0.04, grad_len) * smoothstep(0.22, 0.55, amp) * 0.55;
    let anti_shake  = (pow(amp, 1.25) + hilltop) * (1.0 + KICK_LAUNCH * kick + 0.50 * flux);
    let ridge_fizz  = (0.004 + 0.065 * kick * kick + 0.035 * flux + 0.025 * treble) * settle;
    let scatter_mag = SCATTER_IMP * drive * (anti_shake + ridge_fizz) * lightness * (0.30 + 0.70 * r.y);

    vel += slope_force * dt + rand_dir * (scatter_mag * sqrt(dt));

    let drag_rate = mix(AIR_DRAG, VALLEY_DRAG, settle * (1.0 - 0.18 * kick));
    vel *= exp(-drag_rate * dt);

    let spd = length(vel);
    if (spd > MAX_SPEED) {
        vel *= MAX_SPEED / spd;
    }

    pos += vel * dt;

    if (pos.x >  bounds.x) { pos.x =  2.0 * bounds.x - pos.x; vel.x = -abs(vel.x) * 0.40; }
    if (pos.x < -bounds.x) { pos.x = -2.0 * bounds.x - pos.x; vel.x =  abs(vel.x) * 0.40; }
    if (pos.y >  bounds.y) { pos.y =  2.0 * bounds.y - pos.y; vel.y = -abs(vel.y) * 0.40; }
    if (pos.y < -bounds.y) { pos.y = -2.0 * bounds.y - pos.y; vel.y =  abs(vel.y) * 0.40; }
    pos = clamp(pos, -bounds, bounds);

    let motion_t  = clamp(spd * 0.48 + amp * 0.28, 0.0, 1.0);
    let grain_lum = clamp(mix(0.30 + 0.14 * grain_id, 0.40 + 0.12 * grain_id, motion_t), 0.26, 0.56);

    vis_particles[id] = VisParticle(
        vis_iso_to_particle(pos),
        vel,
        grain_color(grain_lum),
        pack_state(cell.lm, cell.ldn, cell.la, cell.lbeta, cur_tag, debounce),
    );
}

// # Anodized Resonance Plate Surface
@fragment
fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(vis_theme_backdrop(in.uv) + vis_dither(in.position.xy), 1.0);
}
