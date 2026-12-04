use std::{collections::HashMap, sync::Arc};

use iced::{
    Length, wgpu,
    widget::{self, shader},
};

use super::fft::{CHROMA_LEN, HISTORY_LEN, SPECTRUM_HISTORY_SIZE, Spectrum, SpectrumLiveness};
use crate::{
    gui::{common::Message, style::Theme},
    resource::{
        self,
        config::{self, VisualizerEffect},
        visualizer::CustomVisualizers,
    },
};

const BLIT: &str = include_str!("../../../../visualizers/common/blit.wgsl");
const SHADER_HEADER: &str = include_str!("../../../../visualizers/common/header.wgsl");
const PARTICLE_HEADER: &str = include_str!("../../../../visualizers/common/particle.wgsl");
const PARTICLE_WORKGROUP_SIZE: u32 = 64;
const PARTICLE_STRIDE_BYTES: u64 = 48; // VisParticle: pos(vec2) + vel(vec2) + color(vec4) + state(vec4)
const FEEDBACK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const BINS: usize = 64;
const WAVEFORM_LEN: usize = 256;
const REQUIRED_FRAGMENT_STORAGE_BUFFERS: u32 = 1;
const REQUIRED_PARTICLE_STORAGE_BUFFERS: u32 = 2;

fn shader_source_body(effect: &VisualizerEffect) -> Option<&'static str> {
    match effect {
        VisualizerEffect::ChladniPlate => Some(include_str!("../../../../visualizers/effects/chladni_plate.wgsl")),
        VisualizerEffect::ChromagramAstrolabe => Some(include_str!(
            "../../../../visualizers/effects/chromagram_astrolabe.wgsl"
        )),
        VisualizerEffect::LiquidMarbling => Some(include_str!("../../../../visualizers/effects/liquid_marbling.wgsl")),
        VisualizerEffect::PhosphorVectorscope => Some(include_str!(
            "../../../../visualizers/effects/phosphor_vectorscope.wgsl"
        )),
        VisualizerEffect::PillarSpectrum => Some(include_str!("../../../../visualizers/effects/pillar_spectrum.wgsl")),
        VisualizerEffect::RidgelineTerrain => {
            Some(include_str!("../../../../visualizers/effects/ridgeline_terrain.wgsl"))
        }
        VisualizerEffect::ShimmerLattice => Some(include_str!("../../../../visualizers/effects/shimmer_lattice.wgsl")),
        VisualizerEffect::TectonicMosaic => Some(include_str!("../../../../visualizers/effects/tectonic_mosaic.wgsl")),
        VisualizerEffect::WavePool => Some(include_str!("../../../../visualizers/effects/wave_pool.wgsl")),
        VisualizerEffect::Custom(_) => None,
    }
}

/// Uniform data uploaded to the GPU each frame (192 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 2],
    time: f32,
    dt: f32,
    bass: f32,
    mids: f32,
    treble: f32,
    progress: f32,
    audio_time: f32,
    bass_time: f32,
    mid_time: f32,
    beat_pulse: f32,
    beat_count: f32,
    onset: f32,
    centroid: f32,
    flatness: f32,
    rms: f32,
    mouse_x: f32,
    mouse_y: f32,
    history_frame: u32,
    treble_time: f32,
    energy_time: f32,
    energy_smooth: f32,
    flux: f32,
    bpm: f32,
    beat_phase: f32,
    dominant_pitch: i32,
    seed: f32,
    theme_bg: [f32; 4],
    theme_fg: [f32; 4],
    theme_accent: [f32; 4],
    theme_is_light: u32,
    frame: u32,
    sample_rate: f32,
    scale_factor: f32,
    duration: f32,
    position: f32,
    stereo_balance: f32,
    stereo_width: f32,
}

// Ensure padding alignment with WGSL.
const _: () = assert!(std::mem::size_of::<Uniforms>() == 192);

/// Audio analysis arrays uploaded to the GPU each frame (37,168 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct AudioData {
    history: [[f32; 4]; HISTORY_LEN],
    waveform: [[f32; 2]; WAVEFORM_LEN],
    spectrum: [f32; BINS],
    chroma: [f32; CHROMA_LEN],
    spectrum_history: [f32; SPECTRUM_HISTORY_SIZE],
}

// Ensure padding alignment with WGSL.
const _: () = assert!(std::mem::size_of::<AudioData>() == 37_168);

#[derive(Debug)]
pub struct Visualizer {
    effect: VisualizerEffect,
    custom_source: Option<Arc<str>>,
    custom_generation: u64,
    spectrum: Spectrum,
    time: f32,
    dt: f32,
    progress: f32,
    duration: f32,
    position: f32,
    paused: bool,
    theme_bg: [f32; 4],
    theme_fg: [f32; 4],
    theme_accent: [f32; 4],
    theme_is_light: u32,
}

impl Visualizer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        effect: VisualizerEffect,
        custom_visualizers: &CustomVisualizers,
        spectrum: &Spectrum,
        time: f32,
        dt: f32,
        progress: f32,
        duration: f32,
        position: f32,
        paused: bool,
        theme: &Theme,
        vis_theme: Option<config::Theme>,
    ) -> Self {
        let colors = theme.visualizer_colors(vis_theme);
        let custom_source = match &effect {
            VisualizerEffect::Custom(name) => custom_visualizers.get(name),
            _ => None,
        };

        Self {
            effect,
            custom_source,
            custom_generation: custom_visualizers.generation(),
            spectrum: spectrum.clone(),
            time,
            dt,
            progress,
            duration,
            position,
            paused,
            theme_bg: colors.bg,
            theme_fg: colors.fg,
            theme_accent: colors.accent,
            theme_is_light: colors.is_light,
        }
    }
}

