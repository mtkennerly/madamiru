use std::{collections::HashMap, sync::Arc};

use iced::{
    Length, wgpu,
    widget::{self, shader},
};

use super::fft::{CHROMA_LEN, HISTORY_LEN, SPECTRUM_HISTORY_SIZE, Spectrum};
use crate::{
    gui::{common::Message, style::Theme},
    resource::{
        config::{self, Shader},
        shader::CustomShaders,
    },
};

const BLIT: &str = include_str!("../../../../shaders/common/blit.wgsl");
const SHADER_HEADER: &str = include_str!("../../../../shaders/common/header.wgsl");
const PARTICLE_HEADER: &str = include_str!("../../../../shaders/common/particle.wgsl");
const PARTICLE_COUNT: u32 = 200_000;
const PARTICLE_WORKGROUP_SIZE: u32 = 64;
const PARTICLE_FLAG: &str = "// @vis particles";
const FEEDBACK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const BINS: usize = 64;
const WAVEFORM_LEN: usize = 256;
const REQUIRED_FRAGMENT_STORAGE_BUFFERS: u32 = 5;

fn shader_source_body(shader: &Shader) -> Option<&'static str> {
    match shader {
        Shader::ChladniPlate => Some(include_str!("../../../../shaders/visualizers/chladni_plate.wgsl")),
        Shader::ChromagramAstrolabe => Some(include_str!(
            "../../../../shaders/visualizers/chromagram_astrolabe.wgsl"
        )),
        Shader::LiquidMarbling => Some(include_str!("../../../../shaders/visualizers/liquid_marbling.wgsl")),
        Shader::PhosphorVectorscope => Some(include_str!(
            "../../../../shaders/visualizers/phosphor_vectorscope.wgsl"
        )),
        Shader::PillarSpectrum => Some(include_str!("../../../../shaders/visualizers/pillar_spectrum.wgsl")),
        Shader::RidgelineTerrain => Some(include_str!("../../../../shaders/visualizers/ridgeline_terrain.wgsl")),
        Shader::ShimmerLattice => Some(include_str!("../../../../shaders/visualizers/shimmer_lattice.wgsl")),
        Shader::TectonicMosaic => Some(include_str!("../../../../shaders/visualizers/tectonic_mosaic.wgsl")),
        Shader::WavePool => Some(include_str!("../../../../shaders/visualizers/wave_pool.wgsl")),
        Shader::Custom(_) => None,
    }
}

/// Uniform data uploaded to the GPU each frame (176 bytes, 16-byte aligned).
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
    history_frame: f32,
    treble_time: f32,
    energy_time: f32,
    energy_smooth: f32,
    flux: f32,
    bpm: f32,
    beat_phase: f32,
    dominant_pitch: f32,
    seed: f32,
    theme_bg: [f32; 4],
    theme_fg: [f32; 4],
    theme_accent: [f32; 4],
    theme_is_light: u32,
    _pad: [u32; 3],
}

// Ensure padding alignment with WGSL.
const _: () = assert!(std::mem::size_of::<Uniforms>() == 176);

#[derive(Debug)]
pub struct Visualizer {
    shader: Shader,
    custom_source: Option<Arc<str>>,
    custom_generation: u64,
    spectrum: Spectrum,
    time: f32,
    dt: f32,
    progress: f32,
    paused: bool,
    theme_bg: [f32; 4],
    theme_fg: [f32; 4],
    theme_accent: [f32; 4],
    theme_is_light: u32,
}

