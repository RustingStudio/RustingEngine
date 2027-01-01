//! Compact GPU physics for clouds of equal-mass, equal-radius spheres.
//! Two snapshots include their own spatial index. Keep the swarm alive
//! between frames and bind its current buffer directly for instanced draws.
//! Use the ECS solver for joints, different shapes or per-body rules.
use std::{error::Error, sync::Arc};
use vulkano::{
    buffer::{
        Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer,
    },
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    descriptor_set::{
        allocator::StandardDescriptorSetAllocator, DescriptorSet,
        WriteDescriptorSet,
    },
    device::Queue,
    memory::allocator::{
        AllocationCreateInfo, MemoryTypeFilter, StandardMemoryAllocator,
    },
    pipeline::{ComputePipeline, Pipeline, PipelineBindPoint},
};
mod kernel {
    vulkano_shaders::shader! {ty:"compute",path:"src/shaders/compute/swarm.comp"}
}

#[derive(Clone, Copy, Debug, PartialEq, BufferContents)]
#[repr(C)]
pub struct SwarmBody {
    pub position: [f32; 3],
    next: u32,
    pub velocity: [f32; 3],
    /// Number of sphere and planet contacts in the last substep.
    pub contacts: u32,
}
impl SwarmBody {
    pub fn new(position: [f32; 3], velocity: [f32; 3]) -> Self {
        Self {
            position,
            velocity,
            next: u32::MAX,
            contacts: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SwarmSettings {
    pub center: [f32; 3],
    pub planet_radius: f32,
    pub diameter: f32,
    /// Gravitational parameter of the central body.
    pub gm: f32,
    pub friction: f32,
    pub restitution: f32,
}

pub struct GpuSwarm {
    pipeline: Arc<ComputePipeline>,
    sets: [Arc<DescriptorSet>; 2],
    bodies: [Subbuffer<[SwarmBody]>; 2],
    heads: [Subbuffer<[u32]>; 2],
    current: usize,
    initialized: bool,
    params: kernel::Params,
}

type Result<T> = std::result::Result<T, Box<dyn Error>>;
impl GpuSwarm {
    /// Stable caller IDs define the storage order and break ties for coincident centers.
    pub fn new(
        queue: &Arc<Queue>,
        memory: Arc<StandardMemoryAllocator>,
        settings: SwarmSettings,
        mut input: Vec<(u64, SwarmBody)>,
    ) -> Result<Self> {
        let SwarmSettings {
            center,
            planet_radius,
            diameter,
            gm,
            friction,
            restitution,
        } = settings;
        if !(1..=1_000_000).contains(&input.len())
            || !center.iter().all(|v| v.is_finite())
            || ![diameter, gm, planet_radius, friction]
                .iter()
                .all(|v| v.is_finite() && *v >= 0.)
            || diameter <= 0.
            || !(0.0..=1.0).contains(&restitution)
            || input.iter().any(|(_, b)| {
                b.position.iter().chain(&b.velocity).any(|v| !v.is_finite())
            })
        {
            return Err("invalid sphere swarm parameters".into());
        }
        input.sort_unstable_by_key(|pair| pair.0);
        if input.windows(2).any(|w| w[0].0 == w[1].0) {
            return Err("duplicate swarm ID".into());
        }
        let count = input.len() as u32;
        let buckets = (count * 2).next_power_of_two().max(8);
        let device = queue.device().clone();
        let pipeline = super::scene_renderer::create_compute_pipeline(
            queue,
            kernel::load(device.clone()),
        )?;
        let descriptors = Arc::new(StandardDescriptorSetAllocator::new(
            device,
            Default::default(),
        ));
        let info = BufferCreateInfo {
            usage: BufferUsage::STORAGE_BUFFER
                | BufferUsage::TRANSFER_SRC
                | BufferUsage::TRANSFER_DST,
            ..Default::default()
        };
        let local = AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
            ..Default::default()
        };
        let heads = [
            Buffer::new_slice(
                memory.clone(),
                info.clone(),
                local.clone(),
                buckets.into(),
            )?,
            Buffer::new_slice(
                memory.clone(),
                info.clone(),
                local.clone(),
                buckets.into(),
            )?,
        ];
        let bodies = [
            Buffer::from_iter(
                memory.clone(),
                info.clone(),
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                        | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                    ..Default::default()
                },
                input.into_iter().map(|(_, b)| b),
            )?,
            Buffer::new_slice(memory, info, local, count.into())?,
        ];
        let set = |i: usize| {
            DescriptorSet::new(
                descriptors.clone(),
                pipeline.layout().set_layouts()[0].clone(),
                [
                    WriteDescriptorSet::buffer(0, bodies[i].clone()),
                    WriteDescriptorSet::buffer(1, bodies[1 - i].clone()),
                    WriteDescriptorSet::buffer(2, heads[i].clone()),
                    WriteDescriptorSet::buffer(3, heads[1 - i].clone()),
                ],
                [],
            )
        };
        let sets = [set(0)?, set(1)?];
        Ok(Self {
            pipeline,
            sets,
            bodies,
            heads,
            current: 0,
            initialized: false,
            params: kernel::Params {
                planet: [center[0], center[1], center[2], planet_radius],
                motion: [diameter, gm, 0., restitution],
                friction,
                count,
                mask: buckets - 1,
                initialize: 0,
            },
        })
    }

    /// The two storage buffers in descriptor order. Cache both draw sets once.
    pub fn buffers(&self) -> &[Subbuffer<[SwarmBody]>; 2] {
        &self.bodies
    }

    /// Record one tick and return its output buffer index. Submit recorded
    /// commands in order on the same queue. Discard the swarm if submission fails.
    pub fn step(
        &mut self,
        cmd: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        dt: f32,
        substeps: u32,
    ) -> Result<usize> {
        if !(1..=64).contains(&substeps) || !dt.is_finite() || dt <= 0. {
            return Err("invalid swarm time step".into());
        }
        self.params.motion[2] = dt / substeps as f32;
        cmd.bind_pipeline_compute(self.pipeline.clone())?;
        for _ in 0..substeps + u32::from(!self.initialized) {
            self.params.initialize = u32::from(!self.initialized);
            let next = 1 - self.current;
            cmd.fill_buffer(self.heads[next].clone(), u32::MAX)?
                .bind_descriptor_sets(
                    PipelineBindPoint::Compute,
                    self.pipeline.layout().clone(),
                    0,
                    self.sets[self.current].clone(),
                )?
                .push_constants(
                    self.pipeline.layout().clone(),
                    0,
                    self.params,
                )?;
            // SAFETY: all four buffers are sized from count and mask. Every link
            // is either the sentinel or a valid index in the previous snapshot.
            unsafe {
                cmd.dispatch([self.params.count.div_ceil(128), 1, 1])?;
            }
            self.current = next;
            self.initialized = true;
        }
        Ok(self.current)
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod tests {
    use super::*;
    use vulkano::{
        command_buffer::{
            allocator::StandardCommandBufferAllocator, CommandBufferUsage,
            CopyBufferInfo,
        },
        sync::GpuFuture,
    };
    #[test]
    fn swarm_matches_all_pairs_and_repeats_in_id_order() -> Result<()> {
        if vulkano::VulkanLibrary::new().is_err() {
            return Ok(());
        }
        let gpu = crate::rendering::init_vulkan_headless();
        let memory =
            Arc::new(StandardMemoryAllocator::new_default(gpu.device.clone()));
        let allocator = Arc::new(StandardCommandBufferAllocator::new(
            gpu.device.clone(),
            Default::default(),
        ));
        let simulate = |input: Vec<(u64, SwarmBody)>,
                        gm,
                        steps|
         -> Result<Vec<SwarmBody>> {
            let count = input.len();
            let mut swarm = GpuSwarm::new(
                &gpu.queue,
                memory.clone(),
                SwarmSettings {
                    center: [0.; 3],
                    planet_radius: 2.,
                    diameter: 1.,
                    friction: 0.12,
                    restitution: 0.5,
                    gm,
                },
                input,
            )?;
            let mut cmd = AutoCommandBufferBuilder::primary(
                allocator.clone(),
                gpu.queue.queue_family_index(),
                CommandBufferUsage::OneTimeSubmit,
            )?;
            let slot = swarm.step(&mut cmd, 0.01, steps)?;
            let read = Buffer::new_slice(
                memory.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::TRANSFER_DST,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::HOST_RANDOM_ACCESS,
                    ..Default::default()
                },
                count as u64,
            )?;
            cmd.copy_buffer(CopyBufferInfo::buffers(
                swarm.buffers()[slot].clone(),
                read.clone(),
            ))?;
            vulkano::sync::now(gpu.device.clone())
                .then_execute(gpu.queue.clone(), cmd.build()?)?
                .then_signal_fence_and_flush()?
                .wait(None)?;
            let data = read.read()?.to_vec();
            Ok(data)
        };
        // Negative boundaries, hash aliases, partial workgroups and a bucket
        // with many more bodies than a fixed-slot grid could accommodate.
        let mut input: Vec<_> = (0..525u64)
            .map(|i| {
                let p = if i < 40 {
                    [-8., -6., -4.]
                } else {
                    [
                        ((i * 97) % 113) as f32 * 0.125 - 7.,
                        ((i * 31) % 89) as f32 * 0.125 - 5.,
                        12. + ((i * 47) % 31) as f32 * 0.125,
                    ]
                };
                (i, SwarmBody::new(p, [0.; 3]))
            })
            .collect();
        let first = simulate(input.clone(), 0., 1)?;
        for (i, b) in first.iter().enumerate() {
            let hits = input
                .iter()
                .filter(|(j, o)| {
                    *j != i as u64
                        && (0..3)
                            .map(|k| {
                                (input[i].1.position[k] - o.position[k]).powi(2)
                            })
                            .sum::<f32>()
                            < 1.
                })
                .count();
            assert_eq!(b.contacts, hits as u32, "body {i}");
        }
        let forward = simulate(input.clone(), 100., 4)?;
        input.reverse();
        let reverse = simulate(input, 100., 4)?;
        for (a, b) in forward.iter().zip(reverse) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.velocity, b.velocity);
            assert_eq!(a.contacts, b.contacts);
        }
        let output = simulate(
            vec![
                (1, SwarmBody::new([2.51, 0., 0.], [-2., 0., 0.])),
                (2, SwarmBody::new([10., 0., 0.], [0.; 3])),
                (3, SwarmBody::new([-4.1, 10., 0.], [1., 0., 0.])),
                (4, SwarmBody::new([-3.9, 10., 0.], [-1., 0., 0.])),
            ],
            100.,
            1,
        )?;
        assert_eq!(output[0].position, [2.5, 0., 0.]);
        assert!(output[0].velocity[0] > 0.);
        assert!((output[1].velocity[0] + 0.01).abs() < 1e-6);
        assert!(output[2].velocity[0] < 0. && output[3].velocity[0] > 0.);
        Ok(())
    }
}