#[derive(Debug)]
pub struct VisualizerPrimitive {
    id: u128,
    liveness: SpectrumLiveness,
    effect: VisualizerEffect,
    custom_source: Option<Arc<str>>,
    custom_generation: u64,
    audio: Box<AudioData>,
    uniforms: Uniforms,
    paused: bool,
}

impl<Message> shader::Program<Message> for Visualizer {
    type State = ();
    type Primitive = VisualizerPrimitive;

    fn draw(&self, _state: &Self::State, cursor: iced::mouse::Cursor, bounds: iced::Rectangle) -> Self::Primitive {
        let snap = self.spectrum.snapshot();
        let mut audio: Box<AudioData> = Box::new(bytemuck::Zeroable::zeroed());

        let n_bins = snap.bins.len().min(BINS);
        audio.spectrum[..n_bins].copy_from_slice(&snap.bins[..n_bins]);

        let n_hist = snap.history.len().min(HISTORY_LEN);
        audio.history[..n_hist].copy_from_slice(&snap.history[..n_hist]);

        let n_wave = snap.waveform.len().min(WAVEFORM_LEN);
        audio.waveform[..n_wave].copy_from_slice(&snap.waveform[..n_wave]);

        audio.chroma = snap.chroma;

        let n_spec_hist = snap.spectrum_history.len().min(SPECTRUM_HISTORY_SIZE);
        audio.spectrum_history[..n_spec_hist].copy_from_slice(&snap.spectrum_history[..n_spec_hist]);

        let bass = audio.spectrum[..6].iter().sum::<f32>() / 6.0;
        let mids = audio.spectrum[6..32].iter().sum::<f32>() / 26.0;
        let treble = audio.spectrum[32..].iter().sum::<f32>() / (BINS - 32) as f32;

        let (mouse_x, mouse_y) = if let Some(position) = cursor.position_in(bounds) {
            (
                (position.x / bounds.width).clamp(0.0, 1.0),
                (position.y / bounds.height).clamp(0.0, 1.0),
            )
        } else {
            (-1.0, -1.0)
        };

        VisualizerPrimitive {
            id: self.spectrum.id(),
            liveness: self.spectrum.liveness(),
            effect: self.effect.clone(),
            custom_source: self.custom_source.clone(),
            custom_generation: self.custom_generation,
            audio,
            uniforms: Uniforms {
                size: [bounds.width, bounds.height],
                time: self.time,
                dt: self.dt,
                bass,
                mids,
                treble,
                progress: self.progress,
                audio_time: snap.audio_time,
                bass_time: snap.bass_time,
                mid_time: snap.mid_time,
                beat_pulse: snap.beat_pulse,
                beat_count: snap.beat_count,
                onset: snap.onset,
                centroid: snap.centroid,
                flatness: snap.flatness,
                rms: snap.rms,
                mouse_x,
                mouse_y,
                history_frame: snap.history_frame as u32,
                treble_time: snap.treble_time,
                energy_time: snap.energy_time,
                energy_smooth: snap.energy_smooth,
                flux: snap.flux,
                bpm: snap.bpm,
                beat_phase: snap.beat_phase,
                dominant_pitch: snap.dominant_pitch,
                seed: snap.seed,
                theme_bg: self.theme_bg,
                theme_fg: self.theme_fg,
                theme_accent: self.theme_accent,
                theme_is_light: self.theme_is_light,
                frame: 0,
                sample_rate: snap.sample_rate as f32,
                scale_factor: 1.0,
                duration: self.duration,
                position: self.position,
                stereo_balance: snap.stereo_balance,
                stereo_width: snap.stereo_width,
            },
            paused: self.paused,
        }
    }
}

struct CompiledShader {
    user_pipeline: wgpu::RenderPipeline,
    particle_count: Option<u32>,
    particle_compute_pipeline: Option<wgpu::ComputePipeline>,
    particle_render_pipeline: Option<wgpu::RenderPipeline>,
    particle_render_pipeline_light: Option<wgpu::RenderPipeline>,
}

/// Shift WGSL line numbers in wgpu/naga validation diagnostics so they refer
/// to the user's shader body instead of the concatenated header + body.
fn adjust_shader_error_lines(err: &str, header_lines: usize) -> String {
    if header_lines == 0 {
        return err.to_string();
    }

    let loc_re = regex::Regex::new(r"wgsl:(\d+):(\d+)").unwrap();
    let gutter_re = regex::Regex::new(r"(?m)^(\s*)(\d+)(\s*│)").unwrap();

    let mut adjusted = false;
    let pass1 = loc_re.replace_all(err, |caps: &regex::Captures<'_>| {
        let Ok(line) = caps[1].parse::<usize>() else {
            return caps[0].to_string();
        };
        let col = &caps[2];
        if line > header_lines {
            adjusted = true;
            format!("wgsl:{}:{col}", line - header_lines)
        } else {
            adjusted = true;
            format!("wgsl:{line}:{col} (in built-in header)")
        }
    });

    let pass2 = gutter_re.replace_all(&pass1, |caps: &regex::Captures<'_>| {
        let Ok(line) = caps[2].parse::<usize>() else {
            return caps[0].to_string();
        };
        if line > header_lines {
            adjusted = true;
            format!("{}{}{}", &caps[1], line - header_lines, &caps[3])
        } else {
            caps[0].to_string()
        }
    });

    if adjusted {
        pass2.into_owned()
    } else {
        format!("{err} (note: {header_lines} built-in header lines were prepended)")
    }
}

