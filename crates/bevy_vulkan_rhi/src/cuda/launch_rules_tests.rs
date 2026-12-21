//! Unit tests for the kernel launch checks.

use super::launch_rules::{check_launch, check_module_data, LaunchLimits};
use super::KernelLaunch;
use crate::commands::CommandError;

const LIMITS: LaunchLimits = LaunchLimits {
    group_count: [65_535; 3],
    group_size: [1024, 1024, 64],
    invocations: 1024,
};

fn launch(grid: [u32; 3], block: [u32; 3]) -> KernelLaunch<'static> {
    KernelLaunch {
        grid,
        block,
        shared_memory_bytes: 0,
        params: &[],
    }
}

#[test]
fn launches_within_the_compute_limits_pass() {
    assert!(check_launch(&launch([1, 1, 1], [16, 1, 1]), &LIMITS).is_ok());
    assert!(check_launch(&launch([65_535, 2, 1], [32, 32, 1]), &LIMITS).is_ok());
}

#[test]
fn empty_grids_and_blocks_are_refused() {
    for (grid, block) in [([0, 1, 1], [1, 1, 1]), ([1, 1, 1], [1, 0, 1])] {
        assert!(matches!(
            check_launch(&launch(grid, block), &LIMITS),
            Err(CommandError::Invalid(_))
        ));
    }
}

#[test]
fn launches_past_the_compute_limits_are_refused() {
    let over = [
        ([65_536, 1, 1], [1, 1, 1]),
        ([1, 1, 1], [1, 1, 65]),
        ([1, 1, 1], [64, 32, 1]),
    ];
    for (grid, block) in over {
        assert!(
            matches!(
                check_launch(&launch(grid, block), &LIMITS),
                Err(CommandError::OverLimit { .. })
            ),
            "{grid:?} {block:?}"
        );
    }
}

#[test]
fn modules_are_terminated_ptx_or_elf_cubins() {
    assert!(check_module_data(b".version 7.0\0").is_ok());
    assert!(check_module_data(b"\x7fELF\x02\x01").is_ok());
    for refused in [&b""[..], b".version 7.0", b"\x7fEL"] {
        assert!(matches!(
            check_module_data(refused),
            Err(CommandError::Invalid(_))
        ));
    }
}
