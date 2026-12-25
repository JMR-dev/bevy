//! An asset type with a loader and a saver that do as little as possible, so that the benchmarks
//! measure the asset system around them.
//!
//! A file holds one entry per line: `use <path>` is a dependency, `include <path>` is a file whose
//! content becomes part of this one, `part <label>` is a labeled subasset, and anything else is
//! text.

use bevy_asset::{
    io::{Reader, Writer},
    saver::{AssetSaver, SavedAsset},
    Asset, AssetLoader, AssetPath, AsyncWriteExt, Handle, LoadContext,
};
use bevy_reflect::TypePath;
use serde::{Deserialize, Serialize};
use std::io;

/// The extension of the files that [`DocumentLoader`] loads.
pub const EXTENSION: &str = "document";

#[derive(Asset, TypePath)]
pub struct Document {
    pub bytes: Vec<u8>,
    #[dependency]
    dependencies: Vec<Handle<Document>>,
    #[dependency]
    parts: Vec<Handle<Part>>,
}

#[derive(Asset, TypePath)]
pub struct Part {
    _label: String,
}

/// As many settings as loaders often have, to give `.meta` files a common size.
#[derive(Clone, Serialize, Deserialize)]
pub struct DocumentSettings {
    /// Whether to look for entries. Without it, the whole file is text.
    pub has_entries: bool,
    pub scale: f32,
    pub language: Option<String>,
    pub tags: Vec<String>,
}

impl Default for DocumentSettings {
    fn default() -> Self {
        Self {
            has_entries: true,
            scale: 1.0,
            language: Some("en".into()),
            tags: vec!["story".into(), "draft".into()],
        }
    }
}

#[derive(Default, TypePath)]
pub struct DocumentLoader;

impl AssetLoader for DocumentLoader {
    type Asset = Document;
    type Settings = DocumentSettings;
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut document = Document {
            bytes: Vec::new(),
            dependencies: Vec::new(),
            parts: Vec::new(),
        };
        reader.read_to_end(&mut document.bytes).await?;
        if !settings.has_entries {
            return Ok(document);
        }

        let text = String::from_utf8(core::mem::take(&mut document.bytes))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("use", path)) => document
                    .dependencies
                    .push(load_context.load(path.to_owned())),
                Some(("include", path)) => {
                    let included = load_context
                        .load_builder()
                        .load_value::<Document>(path.to_owned())
                        .await
                        .map_err(io::Error::other)?;
                    document.bytes.extend_from_slice(&included.get().bytes);
                }
                Some(("part", label)) => {
                    let part = Part {
                        _label: label.into(),
                    };
                    let handle = load_context.add_labeled_asset(label.to_owned(), part);
                    document.parts.push(handle);
                }
                _ => document.bytes.extend_from_slice(line.as_bytes()),
            }
        }
        Ok(document)
    }

    fn extensions(&self) -> &[&str] {
        &[EXTENSION]
    }
}

/// Saves the text of a document. It asserts that there is nothing else to save.
#[derive(Default, TypePath)]
pub struct DocumentSaver;

impl AssetSaver for DocumentSaver {
    type Asset = Document;
    type Settings = ();
    type OutputLoader = DocumentLoader;
    type Error = io::Error;

    async fn save(
        &self,
        writer: &mut Writer,
        asset: SavedAsset<'_, '_, Self::Asset>,
        _settings: &Self::Settings,
        _asset_path: AssetPath<'_>,
    ) -> Result<DocumentSettings, Self::Error> {
        assert!(asset.dependencies.is_empty() && asset.parts.is_empty());
        writer.write_all(&asset.bytes).await?;
        Ok(DocumentSettings::default())
    }
}