impl shader::Primitive for VisualizerPrimitive {
    type Pipeline = VisualizerPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &iced::Rectangle,
        viewport: &shader::Viewport,
    ) {
        let scale_factor = viewport.scale_factor();
        let max_dim = pipeline.max_texture_dimension_2d as f32;
        let physical_width = (bounds.width * scale_factor).round().clamp(1.0, max_dim) as u32;
        let physical_height = (bounds.height * scale_factor).round().clamp(1.0, max_dim) as u32;

        if pipeline.custom_generation != self.custom_generation {
            pipeline.shaders.retain(|effect, _| !effect.is_custom());
            pipeline.custom_generation = self.custom_generation;
            for inst in pipeline.instances.values_mut() {
                if inst.last_effect.as_ref().is_some_and(VisualizerEffect::is_custom) {
                    inst.frame_counter = 0;
                    inst.particle_needs_clear = true;
                    inst.needs_redraw = true;
                }
            }
        }

        pipeline.ensure_shader_compiled(&self.effect, self.custom_source.as_deref(), device);
        let Some(compiled) = pipeline.shaders.get(&self.effect).and_then(Option::as_ref) else {
            return;
        };
        let user_pipeline = compiled.user_pipeline.clone();
        let particle_count = compiled.particle_count;
        let particle_compute_pipeline = compiled.particle_compute_pipeline.clone();
        let particle_render_pipeline = if self.uniforms.theme_is_light != 0 {
            compiled.particle_render_pipeline_light.clone()
        } else {
            compiled.particle_render_pipeline.clone()
        };

        let Some(user_layout) = pipeline.fragment_bind_group_layout.clone() else {
            return;
        };
        let blit_layout = pipeline.blit_bind_group_layout.clone();
        let particle_layout = pipeline.particle_bind_group_layout.clone();
        let sampler = pipeline.sampler.clone();

        let instance = pipeline.get_or_create_instance(
            self.id,
            &self.liveness,
            &self.effect,
            device,
            physical_width,
            physical_height,
        );

        // Lazily allocate or resize particle buffer when using a particle shader.
        if let Some(count) = particle_count
            && (instance.particle_buffer.is_none() || instance.particle_capacity != count)
        {
            let particle_layout = particle_layout.as_ref().unwrap();
            let pbuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer particles"),
                size: count as u64 * PARTICLE_STRIDE_BYTES,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let pbg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("visualizer particle bind group"),
                layout: particle_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: pbuf.as_entire_binding(),
                }],
            });
            instance.particle_buffer = Some(pbuf);
            instance.particle_bind_group = Some(pbg);
            instance.particle_capacity = count;
            instance.particle_needs_clear = true;
        }

        if instance.size != (physical_width, physical_height) {
            let w = physical_width;
            let h = physical_height;
            let make_tex = |label: &str| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FEEDBACK_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            };

            instance.textures[0] = make_tex("visualizer tex 0");
            instance.textures[1] = make_tex("visualizer tex 1");
            instance.views[0] = instance.textures[0].create_view(&wgpu::TextureViewDescriptor::default());
            instance.views[1] = instance.textures[1].create_view(&wgpu::TextureViewDescriptor::default());

            let make_user_bg = |view_to_read: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer user bind group"),
                    layout: &user_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: instance.uniform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: instance.audio_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(view_to_read),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                    ],
                })
            };

            instance.user_bind_groups[0] = make_user_bg(&instance.views[1]);
            instance.user_bind_groups[1] = make_user_bg(&instance.views[0]);

            let make_blit_bg = |view: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer blit bind group"),
                    layout: &blit_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                    ],
                })
            };

            instance.blit_bind_groups[0] = make_blit_bg(&instance.views[0]);
            instance.blit_bind_groups[1] = make_blit_bg(&instance.views[1]);

            instance.size = (w, h);
            instance.needs_redraw = true;
        }

        // Redraw immediately if the effect or theme changed while paused.
        let current_theme = (
            self.uniforms.theme_bg,
            self.uniforms.theme_fg,
            self.uniforms.theme_accent,
            self.uniforms.theme_is_light,
        );
        if instance.last_theme != current_theme {
            instance.last_theme = current_theme;
            instance.needs_redraw = true;
        }
        if instance.last_effect.as_ref() != Some(&self.effect) {
            instance.last_effect = Some(self.effect.clone());
            instance.frame_counter = 0;
            instance.particle_needs_clear = true;
            instance.needs_redraw = true;
        }

        let uniform_copy = Uniforms {
            size: [physical_width as f32, physical_height as f32],
            dt: self.uniforms.dt.min(1.0 / 30.0),
            frame: instance.frame_counter,
            scale_factor,
            ..self.uniforms
        };
        queue.write_buffer(&instance.uniform_buffer, 0, bytemuck::bytes_of(&uniform_copy));
        queue.write_buffer(&instance.audio_buffer, 0, bytemuck::bytes_of(self.audio.as_ref()));

        if !self.paused || instance.needs_redraw {
            instance.front = 1 - instance.front;
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("visualizer feedback encoder"),
            });

            if instance.needs_redraw {
                let _clear_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("visualizer feedback clear pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &instance.views[1 - instance.front],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
            }

            if let Some(count) = particle_count {
                if instance.particle_needs_clear
                    && let Some(pbuf) = instance.particle_buffer.as_ref()
                {
                    encoder.clear_buffer(pbuf, 0, None);
                }

                let pbg = instance.particle_bind_group.as_ref().unwrap();
                let pcompute = particle_compute_pipeline.as_ref().unwrap();

                {
                    let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("visualizer particle sim pass"),
                        timestamp_writes: None,
                    });
                    compute_pass.set_pipeline(pcompute);
                    compute_pass.set_bind_group(0, &instance.user_bind_groups[instance.front], &[]);
                    compute_pass.set_bind_group(1, pbg, &[]);
                    compute_pass.dispatch_workgroups(count.div_ceil(PARTICLE_WORKGROUP_SIZE), 1, 1);
                }
            }

            {
                let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("visualizer feedback pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &instance.views[instance.front],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                render_pass.set_pipeline(&user_pipeline);
                render_pass.set_bind_group(0, &instance.user_bind_groups[instance.front], &[]);
                render_pass.draw(0..6, 0..1);

                if let Some(count) = particle_count {
                    let prender = particle_render_pipeline.as_ref().unwrap();
                    let pbuf = instance.particle_buffer.as_ref().unwrap();
                    render_pass.set_pipeline(prender);
                    render_pass.set_bind_group(0, &instance.user_bind_groups[instance.front], &[]);
                    render_pass.set_vertex_buffer(0, pbuf.slice(..));
                    render_pass.draw(0..count, 0..1);
                }
            }
            queue.submit(Some(encoder.finish()));
            instance.frame_counter = instance.frame_counter.wrapping_add(1);
            instance.particle_needs_clear = false;
            instance.needs_redraw = false;
        }

        pipeline.instances.retain(|_, inst| inst.liveness.is_alive());
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        if !matches!(pipeline.shaders.get(&self.effect), Some(Some(_))) {
            return false;
        }
        let Some(instance) = pipeline.instances.get(&(self.id, self.effect.clone())) else {
            return false;
        };

        render_pass.set_pipeline(&pipeline.blit_pipeline);
        render_pass.set_bind_group(0, &instance.blit_bind_groups[instance.front], &[]);
        render_pass.draw(0..6, 0..1);
        true
    }
}

