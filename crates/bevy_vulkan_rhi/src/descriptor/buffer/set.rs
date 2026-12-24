//! Sets in descriptor heaps: slots written with `vkGetDescriptorEXT`,
//! retaining what they name as pooled sets do.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ash::vk;

use super::heap::DescriptorHeap;
use crate::buffer::Buffer;
use crate::descriptor::write::{prepare, DescriptorWrite, Held};
use crate::descriptor::write_check::BufferLimits;
use crate::descriptor::{check_write_devices, BindingDesc, DescriptorError, SetLayout};
use crate::error::VulkanError;

/// A set's slot in a descriptor heap. Each written element keeps its
/// resources alive until it is overwritten or the set is dropped.
#[derive(Debug)]
pub struct DescriptorBufferSet {
    heap: Arc<DescriptorHeap>,
    layout: Arc<SetLayout>,
    offset: u64,
    held: Mutex<BTreeMap<(u32, u32), Held>>,
}

/// Bytes a write puts in the heap.
struct Piece {
    /// The first byte's offset in the heap.
    offset: u64,
    bytes: Vec<u8>,
}

/// One element's descriptor, as `vkGetDescriptorEXT` takes it.
enum Source {
    Address(vk::DescriptorAddressInfoEXT<'static>),
    Image(vk::DescriptorImageInfo),
    Sampler(vk::Sampler),
}

impl DescriptorBufferSet {
    pub(super) fn new(
        heap: &Arc<DescriptorHeap>,
        layout: &Arc<SetLayout>,
        offset: u64,
    ) -> Arc<Self> {
        Arc::new(Self {
            heap: heap.clone(),
            layout: layout.clone(),
            offset,
            held: Mutex::new(BTreeMap::new()),
        })
    }

    /// The heap the set lives in.
    pub fn heap(&self) -> &Arc<DescriptorHeap> {
        &self.heap
    }

    /// The set's layout.
    pub fn layout(&self) -> &Arc<SetLayout> {
        &self.layout
    }

