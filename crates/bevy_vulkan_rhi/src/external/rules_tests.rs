//! Unit tests for the external handle and host import rules.

use ash::vk;

use super::rules::{
    check_export, check_exportable, check_host_import, check_import_size, check_one,
    check_payload_import, check_support, Direction, ExternalError, ExternalSupport, Payload,
};

const OPAQUE: u32 = vk::ExternalMemoryHandleTypeFlags::OPAQUE_FD.as_raw();
const DMA_BUF: u32 = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT.as_raw();

fn exportable() -> ExternalSupport {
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
fn reads_semaphore_and_fence_properties() {
    let semaphore = vk::ExternalSemaphoreProperties {
        compatible_handle_types: vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD,
        external_semaphore_features: vk::ExternalSemaphoreFeatureFlags::IMPORTABLE,
        ..Default::default()
    };
    let support = ExternalSupport::from_semaphore(&semaphore);
    assert!(support.importable && !support.exportable);
    let fence = vk::ExternalFenceProperties {
        compatible_handle_types: vk::ExternalFenceHandleTypeFlags::OPAQUE_FD,
        external_fence_features: vk::ExternalFenceFeatureFlags::EXPORTABLE,
        ..Default::default()
    };
    let support = ExternalSupport::from_fence(&fence);
    assert!(support.exportable && !support.importable);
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
fn exported_types_must_go_together() {
    let both = ExternalSupport {
        compatible: OPAQUE | DMA_BUF,
        ..exportable()
    };
    assert!(check_export(&both, OPAQUE, OPAQUE | DMA_BUF).is_ok());
    assert!(check_export(&exportable(), OPAQUE, OPAQUE).is_ok());
    assert!(matches!(
        check_export(&exportable(), OPAQUE, OPAQUE | DMA_BUF),
        Err(ExternalError::Unsupported("handle types together"))
    ));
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
fn exports_only_the_handle_types_the_object_was_made_for() {
    assert!(check_exportable(OPAQUE | DMA_BUF, DMA_BUF).is_ok());
    assert!(matches!(
        check_exportable(OPAQUE, DMA_BUF),
        Err(ExternalError::Unsupported(
            "a handle type the object was made to export"
        ))
    ));
    for handle in [0, OPAQUE | DMA_BUF] {
        assert!(matches!(
            check_exportable(OPAQUE | DMA_BUF, handle),
            Err(ExternalError::Unsupported("one handle type"))
        ));
    }
}

#[test]
fn sync_fds_import_temporarily_and_only_they_may_be_already_signaled() {
    let allowed = [
        (Payload::SyncFd, true, false),
        (Payload::SyncFd, true, true),
        (Payload::Opaque, false, false),
        (Payload::Opaque, true, false),
    ];
    for (payload, temporary, signaled) in allowed {
        assert!(check_payload_import(payload, temporary, signaled).is_ok());
    }
    let refused = [
        (Payload::SyncFd, false, false, "a permanent sync fd import"),
        (
            Payload::Opaque,
            false,
            true,
            "a signaled payload for an opaque fd",
        ),
    ];
    for (payload, temporary, signaled, what) in refused {
        assert!(
            matches!(
                check_payload_import(payload, temporary, signaled),
                Err(ExternalError::Unsupported(named)) if named == what
            ),
            "{what}"
        );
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

#[test]
fn imported_memory_must_hold_the_resource() {
    assert!(check_import_size(4096, 4096).is_ok());
    assert!(check_import_size(8192, 4096).is_ok());
    let refused = check_import_size(4095, 4096).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "unsupported: imported memory smaller than the resource needs"
    );
}