pub struct InstanceBuffers {
    liveness: SpectrumLiveness,
    uniform_buffer: wgpu::Buffer,
    audio_buffer: wgpu::Buffer,
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    user_bind_groups: [wgpu::BindGroup; 2],
    blit_bind_groups: [wgpu::BindGroup; 2],
    size: (u32, u32),
    front: usize,
    needs_redraw: bool,
    last_theme: ([f32; 4], [f32; 4], [f32; 4], u32),
    last_effect: Option<VisualizerEffect>,
    frame_counter: u32,
    particle_buffer: Option<wgpu::Buffer>,
    particle_bind_group: Option<wgpu::BindGroup>,
    particle_capacity: u32,
    particle_needs_clear: bool,
}

pub struct VisualizerPipeline {
    shaders: HashMap<VisualizerEffect, Option<CompiledShader>>,
    blit_pipeline: wgpu::RenderPipeline,
    fragment_bind_group_layout: Option<wgpu::BindGroupLayout>,
    blit_bind_group_layout: wgpu::BindGroupLayout,
    particle_bind_group_layout: Option<wgpu::BindGroupLayout>,
    max_compute_workgroups_per_dimension: u32,
    max_storage_buffer_binding_size: u64,
    max_texture_dimension_2d: u32,
    sampler: wgpu::Sampler,
    instances: HashMap<(u128, VisualizerEffect), InstanceBuffers>,
    custom_generation: u64,
}

