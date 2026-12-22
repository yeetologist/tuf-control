use std::{
    io::{Error, Result},
    sync::mpsc,
    time::Duration,
};
use wgpu::{
    AdapterInfo, Backends, Device, DeviceType, Queue, RenderPipeline, Texture, TextureFormat,
};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
const SIZE: wgpu::Extent3d = wgpu::Extent3d {
    width: 1280,
    height: 720,
    depth_or_array_layers: 1,
};
const ROW: u32 = SIZE.width * 4;

pub(super) struct Scene {
    device: Device,
    queue: Queue,
    pipeline: RenderPipeline,
    target: Texture,
    view: wgpu::TextureView,
    pub(super) info: AdapterInfo,
}

fn pipeline(device: &Device) -> RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Filaments v1"),
        source: wgpu::ShaderSource::Wgsl(include_str!("filaments.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("shade"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn supported(info: &AdapterInfo) -> bool {
    info.backend == wgpu::Backend::Vulkan
        && info.device_type == DeviceType::DiscreteGpu
        && info.vendor == 0x10de
        && info.device == 0x2860
        && info.device_pci_bus_id == "0000:01:00.0"
}

impl Scene {
    pub(super) fn open() -> Result<Self> {
        Self::select(supported)
    }

    fn select(matches: impl Fn(&AdapterInfo) -> bool) -> Result<Self> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = Backends::VULKAN;
        let instance = wgpu::Instance::new(descriptor);
        let mut available = pollster::block_on(instance.enumerate_adapters(Backends::VULKAN))
            .into_iter()
            .filter(|a| matches(&a.get_info()));
        let adapter = available
            .next()
            .ok_or_else(|| Error::other("no matching Vulkan adapter with verified PCI address"))?;
        if available.next().is_some() {
            return Err(Error::other("ambiguous Vulkan adapter"));
        }
        let info = adapter.get_info();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(Error::other)?;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: SIZE,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let pipeline = pipeline(&device);
        Ok(Self {
            device,
            queue,
            pipeline,
            target,
            view,
            info,
        })
    }

    fn complete(&self, encoder: wgpu::CommandEncoder) -> Result<()> {
        let id = self
            .queue
            .submit([encoder.finish()])
            .ok_or_else(|| Error::other("Vulkan submission failed"))?;
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(id),
                timeout: Some(Duration::from_millis(800)),
            })
            .map_err(Error::other)?;
        Ok(())
    }

    pub(super) fn frame(&self, frame: u32) -> Result<()> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.draw(0..3, frame..frame + 1);
        }
        self.complete(encoder)
    }

    pub(super) fn verify(&self, frame: u32) -> Result<()> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(ROW),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut source = self.target.as_image_copy();
        source.origin.y = SIZE.height / 2;
        encoder.copy_texture_to_buffer(
            source,
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout::default(),
            },
            wgpu::Extent3d { height: 1, ..SIZE },
        );
        self.complete(encoder)?;
        let (tx, rx) = mpsc::sync_channel(1);
        buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_millis(800)),
            })
            .map_err(Error::other)?;
        rx.try_recv().map_err(Error::other)?.map_err(Error::other)?;
        let pixels = buffer.get_mapped_range(..).map_err(Error::other)?;
        check_row(&pixels, frame)
    }
}

fn check_row(row: &[u8], frame: u32) -> Result<()> {
    if row.len() != ROW as usize
        || !row
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == frame.to_le_bytes()[0])
        || !row.as_chunks::<4>().0.iter().any(|p| p[..3] != row[..3])
    {
        return Err(Error::other("stale or blank Vulkan output"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_blank_or_stale_output() {
        let mut data = vec![0; ROW as usize];
        assert!(check_row(&data, 0).is_err());
        data[8] = 123;
        assert!(check_row(&data, 256).is_ok());
        assert!(check_row(&data, 1).is_err());
        data[7] = 42;
        assert!(check_row(&data, 0).is_err());
    }
    #[test]
    fn software_vulkan_frames() -> Result<()> {
        if std::env::var_os("TUF_TEST_LAVAPIPE").is_none() {
            return Ok(());
        }
        let scene = Scene::select(|i| {
            i.device_type == DeviceType::Cpu && i.name.to_lowercase().contains("llvmpipe")
        })?;
        assert!(!supported(&scene.info));
        let mut fake = scene.info.clone();
        fake.vendor = 0x10de;
        fake.device = 0x2860;
        fake.device_type = DeviceType::DiscreteGpu;
        fake.device_pci_bus_id = "0000:01:00.0".into();
        assert!(supported(&fake));
        fake.device_pci_bus_id = "0000:02:00.0".into();
        assert!(!supported(&fake));
        for n in [1, 257, 512] {
            scene.frame(n)?;
            scene.verify(n)?;
            assert!(scene.verify(n + 1).is_err());
        }
        let report = crate::measure(|| Ok(None), &scene, crate::gpu::Mode::Quick)?;
        assert!(
            report["duration_us"]
                .as_u64()
                .is_some_and(|us| us >= 5_000_000)
        );
        assert!(report["frames"].as_u64().is_some_and(|n| n > 0));
        assert!(report["fps_avg"].as_f64().is_some_and(|n| n > 0.0));
        Ok(())
    }
}