    /// The set's offset in its heap.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Writes `writes` into the set, replacing what the elements held. A
    /// refused write changes nothing.
    ///
    /// # Safety
    /// No pending submission may read the written elements, and no list
    /// recorded but not yet submitted may read them either, since shaders
    /// read the heap's bytes when they run. Images must be in their given
    /// layouts when shaders read them.
    pub unsafe fn write(&self, writes: &[DescriptorWrite<'_>]) -> Result<(), VulkanError> {
        let device = self.layout.device();
        check_write_devices(device, writes)?;
        let limits = BufferLimits::new(device.limits());
        let desc = self.layout.desc();
        let prepared = prepare(desc, self.layout.max_variable_count(), writes, &limits)?;
        let pieces = self.pieces(writes)?;
        // Held until the set's records match, so concurrent writes to one
        // element can't leave it holding the other's resources.
        let _heap = self.heap.lock();
        let mut mapping = self.heap.buffer().map()?;
        // A piece is copied even if flushing it fails, so this copies them all
        // to keep the heap's bytes and the held resources in step.
        let mut written = Ok(());
        for piece in &pieces {
            written = written.and(mapping.write(piece.offset, &piece.bytes));
        }
        drop(mapping);
        let mut held = self.held();
        for entry in prepared.held {
            held.insert((entry.binding, entry.element), entry);
        }
        written
    }

    /// The bytes `writes` put in the heap, which must have been checked
    /// against the layout.
    fn pieces(&self, writes: &[DescriptorWrite<'_>]) -> Result<Vec<Piece>, VulkanError> {
        let desc = self.layout.desc();
        let functions = self
            .layout
            .device()
            .descriptor_buffer()
            .ok_or(DescriptorError::FeatureNotEnabled("descriptorBuffer"))?;
        let mut pieces = Vec::new();
        for write in writes {
            let (binding, first, _, _) = write.target();
            let target = desc.bindings.iter().find(|b| b.binding == binding);
            let base = self.layout.buffer_layout().and_then(|l| l.offset(binding));
            let (Some(target), Some(base)) = (target, base) else {
                return Err(DescriptorError::Invalid("the layout has no such binding").into());
            };
            let base = self.offset + base;
            if let DescriptorWrite::Inline { bytes, .. } = write {
                pieces.push(Piece {
                    offset: base + u64::from(first),
                    bytes: bytes.to_vec(),
                });
                continue;
            }
            for (element, source) in (first..).zip(sources(write)?) {
                // SAFETY: the write was checked against the layout, and the
                // extension and its feature are on.
                let bytes =
                    unsafe { descriptor_bytes(functions, &self.heap, target.kind, &source)? };
                pieces.extend(self.place(base, target, element, &bytes)?);
            }
        }
        Ok(pieces)
    }

    /// Splits one element's descriptor bytes into the pieces the layout wants.
    fn place(
        &self,
        base: u64,
        target: &BindingDesc,
        element: u32,
        bytes: &[u8],
    ) -> Result<Vec<Piece>, DescriptorError> {
        let placements = self
            .heap
            .limits()
            .placements(target.kind, element, target.count)
            .ok_or(DescriptorError::Invalid(
                "descriptor buffers don't hold this type",
            ))?;
        Ok(placements
            .into_iter()
            .map(|placement| Piece {
                offset: base + placement.dst as u64,
                bytes: bytes[placement.src].to_vec(),
            })
            .collect())
    }

    /// The buffers read through the set, for host-access tracking.
    pub(crate) fn buffers(&self) -> Vec<Arc<Buffer>> {
        self.held()
            .values()
            .filter_map(|held| held.buffer.clone())
            .collect()
    }

    fn held(&self) -> MutexGuard<'_, BTreeMap<(u32, u32), Held>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The descriptor sources of a write's elements. Inline writes have none.
fn sources(write: &DescriptorWrite<'_>) -> Result<Vec<Source>, VulkanError> {
    match *write {
        DescriptorWrite::Buffers { buffers, .. } => buffers
            .iter()
            .map(|b| {
                let range = if b.range == vk::WHOLE_SIZE {
                    b.buffer.size() - b.offset
                } else {
                    b.range
                };
                address(b.buffer, b.offset, range, vk::Format::UNDEFINED)
            })
            .collect(),
        DescriptorWrite::Images { images, .. } => Ok(images
            .iter()
            .map(|image| {
                Source::Image(vk::DescriptorImageInfo {
                    sampler: image.sampler.map_or(vk::Sampler::null(), |s| s.raw()),
                    image_view: image.view.raw(),
                    image_layout: image.layout,
                })
            })
            .collect()),
        DescriptorWrite::Samplers { samplers, .. } => {
            Ok(samplers.iter().map(|s| Source::Sampler(s.raw())).collect())
        }
        DescriptorWrite::TexelBuffers { views, .. } => views
            .iter()
            .map(|view| {
                let (offset, range) = view.offset_and_range();
                address(view.buffer(), offset, range, view.format())
            })
            .collect(),
        DescriptorWrite::Inline { .. } => Ok(Vec::new()),
        DescriptorWrite::AccelerationStructures { .. } => Err(DescriptorError::Invalid(
            "descriptor buffers don't hold acceleration structures yet",
        )
        .into()),
    }
}

fn address(
    buffer: &Arc<Buffer>,
    offset: u64,
    range: u64,
    format: vk::Format,
) -> Result<Source, VulkanError> {
    Ok(Source::Address(vk::DescriptorAddressInfoEXT {
        address: buffer.device_address()? + offset,
        range,
        format,
        ..Default::default()
    }))
}

/// The bytes `vkGetDescriptorEXT` writes for one element.
///
/// # Safety
/// `source` must name live resources fit for a descriptor of `kind`.
unsafe fn descriptor_bytes(
    functions: &ash::ext::descriptor_buffer::Device,
    heap: &DescriptorHeap,
    kind: vk::DescriptorType,
    source: &Source,
) -> Result<Vec<u8>, VulkanError> {
    use vk::DescriptorType as T;
    let size = heap.limits().size(kind).ok_or(DescriptorError::Invalid(
        "descriptor buffers don't hold this type",
    ))?;
    let data = match (source, kind) {
        (Source::Address(info), T::UNIFORM_BUFFER) => vk::DescriptorDataEXT {
            p_uniform_buffer: info,
        },
        (Source::Address(info), T::STORAGE_BUFFER) => vk::DescriptorDataEXT {
            p_storage_buffer: info,
        },
        (Source::Address(info), T::UNIFORM_TEXEL_BUFFER) => vk::DescriptorDataEXT {
            p_uniform_texel_buffer: info,
        },
        (Source::Address(info), T::STORAGE_TEXEL_BUFFER) => vk::DescriptorDataEXT {
            p_storage_texel_buffer: info,
        },
        (Source::Image(info), T::COMBINED_IMAGE_SAMPLER) => vk::DescriptorDataEXT {
            p_combined_image_sampler: info,
        },
        (Source::Image(info), T::SAMPLED_IMAGE) => vk::DescriptorDataEXT {
            p_sampled_image: info,
        },
        (Source::Image(info), T::STORAGE_IMAGE) => vk::DescriptorDataEXT {
            p_storage_image: info,
        },
        (Source::Image(info), T::INPUT_ATTACHMENT) => vk::DescriptorDataEXT {
            p_input_attachment_image: info,
        },
        (Source::Sampler(sampler), T::SAMPLER) => vk::DescriptorDataEXT { p_sampler: sampler },
        _ => {
            return Err(DescriptorError::Invalid("the write doesn't fit the binding's type").into())
        }
    };
    let info = vk::DescriptorGetInfoEXT::default().ty(kind).data(data);
    let mut bytes = vec![0_u8; size];
    // SAFETY: `data` points at `source`, which outlives the call, and the
    // caller vouches its resources are live and fit the type.
    unsafe { functions.get_descriptor(&info, &mut bytes) };
    Ok(bytes)
}
