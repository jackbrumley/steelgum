//! Publish an immutable GPU texture that GPUI can sample on the shared queue.
use std::any::Any;
use std::collections::VecDeque;
use std::sync::{Arc, Weak};

use anyhow::{Context as _, Result};
use gpui::ImportedTextureHandle;
use gpui_wgpu::ImportedTextureExt as _;

use super::worker::GPU_TIMEOUT;

const CACHED_TEXTURES: usize = 3;
const IN_FLIGHT_FRAMES: usize = 2;

#[derive(Default)]
pub(super) struct Presentation {
    textures: Vec<TextureSlot>,
    in_flight: VecDeque<wgpu::SubmissionIndex>,
}

struct TextureSlot {
    texture: wgpu::Texture,
    imported: Weak<dyn Any + Send + Sync>,
}

pub(super) struct Texture {
    pub texture: wgpu::Texture,
    pub handle: ImportedTextureHandle,
}

impl Presentation {
    pub fn wait_for_room(&mut self, device: &wgpu::Device) -> Result<()> {
        if self.in_flight.len() == IN_FLIGHT_FRAMES {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: self.in_flight.pop_front(),
                    timeout: Some(GPU_TIMEOUT),
                })
                .context("The viewport GPU queue stopped making progress")?;
        }
        Ok(())
    }

    pub fn publish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rendered: &wgpu::Texture,
    ) -> Result<Texture> {
        let size = rendered.size();
        self.textures.retain(|slot| slot.texture.size() == size);
        // GPUI retains the imported payload through submission of its sample.
        // Once no frame owns it, the shared queue orders reuse after all prior samples.
        let available = self
            .textures
            .iter_mut()
            .find(|slot| slot.imported.strong_count() == 0);
        let texture = available.as_ref().map_or_else(
            || {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Steelgum viewport presentation"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: rendered.format(),
                    usage: wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::COPY_SRC
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            },
            |slot| slot.texture.clone(),
        );
        let handle = texture
            .create_view(&Default::default())
            .to_imported_handle()?;
        let imported = Arc::downgrade(&handle.payload);
        if let Some(slot) = available {
            slot.imported = imported;
        } else if self.textures.len() < CACHED_TEXTURES {
            self.textures.push(TextureSlot {
                texture: texture.clone(),
                imported,
            });
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Publish Steelgum viewport"),
        });
        encoder.copy_texture_to_texture(rendered.as_image_copy(), texture.as_image_copy(), size);
        // GPUI submits on this same queue after receiving the frame, so its draw waits for
        // the copy on the GPU without waiting on the UI thread.
        self.in_flight.push_back(queue.submit([encoder.finish()]));
        Ok(Texture { texture, handle })
    }
}