impl VisualizerPipeline {
    fn ensure_shader_compiled(
        &mut self,
        effect: &VisualizerEffect,
        custom_source: Option<&str>,
        device: &wgpu::Device,
    ) {
        if self.shaders.contains_key(effect) {
            return;
        }

        let Some(fragment_bind_group_layout) = self.fragment_bind_group_layout.as_ref() else {
            log::warn!(
                "Skipping visualizer shader '{}': GPU does not meet visualizer requirements",
                effect.label()
            );
            self.shaders.insert(effect.clone(), None);
            return;
        };

        let Some(body) = shader_source_body(effect).or(custom_source) else {
            log::warn!("Skipping missing custom visualizer shader '{}'", effect.label());
            self.shaders.insert(effect.clone(), None);
            return;
        };

        let metadata = resource::visualizer::Metadata::parse(body);
        let particle_count = metadata.particles;

        if let Some(count) = particle_count {
            let required_workgroups = count.div_ceil(PARTICLE_WORKGROUP_SIZE);
            let required_bytes = count as u64 * PARTICLE_STRIDE_BYTES;
            if self.particle_bind_group_layout.is_none()
                || required_workgroups > self.max_compute_workgroups_per_dimension
                || required_bytes > self.max_storage_buffer_binding_size
            {
                log::warn!(
                    "Skipping visualizer shader '{}': GPU does not meet particle compute requirements (particles={count}, workgroups={required_workgroups}, bytes={required_bytes})",
                    effect.label()
                );
                self.shaders.insert(effect.clone(), None);
                return;
            }
        }

        let (shader_source, header_lines) = if particle_count.is_some() {
            let prefix = format!("{SHADER_HEADER}\n{PARTICLE_HEADER}\n");
            let lines = prefix.lines().count();
            (format!("{prefix}{body}"), lines)
        } else {
            let prefix = format!("{SHADER_HEADER}\n");
            let lines = prefix.lines().count();
            (format!("{prefix}{body}"), lines)
        };

        device.push_error_scope(wgpu::ErrorFilter::Internal);
        device.push_error_scope(wgpu::ErrorFilter::Validation);

        let shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(effect.label()),
            source: wgpu::ShaderSource::Wgsl(shader_source.into()),
        });

        let user_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("visualizer user pipeline layout"),
            bind_group_layouts: &[fragment_bind_group_layout],
            push_constant_ranges: &[],
        });

        let user_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("visualizer user pipeline"),
            cache: None,
            layout: Some(&user_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader_module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader_module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FEEDBACK_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let (particle_compute_pipeline, particle_render_pipeline, particle_render_pipeline_light) =
            if particle_count.is_some() {
                let particle_bind_group_layout = self.particle_bind_group_layout.as_ref().unwrap();
                let p_compute_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("visualizer particle compute layout"),
                    bind_group_layouts: &[fragment_bind_group_layout, particle_bind_group_layout],
                    push_constant_ranges: &[],
                });

                let p_compute_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("visualizer particle compute pipeline"),
                    cache: None,
                    layout: Some(&p_compute_layout),
                    module: &shader_module,
                    entry_point: Some("sim"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                });

                let p_render_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("visualizer particle render layout"),
                    bind_group_layouts: &[fragment_bind_group_layout],
                    push_constant_ranges: &[],
                });

                let make_p_render = |label: &str, blend: wgpu::BlendState| {
                    let particle_vertex_layout = wgpu::VertexBufferLayout {
                        array_stride: PARTICLE_STRIDE_BYTES as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x2,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: 16,
                                shader_location: 1,
                            },
                        ],
                    };

                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(label),
                        cache: None,
                        layout: Some(&p_render_layout),
                        vertex: wgpu::VertexState {
                            module: &shader_module,
                            entry_point: Some("vis_particle_vs_main"),
                            buffers: &[particle_vertex_layout],
                            compilation_options: wgpu::PipelineCompilationOptions::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &shader_module,
                            entry_point: Some("vis_particle_fs_main"),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: FEEDBACK_FORMAT,
                                blend: Some(blend),
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                            compilation_options: wgpu::PipelineCompilationOptions::default(),
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: wgpu::PrimitiveTopology::PointList,
                            strip_index_format: None,
                            front_face: wgpu::FrontFace::Ccw,
                            cull_mode: None,
                            unclipped_depth: false,
                            polygon_mode: wgpu::PolygonMode::Fill,
                            conservative: false,
                        },
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview: None,
                    })
                };

                let additive_blend = wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                };

                let p_render_dark = make_p_render("visualizer particle render pipeline", additive_blend);
                let p_render_light = make_p_render(
                    "visualizer particle render pipeline (light)",
                    wgpu::BlendState::ALPHA_BLENDING,
                );

                (Some(p_compute_pipeline), Some(p_render_dark), Some(p_render_light))
            } else {
                (None, None, None)
            };

        let validation_err = iced::futures::executor::block_on(device.pop_error_scope());
        let internal_err = iced::futures::executor::block_on(device.pop_error_scope());

        if let Some(err) = validation_err.or(internal_err) {
            let formatted = adjust_shader_error_lines(&err.to_string(), header_lines);
            log::error!("Failed to compile visualizer shader '{}': {formatted}", effect.label());
            self.shaders.insert(effect.clone(), None);
            return;
        }

        self.shaders.insert(
            effect.clone(),
            Some(CompiledShader {
                user_pipeline,
                particle_count,
                particle_compute_pipeline,
                particle_render_pipeline,
                particle_render_pipeline_light,
            }),
        );
    }

    pub fn get_or_create_instance(
        &mut self,
        id: u128,
        liveness: &SpectrumLiveness,
        effect: &VisualizerEffect,
        device: &wgpu::Device,
        phys_width: u32,
        phys_height: u32,
    ) -> &mut InstanceBuffers {
        let sampler = &self.sampler;
        let fragment_layout = self.fragment_bind_group_layout.as_ref().unwrap();
        let blit_layout = &self.blit_bind_group_layout;

        self.instances.entry((id, effect.clone())).or_insert_with(|| {
            let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer uniforms"),
                size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let audio_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer audio"),
                size: std::mem::size_of::<AudioData>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });

            let w = phys_width.max(1);
            let h = phys_height.max(1);
            let make_tex = |label: &str| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FEEDBACK_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            };

            let tex0 = make_tex("visualizer tex 0");
            let tex1 = make_tex("visualizer tex 1");
            let view0 = tex0.create_view(&wgpu::TextureViewDescriptor::default());
            let view1 = tex1.create_view(&wgpu::TextureViewDescriptor::default());

            let make_user_bg = |view_to_read: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer user bind group"),
                    layout: fragment_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: audio_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(view_to_read),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(sampler),
                        },
                    ],
                })
            };

            let bg0 = make_user_bg(&view1);
            let bg1 = make_user_bg(&view0);

            let make_blit_bg = |view: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer blit bind group"),
                    layout: blit_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(sampler),
                        },
                    ],
                })
            };

            let blit_bg0 = make_blit_bg(&view0);
            let blit_bg1 = make_blit_bg(&view1);

            InstanceBuffers {
                liveness: liveness.clone(),
                uniform_buffer,
                audio_buffer,
                textures: [tex0, tex1],
                views: [view0, view1],
                user_bind_groups: [bg0, bg1],
                blit_bind_groups: [blit_bg0, blit_bg1],
                size: (w, h),
                front: 0,
                needs_redraw: true,
                last_theme: ([0.0; 4], [0.0; 4], [0.0; 4], 0),
                last_effect: None,
                frame_counter: 0,
                particle_buffer: None,
                particle_bind_group: None,
                particle_capacity: 0,
                particle_needs_clear: true,
            }
        })
    }
}

