//! The assets built into Bevy's crates: shaders and lookup tables.
//!
//! They load on another thread, so a test can't know after how many frames they
//! are there. Asking each one for its state makes "everything is loaded" a fact
//! that a test can wait for.

use std::path::{Path, PathBuf};

use bevy_asset::{
    io::{AssetSourceId, ErasedAssetReader},
    AssetPath, AssetServer, LoadState,
};
use bevy_tasks::{block_on, futures_lite::StreamExt};

use crate::failure::Problem;

/// The paths of all files that plugins have embedded, loaded or not.
pub(crate) struct EmbeddedAssets(Vec<AssetPath<'static>>);

impl EmbeddedAssets {
    /// Lists the files. Call this once all plugins are built, since they embed the files.
    pub(crate) fn find(server: &AssetServer) -> Self {
        let source = server
            .get_source(AssetSourceId::from("embedded"))
            .expect("the asset plugin adds the embedded source");
        let embedded = AssetSourceId::from("embedded");
        let paths = files_below_root(source.reader())
            .into_iter()
            .map(|file| AssetPath::from(file).with_source(embedded.clone()))
            .collect();
        Self(paths)
    }

    /// The files that something asked for and that are still on their way.
    pub(crate) fn loading(&self, server: &AssetServer) -> Vec<String> {
        self.in_state(server, |state| matches!(state, LoadState::Loading))
            .map(|(path, _)| path.to_string())
            .collect()
    }

    /// The files that something asked for and that couldn't be loaded.
    pub(crate) fn failed(&self, server: &AssetServer) -> Vec<Problem> {
        self.in_state(server, |state| matches!(state, LoadState::Failed(_)))
            .map(|(path, state)| Problem::AssetLoad {
                path: path.to_string(),
                error: load_error(&state),
            })
            .collect()
    }

    fn in_state<'a>(
        &'a self,
        server: &'a AssetServer,
        is_wanted: impl Fn(&LoadState) -> bool + 'a,
    ) -> impl Iterator<Item = (&'a AssetPath<'static>, LoadState)> + 'a {
        self.0
            .iter()
            .flat_map(|path| {
                server
                    .get_path_ids(path)
                    .into_iter()
                    .map(move |id| (path, id))
            })
            .filter_map(|(path, id)| Some((path, server.get_load_state(id)?)))
            .filter(move |(_, state)| is_wanted(state))
    }
}

fn load_error(state: &LoadState) -> String {
    match state {
        LoadState::Failed(error) => error.to_string(),
        other => format!("{other:?}"),
    }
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
