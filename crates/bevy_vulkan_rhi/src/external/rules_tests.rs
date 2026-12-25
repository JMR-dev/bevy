//! Unit tests for the external handle and host import rules.

use ash::vk;

use super::rules::{
    check_host_import, check_one, check_support, Direction, ExternalError, ExternalSupport,
};

pub(super) const OPAQUE: u32 = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD.as_raw();
pub(super) const DMA_BUF: u32 = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT.as_raw();

pub(super) fn exportable() -> ExternalSupport {
    ExternalSupport {
        compatible: OPAQUE,
        exportable: true,
        importable: false,
    }
}

#[test]
fn reads_memory_properties() {
    let properties = vk::ExternalMemoryProperties {
        external_memory_features: vk::ExternalMemoryFeatureFlags::EXPORTABLE
            | vk::ExternalMemoryFeatureFlags::IMPORTABLE,
        export_from_imported_handle_types: vk::ExternalMemoryHandleTypeFlags::empty(),
        compatible_handle_types: vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD,
    };
    let support = ExternalSupport::from_memory(&properties);
    assert_eq!(support.compatible, OPAQUE);
    assert!(support.exportable && support.importable);
}

#[test]
fn a_supported_handle_passes() {
    assert!(check_support(&exportable(), OPAQUE, Direction::Export).is_ok());
}

#[test]
fn refusals_are_named() {
    let cases = [
        (exportable(), 0, Direction::Export, "one handle type"),
        (
            exportable(),
            OPAQUE | DMA_BUF,
            Direction::Export,
            "one handle type",
        ),
        (exportable(), DMA_BUF, Direction::Export, "handle type"),
        (exportable(), OPAQUE, Direction::Import, "import"),
        (
            ExternalSupport {
                exportable: false,
                ..exportable()
            },
            OPAQUE,
            Direction::Export,
            "export",
        ),
    ];
    for (support, handle, direction, what) in cases {
        let refused = check_support(&support, handle, direction);
        assert!(
            matches!(refused, Err(ExternalError::Unsupported(named)) if named == what),
            "{what}: {refused:?}"
        );
    }
}

#[test]
fn queries_take_exactly_one_handle_type() {
    assert!(check_one(DMA_BUF).is_ok());
    for handle in [0, OPAQUE | DMA_BUF] {
        assert!(matches!(
            check_one(handle),
            Err(ExternalError::Unsupported("one handle type"))
        ));
    }
}

#[test]
fn host_imports_must_be_aligned() {
    assert!(check_host_import(4096, 8192, 4096).is_ok());
    let cases = [(4100, 8192), (4096, 100), (4096, 0)];
    for (address, size) in cases {
        assert!(
            matches!(
                check_host_import(address, size, 4096),
                Err(ExternalError::Misaligned { alignment: 4096 })
            ),
            "{address:#x} + {size}"
        );
    }
}
