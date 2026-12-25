//! The assets built into Bevy's crates: shaders and lookup tables.
//!
//! They load on another thread, so a test can't know after how many frames they
//! are there. Asking each embedded file for its state makes "everything is
//! loaded" a fact that a test can wait for.
//!
//! A file that a plugin asks for but no longer embeds isn't among them, and
//! the asset server doesn't list what it was asked for. It does announce
//! every load that failed, so those messages are where failures come from.

use std::path::{Path, PathBuf};

use bevy_asset::{
    io::{AssetSourceId, ErasedAssetReader},
    AssetPath, AssetServer, LoadState, UntypedAssetLoadFailedEvent,
};
use bevy_ecs::{
    message::{MessageCursor, Messages},
    world::World,
};
use bevy_tasks::{block_on, futures_lite::StreamExt};

use crate::failure::Problem;

/// What the harness knows about the assets of an app.
pub(crate) struct AssetWatch {
    /// The paths of all files that plugins have embedded, loaded or not.
    embedded: Vec<AssetPath<'static>>,
    /// How far the announcements of failed loads have been read.
    announced: MessageCursor<UntypedAssetLoadFailedEvent>,
    /// Every load that failed so far, of any asset.
    failed: Vec<Problem>,
}

impl AssetWatch {
    /// Lists the embedded files. Call this once all plugins are built, since
    /// they embed the files.
    ///
    /// # Panics
    ///
    /// If no file is found. Bevy's render plugins embed their shaders, so an
    /// empty list means that the files are no longer where this looks, and
    /// that no test would wait for them.
    pub(crate) fn new(main_world: &World) -> Self {
        let server = main_world.resource::<AssetServer>();
        let source = server
            .get_source(AssetSourceId::from("embedded"))
            .expect("the asset plugin adds the embedded source");
        let embedded: Vec<_> = files_below_root(source.reader())
            .into_iter()
            .map(|file| AssetPath::from(file).with_source(AssetSourceId::from("embedded")))
            .collect();
        assert!(
            !embedded.is_empty(),
            "the embedded asset source lists no file, though the render plugins embed their shaders"
        );
        Self {
            embedded,
            announced: failed_loads(main_world).get_cursor(),
            failed: Vec::new(),
        }
    }

    /// The embedded files that something asked for and that are still on their way.
    pub(crate) fn loading(&self, server: &AssetServer) -> Vec<String> {
        self.embedded
            .iter()
            .filter(|path| is_loading(server, path))
            .map(ToString::to_string)
            .collect()
    }

    /// Every load that the asset server has announced as failed, in this
    /// frame or an earlier one.
    ///
    /// The server answers on another thread. A failure is here from the
    /// frame on in which the server announces it, which is usually the first
    /// one after the asset was asked for, but may be a later one.
    pub(crate) fn failed(&mut self, main_world: &World) -> Vec<Problem> {
        let announced = self.announced.read(failed_loads(main_world));
        self.failed
            .extend(announced.map(|failed| Problem::AssetLoad {
                path: failed.path.to_string(),
                error: failed.error.to_string(),
            }));
        self.failed.clone()
    }
}

fn failed_loads(main_world: &World) -> &Messages<UntypedAssetLoadFailedEvent> {
    main_world.resource::<Messages<UntypedAssetLoadFailedEvent>>()
}

fn is_loading(server: &AssetServer, path: &AssetPath<'static>) -> bool {
    server
        .get_path_ids(path)
        .into_iter()
        .filter_map(|id| server.get_load_state(id))
        .any(|state| matches!(state, LoadState::Loading))
}

/// Walks the source's folders. They are in memory, so reading them never waits.
fn files_below_root(reader: &dyn ErasedAssetReader) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in entries(reader, &folder) {
            let is_folder = block_on(reader.is_directory(&entry))
                .expect("an entry that was just listed exists");
            if is_folder {
                folders.push(entry);
            } else {
                files.push(entry);
            }
        }
    }
    files
}

fn entries(reader: &dyn ErasedAssetReader, folder: &Path) -> Vec<PathBuf> {
    let stream = block_on(reader.read_directory(folder))
        .expect("the folder was listed by its parent, or is the root");
    block_on(stream.collect())
}
