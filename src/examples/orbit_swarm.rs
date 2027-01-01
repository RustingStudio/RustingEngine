//! Direct instanced rendering of a Rusting GPU swarm. See benchmarks/orbit.
use rusting_engine::rendering::{
    self,
    gpu_swarm::{GpuSwarm, SwarmBody, SwarmSettings},
    swapchain,
};
use std::{error::Error, sync::Arc, time::Instant};
use vulkano::{
    buffer::{Buffer, BufferCreateInfo, BufferUsage, Subbuffer},
    command_buffer::{
        allocator::StandardCommandBufferAllocator, AutoCommandBufferBuilder,
        CommandBufferUsage, RenderPassBeginInfo,
    },
    descriptor_set::{
        allocator::StandardDescriptorSetAllocator, DescriptorSet,
        WriteDescriptorSet,
    },
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
    pipeline::{
        graphics::{
            color_blend::{ColorBlendAttachmentState, ColorBlendState},
            depth_stencil::{DepthState, DepthStencilState},
            input_assembly::InputAssemblyState,
            multisample::MultisampleState,
            rasterization::{CullMode, RasterizationState},
            viewport::{Scissor, Viewport, ViewportState},
            GraphicsPipelineCreateInfo,
        },
        layout::PipelineDescriptorSetLayoutCreateInfo,
        DynamicState, GraphicsPipeline, Pipeline, PipelineBindPoint,
        PipelineLayout, PipelineShaderStageCreateInfo,
    },
    query::{QueryPool, QueryPoolCreateInfo, QueryResultFlags, QueryType},
    render_pass::{Framebuffer, RenderPass, Subpass},
    sync::{GpuFuture, PipelineStage},
};
use vulkano_util::{
    context::VulkanoContext,
    renderer::VulkanoWindowRenderer,
    window::{VulkanoWindows, WindowDescriptor, WindowMode},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

mod vs {
    vulkano_shaders::shader! {ty:"vertex",src:r#"
#version 450
struct Body {vec3 p;uint link;vec3 v;uint hits;};
layout(set=0,binding=0) readonly buffer State {Body b[];};
layout(set=0,binding=1) readonly buffer Sphere {vec4 vertices[];};
layout(push_constant) uniform View { mat4 vp; vec4 eye; } pc;
layout(location=0) flat out vec3 tint;
void main(){
    const vec3 sun=normalize(vec3(-1,2,1));
    vec3 world;
    if(gl_InstanceIndex==0){
        world=vertices[gl_VertexIndex].xyz;
        tint=vec3(0.9,0.42,0.18)*(0.25+0.75*max(0.,dot(normalize(world),sun)));
    }else{
        // Reflect three faces into the eye's octant. Swap x/y after
        // an odd number of reflections to preserve triangle winding.
        int i=gl_VertexIndex;
        vec3 p=b[gl_InstanceIndex-1].p;
        vec3 side=mix(vec3(-1),vec3(1),greaterThanEqual(pc.eye.xyz,p));
        vec3 c=vec3(i&1,(i>>1)&1,(i>>2)&1)-0.5;
        if(side.x*side.y*side.z<0.) c=c.yxz;
        world=p+side*c;
        // The first vertex of each triangle has exactly one positive
        // coordinate. It carries the face normal for flat lighting.
        vec3 n=side*(c+0.5);
        tint=vec3(0.75,0.85,1.)*(0.32+0.68*max(0.,dot(n,sun)));
    }
    gl_Position=pc.vp*vec4(world,1.);
}
"#}
}
mod fs {
    vulkano_shaders::shader! {ty:"fragment",src:r#"
#version 450
layout(location=0) flat in vec3 tint;
layout(location=0) out vec4 color;
void main(){color=vec4(tint,1);}
"#}
}
type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WARM: u32 = 60;
const FRAMES: u32 = 1200;
const SLOTS: u32 = 4;
type Command = Arc<vulkano::command_buffer::PrimaryAutoCommandBuffer>;
type FrameFence =
    Arc<vulkano::sync::future::FenceSignalFuture<Box<dyn GpuFuture>>>;
struct Run {
    cache: Vec<Vec<Command>>,
    pending: [Option<(FrameFence, u32)>; SLOTS as usize],
    times: Vec<u64>,
    swarm: GpuSwarm,
    count: u32,
    substeps: u32,
    pipeline: Arc<GraphicsPipeline>,
    sets: [Arc<DescriptorSet>; 2],
    indices: Subbuffer<[u32]>,
    pass: Arc<RenderPass>,
    targets: Vec<Arc<Framebuffer>>,
    commands: Arc<StandardCommandBufferAllocator>,
    queries: Arc<QueryPool>,
    frame: u32,
    start: Instant,
}

impl Run {
    fn new(ctx: &VulkanoContext, r: &VulkanoWindowRenderer) -> Result<Self> {
        let device = ctx.device().clone();
        let memory = ctx.memory_allocator().clone();
        let queue = r.graphics_queue();
        let bytes = std::fs::read(
            std::env::args_os()
                .nth(1)
                .ok_or("supply the seed.py output file")?,
        )?;
        if !bytes.len().is_multiple_of(24) {
            return Err("invalid orbit input".into());
        }
        let substeps = std::env::var("SUBSTEPS")
            .unwrap_or_else(|_| "2".into())
            .parse()?;
        let count = (bytes.len() / 24) as u32;
        let input = bytes
            .chunks_exact(24)
            .enumerate()
            .map(|(i, b)| {
                let [x, y, z, u, v, w] = std::array::from_fn(|j| {
                    f32::from_le_bytes(b[4 * j..4 * j + 4].try_into().unwrap())
                });
                (i as u64, SwarmBody::new([x, y, z], [u, v, w]))
            })
            .collect();
        let swarm = GpuSwarm::new(
            &queue,
            memory.clone(),
            SwarmSettings {
                center: [0.; 3],
                planet_radius: 14.,
                diameter: 1.,
                gm: 22000.,
                friction: 0.12,
                restitution: 0.62,
            },
            input,
        )?;
        let pass = swapchain::create_render_pass_for_format(
            device.clone(),
            r.swapchain_format(),
        );
        let stages = [
            PipelineShaderStageCreateInfo::new(
                vs::load(device.clone())?.entry_point("main").unwrap(),
            ),
            PipelineShaderStageCreateInfo::new(
                fs::load(device.clone())?.entry_point("main").unwrap(),
            ),
        ];
        let layout = PipelineLayout::new(
            device.clone(),
            PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages)
                .into_pipeline_layout_create_info(device.clone())?,
        )?;
        let pipeline = GraphicsPipeline::new(
            device.clone(),
            None,
            GraphicsPipelineCreateInfo {
                stages: stages.into_iter().collect(),
                vertex_input_state: Some(Default::default()),
                input_assembly_state: Some(InputAssemblyState::default()),
                viewport_state: Some(ViewportState::default()),
                rasterization_state: Some(RasterizationState {
                    cull_mode: CullMode::Back,
                    ..Default::default()
                }),
                multisample_state: Some(MultisampleState::default()),
                depth_stencil_state: Some(DepthStencilState {
                    depth: Some(DepthState::simple()),
                    ..Default::default()
                }),
                color_blend_state: Some(
                    ColorBlendState::with_attachment_states(
                        1,
                        ColorBlendAttachmentState::default(),
                    ),
                ),
                dynamic_state: [DynamicState::Viewport, DynamicState::Scissor]
                    .into_iter()
                    .collect(),
                subpass: Some(Subpass::from(pass.clone(), 0).unwrap().into()),
                ..GraphicsPipelineCreateInfo::layout(layout)
            },
        )?;
        let upload = AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        };
        let planet = rusting_engine::assets::procedural_sphere_mesh(18);
        let vertices = Buffer::from_iter(
            memory.clone(),
            BufferCreateInfo {
                usage: BufferUsage::STORAGE_BUFFER,
                ..Default::default()
            },
            upload.clone(),
            planet.vertices.iter().map(|v| {
                let [x, y, z] = v.position;
                [28. * x, 28. * y, 28. * z, 1.]
            }),
        )?;
        let mut mesh =
            vec![1, 3, 7, 1, 7, 5, 2, 6, 7, 2, 7, 3, 4, 5, 7, 4, 7, 6];
        mesh.extend(planet.indices);
        let indices = Buffer::from_iter(
            memory,
            BufferCreateInfo {
                usage: BufferUsage::INDEX_BUFFER,
                ..Default::default()
            },
            upload,
            mesh,
        )?;
        let allocator = Arc::new(StandardDescriptorSetAllocator::new(
            device.clone(),
            Default::default(),
        ));
        let set = |i: usize| {
            DescriptorSet::new(
                allocator.clone(),
                pipeline.layout().set_layouts()[0].clone(),
                [
                    WriteDescriptorSet::buffer(0, swarm.buffers()[i].clone()),
                    WriteDescriptorSet::buffer(1, vertices.clone()),
                ],
                [],
            )
        };
        let sets = [set(0)?, set(1)?];
        let commands = Arc::new(StandardCommandBufferAllocator::new(
            device.clone(),
            Default::default(),
        ));
        let queries = QueryPool::new(
            device,
            QueryPoolCreateInfo {
                query_count: 2 * SLOTS,
                ..QueryPoolCreateInfo::query_type(QueryType::Timestamp)
            },
        )?;
        Ok(Self {
            cache: vec![],
            pending: Default::default(),
            times: Vec::with_capacity(FRAMES as usize),
            swarm,
            count,
            substeps,
            pipeline,
            sets,
            indices,
            pass,
            targets: vec![],
            commands,
            queries,
            frame: 0,
            start: Instant::now(),
        })
    }
    fn draw(
        &mut self,
        ctx: &VulkanoContext,
        r: &mut VulkanoWindowRenderer,
    ) -> Result<bool> {
        let mut before = match r.acquire(None, |_| {
            self.targets.clear();
            self.cache.clear()
        }) {
            Ok(f) => f,
            Err(vulkano::VulkanError::OutOfDate) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if self.targets.is_empty() {
            let images: Vec<_> = r
                .swapchain_image_views()
                .iter()
                .map(|v| v.image().clone())
                .collect();
            self.targets = swapchain::create_framebuffers(
                &images,
                &self.pass,
                ctx.memory_allocator(),
            );
        }
        let extent = r.swapchain_image_size();
        let queue = r.graphics_queue();
        let index = self.frame % SLOTS;
        self.finish(index)?;
        let image = r.image_index() as usize;
        let command = if self.frame == 0 {
            // The first step also builds the initial grid.
            self.record(r, image, index)?
        } else {
            if self.cache.is_empty() {
                self.cache.resize_with(self.targets.len(), Vec::new);
            }
            if self.cache[image].is_empty() {
                // Vulkano assigns the first recording the transition from
                // UNDEFINED. Execute it once on this acquired image before
                // caching commands which may be replayed in any slot order.
                let mut init = AutoCommandBufferBuilder::primary(
                    self.commands.clone(),
                    queue.queue_family_index(),
                    CommandBufferUsage::OneTimeSubmit,
                )?;
                init.begin_render_pass(
                    self.pass_info(image),
                    Default::default(),
                )?
                .end_render_pass(Default::default())?;
                before =
                    before.then_execute(queue.clone(), init.build()?)?.boxed();
                // Each cycle starts at frame 1. Its even length restores
                // the same ping-pong parity for the next image or resize.
                for i in 1..=SLOTS {
                    let command = self.record(r, image, i % SLOTS)?;
                    self.cache[image].push(command);
                }
            }
            self.cache[image][((self.frame - 1) % SLOTS) as usize].clone()
        };
        // The window thread owns the frame futures. Vulkano's shareable
        // fence future uses Arc even when its predecessor is not Send.
        #[allow(clippy::arc_with_non_send_sync)]
        let fence = Arc::new(
            before
                .then_execute(queue.clone(), command)?
                .boxed()
                .then_signal_fence(),
        );
        self.pending[index as usize] = Some((fence.clone(), self.frame));
        r.present(fence.boxed(), false);
        self.frame += 1;
        if self.frame == WARM {
            self.start = Instant::now();
        }
        if self.frame < WARM + FRAMES {
            return Ok(false);
        }
        let secs = self.start.elapsed().as_secs_f64();
        for i in 0..SLOTS {
            self.finish(i)?;
        }
        assert_eq!(self.times.len(), FRAMES as usize);
        let period = queue
            .device()
            .physical_device()
            .properties()
            .timestamp_period as f64;
        let mut ms: Vec<_> = self
            .times
            .iter()
            .map(|a| *a as f64 * period * 1e-6)
            .collect();
        ms.sort_by(f64::total_cmp);
        // A single readback outside the timed interval checks that the
        // repeated command buffers really advanced finite, colliding bodies.
        let read: Subbuffer<[SwarmBody]> = Buffer::new_slice(
            ctx.memory_allocator().clone(),
            BufferCreateInfo {
                usage: BufferUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::HOST_RANDOM_ACCESS,
                ..Default::default()
            },
            self.count.into(),
        )?;
        let mut copy = AutoCommandBufferBuilder::primary(
            self.commands.clone(),
            queue.queue_family_index(),
            CommandBufferUsage::OneTimeSubmit,
        )?;
        // One initial indexing pass, then one buffer flip per substep.
        let last = ((1 + self.frame * self.substeps) % 2) as usize;
        copy.copy_buffer(vulkano::command_buffer::CopyBufferInfo::buffers(
            self.swarm.buffers()[last].clone(),
            read.clone(),
        ))?;
        vulkano::sync::now(ctx.device().clone())
            .then_execute(queue, copy.build()?)?
            .then_signal_fence_and_flush()?
            .wait(None)?;
        let bodies = read.read()?;
        let mut contacts = 0u64;
        for body in bodies.iter() {
            assert!(body
                .position
                .iter()
                .chain(&body.velocity)
                .all(|x| x.is_finite()));
            contacts += u64::from(body.contacts);
        }
        println!(
            "ORBIT {}x{} frames={FRAMES} seconds={secs:.8} physics_ms={:.8} bodies={} substeps={} fullscreen={} contacts={contacts}",
            extent[0],extent[1],ms[(ms.len()-1)/2],self.count,self.substeps,r.window().fullscreen().is_some()
        );
        Ok(true)
    }
    fn finish(&mut self, index: u32) -> Result<()> {
        if let Some((fence, frame)) = self.pending[index as usize].take() {
            fence.wait(None)?;
            if frame >= WARM {
                let mut stamp = [0u64; 2];
                self.queries.get_results(
                    2 * index..2 * index + 2,
                    &mut stamp,
                    QueryResultFlags::WAIT,
                )?;
                self.times.push(stamp[1] - stamp[0]);
            }
        }
        Ok(())
    }
    fn pass_info(&self, image: usize) -> RenderPassBeginInfo {
        RenderPassBeginInfo {
            clear_values: vec![
                Some([0., 0., 0., 1.].into()),
                Some(1f32.into()),
            ],
            ..RenderPassBeginInfo::framebuffer(self.targets[image].clone())
        }
    }
    fn record(
        &mut self,
        r: &VulkanoWindowRenderer,
        image: usize,
        index: u32,
    ) -> Result<Command> {
        let queue = r.graphics_queue();
        let extent = r.swapchain_image_size();
        let mut cmd = AutoCommandBufferBuilder::primary(
            self.commands.clone(),
            queue.queue_family_index(),
            CommandBufferUsage::MultipleSubmit,
        )?;
        let i = 2 * index;
        {
            // SAFETY: the slot fence is waited before reusing its pair.
            unsafe {
                cmd.reset_query_pool(self.queries.clone(), i..i + 2)?
                    .write_timestamp(
                        self.queries.clone(),
                        i,
                        PipelineStage::AllCommands,
                    )?;
            }
        }
        let slot = self.swarm.step(&mut cmd, 1. / 60., self.substeps)?;
        {
            // SAFETY: the pair was reset above and this is its second timestamp.
            unsafe {
                cmd.write_timestamp(
                    self.queries.clone(),
                    i + 1,
                    PipelineStage::AllCommands,
                )?;
            }
        }
        let mut proj = nalgebra::Perspective3::new(
            extent[0] as f32 / extent[1] as f32,
            std::f32::consts::FRAC_PI_3,
            0.1,
            2000.,
        )
        .to_homogeneous();
        proj[(1, 1)] *= -1.;
        let eye = nalgebra::Point3::new(0., 125., 200.);
        let view = nalgebra::Isometry3::look_at_rh(
            &eye,
            &nalgebra::Point3::origin(),
            &nalgebra::Vector3::y(),
        );
        let vp: [[f32; 4]; 4] = (proj * view.to_homogeneous()).into();
        cmd.begin_render_pass(self.pass_info(image), Default::default())?
            .bind_pipeline_graphics(self.pipeline.clone())?
            .set_viewport(
                0,
                [Viewport {
                    extent: extent.map(|v| v as f32),
                    ..Default::default()
                }]
                .into_iter()
                .collect(),
            )?
            .set_scissor(
                0,
                [Scissor {
                    extent,
                    ..Default::default()
                }]
                .into_iter()
                .collect(),
            )?
            .bind_index_buffer(self.indices.clone())?
            .bind_descriptor_sets(
                PipelineBindPoint::Graphics,
                self.pipeline.layout().clone(),
                0,
                self.sets[slot].clone(),
            )?
            .push_constants(
                self.pipeline.layout().clone(),
                0,
                vs::View {
                    vp,
                    eye: eye.to_homogeneous().into(),
                },
            )?;
        // SAFETY: the first 18 indices address the seven visible corners,
        // remaining indices address the sphere. Instance zero selects the planet.
        unsafe {
            cmd.draw_indexed(self.indices.len() as u32 - 18, 1, 18, 0, 0)?;
            cmd.draw_indexed(18, self.count, 0, 0, 1)?;
        }
        cmd.end_render_pass(Default::default())?;
        Ok(cmd.build()?)
    }
}
struct App {
    ctx: VulkanoContext,
    windows: VulkanoWindows,
    run: Option<Run>,
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.run.is_some() {
            return;
        }
        self.windows.create_window(
            el,
            &self.ctx,
            &WindowDescriptor {
                title: "Rusting GPU swarm".into(),
                mode: WindowMode::BorderlessFullscreen,
                ..Default::default()
            },
            |info| {
                info.image_format =
                    swapchain::swapchain_format(info.image_format)
            },
        );
        let r = self.windows.get_primary_renderer_mut().unwrap();
        let mode = rendering::frame_pacer::select_present_mode(
            &r.graphics_queue(),
            &r.surface(),
            false,
        );
        println!("Present mode {mode:?}");
        r.set_present_mode(mode);
        self.run = Some(Run::new(&self.ctx, r).unwrap());
    }
    fn window_event(
        &mut self,
        el: &ActiveEventLoop,
        _: WindowId,
        event: WindowEvent,
    ) {
        let Some(r) = self.windows.get_primary_renderer_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) => r.resize(),
            WindowEvent::RedrawRequested => {
                let size = r.window().inner_size();
                if size.width > 0
                    && size.height > 0
                    && self.run.as_mut().unwrap().draw(&self.ctx, r).unwrap()
                {
                    el.exit()
                }
            }
            _ => (),
        }
    }
    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(r) = self.windows.get_primary_renderer() {
            r.window().request_redraw();
        }
    }
}
fn main() -> Result<()> {
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Poll);
    el.run_app(&mut App {
        ctx: VulkanoContext::new(rendering::vulkano_config()),
        windows: Default::default(),
        run: None,
    })?;
    Ok(())
}
