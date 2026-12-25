//! Heap sizes, and with `VK_EXT_memory_budget` how much of each is available.

use alloc::vec::Vec;

use ash::vk;

use super::MemoryAllocator;

/// One memory heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeapBudget {
    /// Heap size in bytes.
    pub size: u64,
    /// Heap flags, such as `DEVICE_LOCAL`.
    pub flags: vk::MemoryHeapFlags,
    /// How much this process can use, when `VK_EXT_memory_budget` is enabled.
    pub budget: Option<u64>,
    /// How much this process uses, when `VK_EXT_memory_budget` is enabled.
    pub usage: Option<u64>,
}

impl MemoryAllocator {
    /// Each heap's size and, when `VK_EXT_memory_budget` is enabled, its
    /// budget and usage. The budget changes over time, so query it per frame.
    pub fn heap_budgets(&self) -> Vec<HeapBudget> {
        let device = &self.device;
        let has_budget = device
            .enabled_extensions()
            .contains(&ash::ext::memory_budget::NAME);
        let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceMemoryProperties2::default();
        if has_budget {
            properties = properties.push_next(&mut budget);
        }
        // SAFETY: the physical device belongs to this instance, and the budget
        // structure is chained only when its extension is enabled.
        unsafe {
            device
                .instance
                .instance
                .get_physical_device_memory_properties2(device.physical_device, &mut properties);
        }
        let heaps = properties
            .memory_properties
            .memory_heaps_as_slice()
            .to_vec();
        heaps
            .iter()
            .enumerate()
            .map(|(index, heap)| HeapBudget {
                size: heap.size,
                flags: heap.flags,
                budget: has_budget.then_some(budget.heap_budget[index]),
                usage: has_budget.then_some(budget.heap_usage[index]),
            })
            .collect()
    }
}