impl shader::Pipeline for VisualizerPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let limits = device.limits();
        let supports_visualizer = limits.max_storage_buffers_per_shader_stage >= REQUIRED_FRAGMENT_STORAGE_BUFFERS;
        let supports_particles = supports_visualizer
            && limits.max_storage_buffers_per_shader_stage >= REQUIRED_PARTICLE_STORAGE_BUFFERS
            && limits.max_compute_workgroup_size_x >= PARTICLE_WORKGROUP_SIZE;

        if !supports_visualizer {
            log::warn!(
                "Audio visualizers disabled: GPU supports {} storage buffers per shader stage (need {})",
                limits.max_storage_buffers_per_shader_stage,
                REQUIRED_FRAGMENT_STORAGE_BUFFERS,
            );
        } else if !supports_particles {
            log::warn!(
                "Particle visualizers disabled: GPU compute limits too low (storage_buffers={}, workgroup_size_x={}; need {}, {})",
                limits.max_storage_buffers_per_shader_stage,
                limits.max_compute_workgroup_size_x,
                REQUIRED_PARTICLE_STORAGE_BUFFERS,
                PARTICLE_WORKGROUP_SIZE,
            );
        }

        let blit_shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("visualizer blit shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });

        let fragment_bind_group_layout = supports_visualizer.then(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("visualizer fragment bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX
                            | wgpu::ShaderStages::FRAGMENT
                            | wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: Some(
                                std::num::NonZero::new(std::mem::size_of::<AudioData>() as u64).unwrap(),
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            })
        });

        let blit_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("visualizer blit bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let particle_bind_group_layout = supports_particles.then(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("visualizer particle bind group layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: Some(std::num::NonZero::new(PARTICLE_STRIDE_BYTES).unwrap()),
                    },
                    count: None,
                }],
            })
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("visualizer sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("visualizer blit pipeline layout"),
            bind_group_layouts: &[&blit_bind_group_layout],
            push_constant_ranges: &[],
        });

        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("visualizer blit pipeline"),
            cache: None,
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader_module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader_module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        Self {
            shaders: HashMap::new(),
            blit_pipeline,
            fragment_bind_group_layout,
            blit_bind_group_layout,
            particle_bind_group_layout,
            max_compute_workgroups_per_dimension: limits.max_compute_workgroups_per_dimension,
            max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size as u64,
            max_texture_dimension_2d: limits.max_texture_dimension_2d.max(1),
            sampler,
            instances: HashMap::new(),
            custom_generation: 0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn new(
    effect: VisualizerEffect,
    custom_visualizers: &CustomVisualizers,
    spectrum: &Spectrum,
    time: f32,
    dt: f32,
    progress: f32,
    duration: f32,
    position: f32,
    paused: bool,
    theme: &Theme,
    vis_theme: Option<config::Theme>,
) -> widget::Shader<Message, Visualizer> {
    let program = Visualizer::new(
        effect,
        custom_visualizers,
        spectrum,
        time,
        dt,
        progress,
        duration,
        position,
        paused,
        theme,
        vis_theme,
    );
    shader(program).width(Length::Fill).height(Length::Fill)
}

#[cfg(test)]
mod tests {
    use super::*;

    use test_case::test_case;

    fn validate_wgsl(label: &str, source: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("WGSL parse failed for '{label}':\n{}", e.emit_to_string(source)));

        let mut validator =
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("WGSL validation failed for '{label}':\n{e:?}"));

        module
    }

    fn parse_wgsl_u32_const(source: &str, name: &str) -> u32 {
        let prefix = format!("const {name}: u32 =");
        let line = source
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with(&prefix))
            .unwrap_or_else(|| panic!("Missing WGSL constant `{name}`"));

        let rhs = line
            .strip_prefix(&prefix)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim()
            .trim_end_matches('u');

        rhs.parse::<u32>()
            .unwrap_or_else(|e| panic!("Failed to parse `{name}` from `{line}`: {e}"))
    }

    fn find_struct_layout(module: &naga::Module, name: &str) -> (u32, Vec<(String, u32)>) {
        for (_, ty) in module.types.iter() {
            if ty.name.as_deref() == Some(name)
                && let naga::TypeInner::Struct { members, span } = &ty.inner
            {
                let fields = members
                    .iter()
                    .map(|m| (m.name.clone().unwrap_or_default(), m.offset))
                    .collect();
                return (*span, fields);
            }
        }
        panic!("Missing WGSL struct `{name}`");
    }

    #[test]
    fn blit_shader_is_valid() {
        let module = validate_wgsl("blit.wgsl", BLIT);
        assert!(module.entry_points.iter().any(|ep| ep.name == "vs_main"));
        assert!(module.entry_points.iter().any(|ep| ep.name == "fs_main"));
    }

    #[test]
    fn builtin_shaders_are_valid() {
        for effect in VisualizerEffect::ALL {
            let body = shader_source_body(effect).unwrap();
            let meta = resource::visualizer::Metadata::parse(body);
            let source = if meta.particles.is_some() {
                format!("{SHADER_HEADER}\n{PARTICLE_HEADER}\n{body}")
            } else {
                format!("{SHADER_HEADER}\n{body}")
            };

            let module = validate_wgsl(effect.label(), &source);

            assert!(
                module.entry_points.iter().any(|ep| ep.name == "vs_main"),
                "{}: missing vs_main",
                effect.label()
            );
            assert!(
                module.entry_points.iter().any(|ep| ep.name == "fs_main"),
                "{}: missing fs_main",
                effect.label()
            );

            if meta.particles.is_some() {
                let sim = module
                    .entry_points
                    .iter()
                    .find(|ep| ep.name == "sim")
                    .unwrap_or_else(|| panic!("{}: particle shader missing `sim` entry point", effect.label()));

                assert_eq!(
                    sim.workgroup_size,
                    [PARTICLE_WORKGROUP_SIZE, 1, 1],
                    "{}: `sim` must use @workgroup_size({PARTICLE_WORKGROUP_SIZE})",
                    effect.label()
                );
                assert!(module.entry_points.iter().any(|ep| ep.name == "vis_particle_vs_main"));
                assert!(module.entry_points.iter().any(|ep| ep.name == "vis_particle_fs_main"));
            }
        }
    }

    #[test]
    fn wgsl_uniform_layout_matches_rust() {
        let source = format!(
            "{SHADER_HEADER}\n@fragment fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {{ return vec4<f32>(0.0, 0.0, 0.0, 1.0); }}"
        );
        let module = validate_wgsl("header_layout", &source);
        let (span, fields) = find_struct_layout(&module, "VisUniforms");

        assert_eq!(span as usize, std::mem::size_of::<Uniforms>());

        let expected: &[(&str, usize)] = &[
            ("size", std::mem::offset_of!(Uniforms, size)),
            ("time", std::mem::offset_of!(Uniforms, time)),
            ("dt", std::mem::offset_of!(Uniforms, dt)),
            ("bass", std::mem::offset_of!(Uniforms, bass)),
            ("mids", std::mem::offset_of!(Uniforms, mids)),
            ("treble", std::mem::offset_of!(Uniforms, treble)),
            ("progress", std::mem::offset_of!(Uniforms, progress)),
            ("audio_time", std::mem::offset_of!(Uniforms, audio_time)),
            ("bass_time", std::mem::offset_of!(Uniforms, bass_time)),
            ("mid_time", std::mem::offset_of!(Uniforms, mid_time)),
            ("beat_pulse", std::mem::offset_of!(Uniforms, beat_pulse)),
            ("beat_count", std::mem::offset_of!(Uniforms, beat_count)),
            ("onset", std::mem::offset_of!(Uniforms, onset)),
            ("centroid", std::mem::offset_of!(Uniforms, centroid)),
            ("flatness", std::mem::offset_of!(Uniforms, flatness)),
            ("rms", std::mem::offset_of!(Uniforms, rms)),
            ("mouse_x", std::mem::offset_of!(Uniforms, mouse_x)),
            ("mouse_y", std::mem::offset_of!(Uniforms, mouse_y)),
            ("history_frame", std::mem::offset_of!(Uniforms, history_frame)),
            ("treble_time", std::mem::offset_of!(Uniforms, treble_time)),
            ("energy_time", std::mem::offset_of!(Uniforms, energy_time)),
            ("energy_smooth", std::mem::offset_of!(Uniforms, energy_smooth)),
            ("flux", std::mem::offset_of!(Uniforms, flux)),
            ("bpm", std::mem::offset_of!(Uniforms, bpm)),
            ("beat_phase", std::mem::offset_of!(Uniforms, beat_phase)),
            ("dominant_pitch", std::mem::offset_of!(Uniforms, dominant_pitch)),
            ("seed", std::mem::offset_of!(Uniforms, seed)),
            ("theme_bg", std::mem::offset_of!(Uniforms, theme_bg)),
            ("theme_fg", std::mem::offset_of!(Uniforms, theme_fg)),
            ("theme_accent", std::mem::offset_of!(Uniforms, theme_accent)),
            ("theme_is_light", std::mem::offset_of!(Uniforms, theme_is_light)),
            ("frame", std::mem::offset_of!(Uniforms, frame)),
            ("sample_rate", std::mem::offset_of!(Uniforms, sample_rate)),
            ("scale_factor", std::mem::offset_of!(Uniforms, scale_factor)),
            ("duration", std::mem::offset_of!(Uniforms, duration)),
            ("position", std::mem::offset_of!(Uniforms, position)),
            ("stereo_balance", std::mem::offset_of!(Uniforms, stereo_balance)),
            ("stereo_width", std::mem::offset_of!(Uniforms, stereo_width)),
        ];

        assert_eq!(fields.len(), expected.len());
        for ((wgsl_name, wgsl_offset), (rust_name, rust_offset)) in fields.iter().zip(expected.iter()) {
            assert_eq!(wgsl_name, rust_name, "Uniform field order mismatch");
            assert_eq!(*wgsl_offset as usize, *rust_offset, "Offset mismatch for `{rust_name}`");
        }
    }

    #[test]
    fn wgsl_audio_layout_matches_rust() {
        let source = format!(
            "{SHADER_HEADER}\n@fragment fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {{ return vec4<f32>(vis_audio.spectrum[0], 0.0, 0.0, 1.0); }}"
        );
        let module = validate_wgsl("audio_layout", &source);
        let (span, fields) = find_struct_layout(&module, "VisAudio");

        assert_eq!(span as usize, std::mem::size_of::<AudioData>());

        let expected: &[(&str, usize)] = &[
            ("history", std::mem::offset_of!(AudioData, history)),
            ("waveform", std::mem::offset_of!(AudioData, waveform)),
            ("spectrum", std::mem::offset_of!(AudioData, spectrum)),
            ("chroma", std::mem::offset_of!(AudioData, chroma)),
            ("spectrum_history", std::mem::offset_of!(AudioData, spectrum_history)),
        ];

        assert_eq!(fields.len(), expected.len());
        for ((wgsl_name, wgsl_offset), (rust_name, rust_offset)) in fields.iter().zip(expected.iter()) {
            assert_eq!(wgsl_name, rust_name, "Audio field order mismatch");
            assert_eq!(*wgsl_offset as usize, *rust_offset, "Offset mismatch for `{rust_name}`");
        }
    }

    #[test]
    fn wgsl_particle_layout_and_custom_colored_particles_are_valid() {
        let body = r#"
            // @vis name: Colored Sparkles
            // @vis particles: 1024
            @compute @workgroup_size(64)
            fn sim(@builtin(global_invocation_id) gid: vec3<u32>) {
                let id = gid.x;
                if (id >= vis_particle_count()) { return; }
                let m = vis_mouse_iso();
                let w = vis_sample_waveform(0.5);
                let f = vis_bin_freq(0.25);
                let s = vis_sample_spectrum(0.5) + vis_activity() + f * 0.0 + w.x * 0.0;
                vis_particles[id] = VisParticle(
                    vis_iso_to_particle(m),
                    vec2<f32>(0.0, s),
                    vec4<f32>(1.0, 0.3, 0.7, 0.8),
                    vec4<f32>(f32(vis_uniforms.frame), 0.0, 0.0, 0.0),
                );
            }
            @fragment
            fn fs_main(in: VisVertexOutput) -> @location(0) vec4<f32> {
                let prev = vis_sample_prev(in.uv, vis_theme_backdrop(in.uv));
                return vec4<f32>(prev, 1.0);
            }
        "#;
        let meta = resource::visualizer::Metadata::parse(body);
        assert_eq!(meta.particles, Some(1024));

        let source = format!("{SHADER_HEADER}\n{PARTICLE_HEADER}\n{body}");
        let module = validate_wgsl("custom_particles", &source);
        let (span, fields) = find_struct_layout(&module, "VisParticle");
        assert_eq!(span as u64, PARTICLE_STRIDE_BYTES);
        assert_eq!(
            fields,
            vec![
                ("pos".to_string(), 0),
                ("vel".to_string(), 8),
                ("color".to_string(), 16),
                ("state".to_string(), 32),
            ]
        );
    }

    #[test]
    fn adjusts_shader_error_line_numbers() {
        let raw = "Shader error:\n  ┌─ wgsl:310:12\n  │\n310 │     let x = foo;\n  │             ^^^";
        let adjusted = adjust_shader_error_lines(raw, 300);
        assert!(adjusted.contains("wgsl:10:12"));
        assert!(adjusted.contains("10 │     let x = foo;"));

        let in_header = adjust_shader_error_lines("  ┌─ wgsl:12:4", 300);
        assert!(in_header.contains("wgsl:12:4 (in built-in header)"));
    }

    #[test_case(SHADER_HEADER, "VIS_CHROMA_LEN", CHROMA_LEN as u32)]
    #[test_case(SHADER_HEADER, "VIS_HISTORY_LEN", HISTORY_LEN as u32)]
    #[test_case(SHADER_HEADER, "VIS_WAVE_LEN", WAVEFORM_LEN as u32)]
    #[test_case(SHADER_HEADER, "VIS_SPECTRUM_LEN", BINS as u32)]
    #[test_case(SHADER_HEADER, "VIS_SPECTRUM_HISTORY_SIZE", SPECTRUM_HISTORY_SIZE as u32)]
    fn wgsl_constants_match_rust(header: &str, name: &str, value: u32) {
        assert_eq!(parse_wgsl_u32_const(header, name), value);
    }
}