impl Visualizer {
    pub fn new(
        shader: Shader,
        custom_shaders: &CustomShaders,
        spectrum: &Spectrum,
        time: f32,
        dt: f32,
        progress: f32,
        paused: bool,
        theme: &Theme,
        vis_theme: Option<config::Theme>,
    ) -> Self {
        let colors = theme.visualizer_colors(vis_theme);
        let custom_source = match &shader {
            Shader::Custom(name) => custom_shaders.get(name),
            _ => None,
        };

        Self {
            shader,
            custom_source,
            custom_generation: custom_shaders.generation(),
            spectrum: spectrum.clone(),
            time,
            dt,
            progress,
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
    id: u64,
    shader: Shader,
    custom_source: Option<Arc<str>>,
    custom_generation: u64,
    bins: Vec<f32>,
    history: Vec<[f32; 4]>,
    waveform: Vec<[f32; 2]>,
    chroma: [f32; CHROMA_LEN],
    spectrum_history: Vec<f32>,
    uniforms: Uniforms,
    paused: bool,
}

impl<Message> shader::Program<Message> for Visualizer {
    type State = ();
    type Primitive = VisualizerPrimitive;

    fn draw(&self, _state: &Self::State, cursor: iced::mouse::Cursor, bounds: iced::Rectangle) -> Self::Primitive {
        let snap = self.spectrum.snapshot();
        let mut padded = vec![0.0f32; BINS];
        let n = snap.bins.len().min(BINS);
        padded[..n].copy_from_slice(&snap.bins[..n]);

        let bass = if padded.is_empty() {
            0.0
        } else {
            let n = 6.min(padded.len());
            padded[..n].iter().sum::<f32>() / n as f32
        };
        let mids = if padded.len() <= 6 {
            0.0
        } else {
            let end = 32.min(padded.len());
            let slice = &padded[6..end];
            slice.iter().sum::<f32>() / slice.len() as f32
        };
        let treble = if padded.len() <= 32 {
            0.0
        } else {
            let slice = &padded[32..];
            slice.iter().sum::<f32>() / slice.len() as f32
        };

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
            shader: self.shader.clone(),
            custom_source: self.custom_source.clone(),
            custom_generation: self.custom_generation,
            bins: padded,
            history: snap.history,
            waveform: snap.waveform,
            chroma: snap.chroma,
            spectrum_history: snap.spectrum_history,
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
                history_frame: (snap.history_frame % 16_777_216) as f32,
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
                _pad: [0; 3],
            },
            paused: self.paused,
        }
    }
}

struct CompiledShader {
    user_pipeline: wgpu::RenderPipeline,
    particle_enabled: bool,
    particle_compute_pipeline: Option<wgpu::ComputePipeline>,
    particle_render_pipeline: Option<wgpu::RenderPipeline>,
    particle_render_pipeline_light: Option<wgpu::RenderPipeline>,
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
        let physical_width = (bounds.width * viewport.scale_factor()).round().max(1.0) as u32;
        let physical_height = (bounds.height * viewport.scale_factor()).round().max(1.0) as u32;

        if pipeline.custom_generation != self.custom_generation {
            pipeline.shaders.retain(|shader, _| !shader.is_custom());
            pipeline.custom_generation = self.custom_generation;
            for inst in pipeline.instances.values_mut() {
                if inst.last_shader.as_ref().is_some_and(Shader::is_custom) {
                    inst.particle_frame_counter = 0;
                    inst.needs_redraw = true;
                }
            }
        }

        pipeline.ensure_shader_compiled(&self.shader, self.custom_source.as_deref(), device);
        let Some(compiled) = pipeline.shaders.get(&self.shader).and_then(Option::as_ref) else {
            return;
        };
        let user_pipeline = compiled.user_pipeline.clone();
        let particle_enabled = compiled.particle_enabled;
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

        let instance = pipeline.get_or_create_instance(self.id, &self.shader, device, physical_width, physical_height);

        // Lazily allocate particle buffers if this instance switches to a particle shader.
        if particle_enabled && instance.particle_buffer.is_none() {
            let particle_layout = particle_layout.as_ref().unwrap();
            let pbuf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer particles"),
                size: (PARTICLE_COUNT as u64 * std::mem::size_of::<[f32; 4]>() as u64),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let pframe = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer particle frame"),
                size: std::mem::size_of::<u32>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let pbg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("visualizer particle bind group"),
                layout: particle_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: pbuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: pframe.as_entire_binding(),
                    },
                ],
            });
            instance.particle_buffer = Some(pbuf);
            instance.particle_frame_buffer = Some(pframe);
            instance.particle_bind_group = Some(pbg);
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
                            resource: instance.spectrum_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: instance.history_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: instance.waveform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: instance.chroma_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: instance.spectrum_history_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(view_to_read),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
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

        // Redraw immediately if the shader or theme changed while paused.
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
        if instance.last_shader.as_ref() != Some(&self.shader) {
            instance.last_shader = Some(self.shader.clone());
            instance.particle_frame_counter = 0;
            instance.needs_redraw = true;
        }

        let physical_width = bounds.width * viewport.scale_factor();
        let physical_height = bounds.height * viewport.scale_factor();

        let uniform_copy = Uniforms {
            size: [physical_width, physical_height],
            dt: self.uniforms.dt.min(1.0 / 30.0),
            ..self.uniforms
        };
        queue.write_buffer(&instance.uniform_buffer, 0, bytemuck::cast_slice(&[uniform_copy]));

        let bin_bytes: Vec<u8> = self.bins.iter().flat_map(|v| v.to_ne_bytes()).collect();
        queue.write_buffer(&instance.spectrum_buffer, 0, &bin_bytes);
        queue.write_buffer(&instance.history_buffer, 0, bytemuck::cast_slice(&self.history));
        queue.write_buffer(&instance.waveform_buffer, 0, bytemuck::cast_slice(&self.waveform));
        queue.write_buffer(&instance.chroma_buffer, 0, bytemuck::cast_slice(&self.chroma));
        queue.write_buffer(
            &instance.spectrum_history_buffer,
            0,
            bytemuck::cast_slice(&self.spectrum_history),
        );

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

            if particle_enabled {
                if instance.particle_frame_counter == 0
                    && let Some(pbuf) = instance.particle_buffer.as_ref()
                {
                    encoder.clear_buffer(pbuf, 0, None);
                }

                let pbg = instance.particle_bind_group.as_ref().unwrap();
                let pcompute = particle_compute_pipeline.as_ref().unwrap();

                instance.particle_frame_counter = instance.particle_frame_counter.wrapping_add(1).max(1);
                queue.write_buffer(
                    instance.particle_frame_buffer.as_ref().unwrap(),
                    0,
                    bytemuck::cast_slice(&[instance.particle_frame_counter]),
                );

                {
                    let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("visualizer particle sim pass"),
                        timestamp_writes: None,
                    });
                    compute_pass.set_pipeline(pcompute);
                    compute_pass.set_bind_group(0, &instance.user_bind_groups[instance.front], &[]);
                    compute_pass.set_bind_group(1, pbg, &[]);
                    compute_pass.dispatch_workgroups(PARTICLE_COUNT.div_ceil(PARTICLE_WORKGROUP_SIZE), 1, 1);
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

                if particle_enabled {
                    let prender = particle_render_pipeline.as_ref().unwrap();
                    let pbuf = instance.particle_buffer.as_ref().unwrap();
                    render_pass.set_pipeline(prender);
                    render_pass.set_bind_group(0, &instance.user_bind_groups[instance.front], &[]);
                    render_pass.set_vertex_buffer(0, pbuf.slice(..));
                    render_pass.draw(0..PARTICLE_COUNT, 0..1);
                }
            }
            queue.submit(Some(encoder.finish()));
            instance.needs_redraw = false;
        }
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        if !matches!(pipeline.shaders.get(&self.shader), Some(Some(_))) {
            return false;
        }
        let Some(instance) = pipeline.instances.get(&(self.id, self.shader.clone())) else {
            return false;
        };

        render_pass.set_pipeline(&pipeline.blit_pipeline);
        render_pass.set_bind_group(0, &instance.blit_bind_groups[instance.front], &[]);
        render_pass.draw(0..6, 0..1);
        true
    }
}

pub struct InstanceBuffers {
    uniform_buffer: wgpu::Buffer,
    spectrum_buffer: wgpu::Buffer,
    history_buffer: wgpu::Buffer,
    waveform_buffer: wgpu::Buffer,
    chroma_buffer: wgpu::Buffer,
    spectrum_history_buffer: wgpu::Buffer,
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    user_bind_groups: [wgpu::BindGroup; 2],
    blit_bind_groups: [wgpu::BindGroup; 2],
    size: (u32, u32),
    front: usize,
    needs_redraw: bool,
    last_theme: ([f32; 4], [f32; 4], [f32; 4], u32),
    last_shader: Option<Shader>,
    particle_buffer: Option<wgpu::Buffer>,
    particle_frame_buffer: Option<wgpu::Buffer>,
    particle_bind_group: Option<wgpu::BindGroup>,
    particle_frame_counter: u32,
}

pub struct VisualizerPipeline {
    shaders: HashMap<Shader, Option<CompiledShader>>,
    blit_pipeline: wgpu::RenderPipeline,
    fragment_bind_group_layout: Option<wgpu::BindGroupLayout>,
    blit_bind_group_layout: wgpu::BindGroupLayout,
    particle_bind_group_layout: Option<wgpu::BindGroupLayout>,
    sampler: wgpu::Sampler,
    instances: HashMap<(u64, Shader), InstanceBuffers>,
    custom_generation: u64,
}

impl VisualizerPipeline {
    fn ensure_shader_compiled(&mut self, shader: &Shader, custom_source: Option<&str>, device: &wgpu::Device) {
        if self.shaders.contains_key(shader) {
            return;
        }

        let Some(fragment_bind_group_layout) = self.fragment_bind_group_layout.as_ref() else {
            log::warn!(
                "Skipping visualizer shader '{}': GPU does not meet visualizer requirements",
                shader.label()
            );
            self.shaders.insert(shader.clone(), None);
            return;
        };

        let Some(body) = shader_source_body(shader).or(custom_source) else {
            log::warn!("Skipping missing custom visualizer shader '{}'", shader.label());
            self.shaders.insert(shader.clone(), None);
            return;
        };

        let particle_enabled = body.lines().any(|line| line.trim() == PARTICLE_FLAG);

        if particle_enabled && self.particle_bind_group_layout.is_none() {
            log::warn!(
                "Skipping visualizer shader '{}': GPU does not meet particle compute requirements",
                shader.label()
            );
            self.shaders.insert(shader.clone(), None);
            return;
        }

        let shader_source = if particle_enabled {
            format!("{SHADER_HEADER}\n{PARTICLE_HEADER}\n{body}")
        } else {
            format!("{SHADER_HEADER}\n{body}")
        };

        device.push_error_scope(wgpu::ErrorFilter::Internal);
        device.push_error_scope(wgpu::ErrorFilter::Validation);

        let shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(shader.label()),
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

        let (particle_compute_pipeline, particle_render_pipeline, particle_render_pipeline_light) = if particle_enabled
        {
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
                    array_stride: std::mem::size_of::<[f32; 4]>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    }],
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
            log::error!("Failed to compile visualizer shader '{}': {err}", shader.label());
            self.shaders.insert(shader.clone(), None);
            return;
        }

        self.shaders.insert(
            shader.clone(),
            Some(CompiledShader {
                user_pipeline,
                particle_enabled,
                particle_compute_pipeline,
                particle_render_pipeline,
                particle_render_pipeline_light,
            }),
        );
    }

    pub fn get_or_create_instance(
        &mut self,
        id: u64,
        shader: &Shader,
        device: &wgpu::Device,
        phys_width: u32,
        phys_height: u32,
    ) -> &mut InstanceBuffers {
        let sampler = &self.sampler;
        let fragment_layout = self.fragment_bind_group_layout.as_ref().unwrap();
        let blit_layout = &self.blit_bind_group_layout;

        self.instances.entry((id, shader.clone())).or_insert_with(|| {
            let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer uniforms"),
                size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let spectrum_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer spectrum"),
                size: (BINS * std::mem::size_of::<f32>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let history_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer history"),
                size: (HISTORY_LEN * std::mem::size_of::<[f32; 4]>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let waveform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer waveform"),
                size: ((WAVEFORM_LEN * 2) * std::mem::size_of::<f32>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let chroma_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer chroma"),
                size: (CHROMA_LEN * std::mem::size_of::<f32>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let spectrum_history_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visualizer spectrum history"),
                size: (SPECTRUM_HISTORY_SIZE * std::mem::size_of::<f32>()) as u64,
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
                            resource: spectrum_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: history_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: waveform_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: chroma_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: spectrum_history_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(view_to_read),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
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
                uniform_buffer,
                spectrum_buffer,
                history_buffer,
                waveform_buffer,
                chroma_buffer,
                spectrum_history_buffer,
                textures: [tex0, tex1],
                views: [view0, view1],
                user_bind_groups: [bg0, bg1],
                blit_bind_groups: [blit_bg0, blit_bg1],
                size: (w, h),
                front: 0,
                needs_redraw: true,
                last_theme: ([0.0; 4], [0.0; 4], [0.0; 4], 0),
                last_shader: None,
                particle_buffer: None,
                particle_frame_buffer: None,
                particle_bind_group: None,
                particle_frame_counter: 0,
            }
        })
    }
}

impl shader::Pipeline for VisualizerPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let limits = device.limits();
        let required_workgroups = PARTICLE_COUNT.div_ceil(PARTICLE_WORKGROUP_SIZE);
        let supports_visualizer = limits.max_storage_buffers_per_shader_stage >= REQUIRED_FRAGMENT_STORAGE_BUFFERS;
        let supports_particles = supports_visualizer
            && limits.max_compute_workgroup_size_x >= PARTICLE_WORKGROUP_SIZE
            && limits.max_compute_workgroups_per_dimension >= required_workgroups;

        if !supports_visualizer {
            log::warn!(
                "Audio visualizers disabled: GPU supports {} storage buffers per shader stage (need {})",
                limits.max_storage_buffers_per_shader_stage,
                REQUIRED_FRAGMENT_STORAGE_BUFFERS,
            );
        } else if !supports_particles {
            log::warn!(
                "Particle visualizers disabled: GPU compute limits too low (workgroup_size_x={}, workgroups_per_dim={}; need {}, {})",
                limits.max_compute_workgroup_size_x,
                limits.max_compute_workgroups_per_dimension,
                PARTICLE_WORKGROUP_SIZE,
                required_workgroups,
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
                                std::num::NonZero::new((BINS * std::mem::size_of::<f32>()) as u64).unwrap(),
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: Some(
                                std::num::NonZero::new((HISTORY_LEN * std::mem::size_of::<[f32; 4]>()) as u64).unwrap(),
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: Some(
                                std::num::NonZero::new((WAVEFORM_LEN * 2 * std::mem::size_of::<f32>()) as u64).unwrap(),
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: Some(
                                std::num::NonZero::new((CHROMA_LEN * std::mem::size_of::<f32>()) as u64).unwrap(),
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: Some(
                                std::num::NonZero::new((SPECTRUM_HISTORY_SIZE * std::mem::size_of::<f32>()) as u64)
                                    .unwrap(),
                            ),
                        },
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
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: Some(
                                std::num::NonZero::new(PARTICLE_COUNT as u64 * std::mem::size_of::<[f32; 4]>() as u64)
                                    .unwrap(),
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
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
            sampler,
            instances: HashMap::new(),
            custom_generation: 0,
        }
    }
}

pub fn new(
    shader_kind: Shader,
    custom_shaders: &CustomShaders,
    spectrum: &Spectrum,
    time: f32,
    dt: f32,
    progress: f32,
    paused: bool,
    theme: &Theme,
    vis_theme: Option<config::Theme>,
) -> widget::Shader<Message, Visualizer> {
    let program = Visualizer::new(
        shader_kind,
        custom_shaders,
        spectrum,
        time,
        dt,
        progress,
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

    #[test]
    fn blit_shader_is_valid() {
        let module = validate_wgsl("blit.wgsl", BLIT);
        assert!(module.entry_points.iter().any(|ep| ep.name == "vs_main"));
        assert!(module.entry_points.iter().any(|ep| ep.name == "fs_main"));
    }

    #[test]
    fn builtin_shaders_are_valid() {
        for shader in Shader::ALL {
            let body = shader_source_body(shader).unwrap();
            let particle_enabled = body.lines().any(|line| line.trim() == PARTICLE_FLAG);
            let source = if particle_enabled {
                format!("{SHADER_HEADER}\n{PARTICLE_HEADER}\n{body}")
            } else {
                format!("{SHADER_HEADER}\n{body}")
            };

            let module = validate_wgsl(shader.label(), &source);

            assert!(
                module.entry_points.iter().any(|ep| ep.name == "vs_main"),
                "{}: missing vs_main",
                shader.label()
            );
            assert!(
                module.entry_points.iter().any(|ep| ep.name == "fs_main"),
                "{}: missing fs_main",
                shader.label()
            );

            if particle_enabled {
                let sim = module
                    .entry_points
                    .iter()
                    .find(|ep| ep.name == "sim")
                    .unwrap_or_else(|| panic!("{}: particle shader missing `sim` entry point", shader.label()));

                assert_eq!(
                    sim.workgroup_size,
                    [PARTICLE_WORKGROUP_SIZE, 1, 1],
                    "{}: `sim` must use @workgroup_size({PARTICLE_WORKGROUP_SIZE})",
                    shader.label()
                );
                assert!(module.entry_points.iter().any(|ep| ep.name == "vis_particle_vs_main"));
                assert!(module.entry_points.iter().any(|ep| ep.name == "vis_particle_fs_main"));
            }
        }
    }

    #[test_case(SHADER_HEADER, "VIS_CHROMA_LEN", CHROMA_LEN as u32)]
    #[test_case(SHADER_HEADER, "VIS_HISTORY_LEN", HISTORY_LEN as u32)]
    #[test_case(SHADER_HEADER, "VIS_WAVE_LEN", WAVEFORM_LEN as u32)]
    #[test_case(SHADER_HEADER, "VIS_SPECTRUM_LEN", BINS as u32)]
    #[test_case(SHADER_HEADER, "VIS_SPECTRUM_HISTORY_SIZE", SPECTRUM_HISTORY_SIZE as u32)]
    #[test_case(PARTICLE_HEADER, "VIS_PARTICLE_COUNT", PARTICLE_COUNT)]
    fn wgsl_constants_match_rust(header: &str, name: &str, value: u32) {
        assert_eq!(parse_wgsl_u32_const(header, name), value);
    }
}
