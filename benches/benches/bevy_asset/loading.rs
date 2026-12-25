//! Loading through the [`AssetServer`], until each asset and its dependencies are in the app.

use crate::{
    config,
    document::{Document, DocumentLoader, DocumentSettings, Part, EXTENSION},
    single_thread::{init_task_pools, run_io_tasks},
};
use benches::bench;
use bevy_app::App;
use bevy_asset::{
    io::{
        memory::{Dir, MemoryAssetReader},
        AssetSourceBuilder, AssetSourceId,
    },
    meta::{AssetAction, AssetMeta, AssetMetaDyn},
    Asset, AssetApp, AssetPlugin, AssetServer, Assets, Handle,
};
use bevy_reflect::TypePath;
use core::{hint::black_box, time::Duration};
use criterion::{criterion_group, Criterion, Throughput};
use std::{path::Path, time::Instant};

criterion_group!(name = benches; config = config(); targets = load, load_again);

/// Loads files and drops them again. Only the loading is measured, except in `unload`.
fn load(c: &mut Criterion) {
    let mut group = c.benchmark_group(bench!("load"));
    for files in [
        many_small(),
        many_small_with_meta(),
        few_large(),
        shared_dependencies(),
        dependency_chains(),
        labeled(),
    ] {
        let mut library = Library::new(&files);
        let (_, handles) = library.load();
        assert_eq!(library.count::<Document>(), files.documents);
        assert_eq!(library.count::<Part>(), files.parts);
        assert_eq!(library.byte_count(), files.bytes);
        library.unload(handles);

        group.throughput(Throughput::Elements((files.documents + files.parts) as u64));
        group.bench_function(files.name, |b| {
            b.iter_custom(|iterations| {
                let mut total = Duration::ZERO;
                for _ in 0..iterations {
                    let (elapsed, handles) = library.load();
                    total += elapsed;
                    library.unload(handles);
                }
                total
            });
        });
    }

    let files = shared_dependencies();
    let mut library = Library::new(&files);
    group.throughput(Throughput::Elements(files.documents as u64));
    group.bench_function("unload", |b| {
        b.iter_custom(|iterations| {
            let mut total = Duration::ZERO;
            for _ in 0..iterations {
                let (_, handles) = library.load();
                total += library.unload(handles);
            }
            total
        });
    });
    group.finish();
}

/// Asks for assets that are loaded already, as games do when they spawn things by path.
fn load_again(c: &mut Criterion) {
    let files = many_small();
    let mut library = Library::new(&files);
    let (_, handles) = library.load();
    let server = library.app.world().resource::<AssetServer>().clone();
    for (path, handle) in library.paths.iter().zip(&handles) {
        assert_eq!(&server.load::<Document>(path), handle);
    }

    let mut group = c.benchmark_group(bench!("load_again"));
    group.throughput(Throughput::Elements(files.documents as u64));
    group.bench_function("many_small", |b| {
        b.iter(|| {
            for path in &library.paths {
                black_box(server.load::<Document>(path));
            }
        });
    });
    group.finish();
}

/// Files in memory, and what has to be in the app once all of them are loaded.
struct Files {
    name: &'static str,
    dir: Dir,
    /// The files to load directly. The others are dependencies.
    paths: Vec<String>,
    documents: usize,
    parts: usize,
    bytes: usize,
}

impl Files {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            dir: Dir::default(),
            paths: Vec::new(),
            documents: 0,
            parts: 0,
            bytes: 0,
        }
    }

    /// Adds a file with some text after the given lines.
    fn add(&mut self, path: &str, lines: &str) {
        const TEXT: &str = "The quick brown fox jumps over the lazy dog.";
        let content = format!("{lines}{TEXT}");
        self.dir.insert_asset(Path::new(path), content.into_bytes());
        self.documents += 1;
        self.bytes += TEXT.len();
    }
}

/// The overhead for each file, in folders of 100.
fn many_small() -> Files {
    let mut files = Files::new("many_small");
    for index in 0..2000 {
        let path = format!("folder_{}/file_{index}.{EXTENSION}", index / 100);
        files.add(&path, "");
        files.paths.push(path);
    }
    files
}

/// The same, but each file has a `.meta` file to parse.
fn many_small_with_meta() -> Files {
    let mut files = many_small();
    files.name = "many_small_with_meta";
    let meta = serialized_meta(DocumentSettings::default());
    for path in &files.paths {
        files.dir.insert_meta(Path::new(path), meta.clone());
    }
    files
}

/// The cost for each byte.
fn few_large() -> Files {
    const SIZE: usize = 4 * 1024 * 1024;
    let mut files = Files::new("few_large");
    let meta = serialized_meta(DocumentSettings {
        has_entries: false,
        ..Default::default()
    });
    for index in 0..4 {
        let path = format!("large_{index}.{EXTENSION}");
        files.dir.insert_asset(Path::new(&path), vec![index; SIZE]);
        files.dir.insert_meta(Path::new(&path), meta.clone());
        files.paths.push(path);
        files.documents += 1;
        files.bytes += SIZE;
    }
    files
}

/// Files that use several of a smaller set, as scenes and materials do. Most of the work is to
/// find handles that exist already, and to tell each file when its dependencies are loaded.
fn shared_dependencies() -> Files {
    const DEPENDENCIES: usize = 500;
    let mut files = Files::new("shared_dependencies");
    for index in 0..DEPENDENCIES {
        files.add(&format!("dependency_{index}.{EXTENSION}"), "");
    }
    for index in 0..500 {
        let path = format!("root_{index}.{EXTENSION}");
        let lines: String = (0..10)
            .map(|step| (index * 7 + step * 31) % DEPENDENCIES)
            .map(|dependency| format!("use dependency_{dependency}.{EXTENSION}\n"))
            .collect();
        files.add(&path, &lines);
        files.paths.push(path);
    }
    files
}

/// Files that each use the next one, so that a loaded file is reported through many others.
fn dependency_chains() -> Files {
    const LENGTH: usize = 20;
    let mut files = Files::new("dependency_chains");
    for chain in 0..50 {
        for link in 0..LENGTH {
            let next = link + 1;
            let line = if next < LENGTH {
                format!("use chain_{chain}/link_{next}.{EXTENSION}\n")
            } else {
                String::new()
            };
            files.add(&format!("chain_{chain}/link_{link}.{EXTENSION}"), &line);
        }
        files
            .paths
            .push(format!("chain_{chain}/link_0.{EXTENSION}"));
    }
    files
}

/// Files with many subassets, as glTF files have.
fn labeled() -> Files {
    const PARTS: usize = 100;
    let mut files = Files::new("labeled_subassets");
    for index in 0..20 {
        let path = format!("model_{index}.{EXTENSION}");
        let lines: String = (0..PARTS)
            .map(|part| format!("part Mesh{part}\n"))
            .collect();
        files.add(&path, &lines);
        files.paths.push(path);
        files.parts += PARTS;
    }
    files
}

fn serialized_meta(settings: DocumentSettings) -> Vec<u8> {
    AssetMeta::<DocumentLoader, ()>::new(AssetAction::Load {
        loader: DocumentLoader::type_path().into(),
        settings,
    })
    .serialize()
}

/// An app that loads from memory.
struct Library {
    app: App,
    paths: Vec<String>,
}

impl Library {
    fn new(files: &Files) -> Self {
        init_task_pools();
        let reader = MemoryAssetReader {
            root: files.dir.clone(),
        };
        let mut app = App::new();
        app.register_asset_source(
            AssetSourceId::Default,
            AssetSourceBuilder::new(move || Box::new(reader.clone())),
        )
        .add_plugins(AssetPlugin {
            watch_for_changes_override: Some(false),
            use_asset_processor_override: Some(false),
            ..Default::default()
        })
        .init_asset::<Document>()
        .init_asset::<Part>()
        .register_asset_loader(DocumentLoader);
        app.finish();
        app.cleanup();
        app.update();
        Self {
            app,
            paths: files.paths.clone(),
        }
    }

    /// Loads all files and returns how long it took until they and their dependencies were ready.
    fn load(&mut self) -> (Duration, Vec<Handle<Document>>) {
        const MAX_UPDATES: usize = 1000;
        let server = self.app.world().resource::<AssetServer>().clone();

        let start = Instant::now();
        let handles: Vec<Handle<Document>> =
            self.paths.iter().map(|path| server.load(path)).collect();
        for _ in 0..MAX_UPDATES {
            run_io_tasks();
            self.app.update();
            // The last one is likely to be ready last, so most of the time this looks at one only.
            let mut newest_first = handles.iter().rev();
            if newest_first.all(|handle| server.is_loaded_with_dependencies(handle)) {
                return (start.elapsed(), handles);
            }
        }
        panic!("the files weren't loaded after {MAX_UPDATES} updates");
    }

    /// Drops all assets and returns how long it took until they were gone.
    fn unload(&mut self, handles: Vec<Handle<Document>>) -> Duration {
        const MAX_UPDATES: usize = 1000;
        let start = Instant::now();
        drop(handles);
        for _ in 0..MAX_UPDATES {
            self.app.update();
            if self.count::<Document>() == 0 && self.count::<Part>() == 0 {
                return start.elapsed();
            }
        }
        panic!("the assets weren't dropped after {MAX_UPDATES} updates");
    }

    fn count<A: Asset>(&self) -> usize {
        self.app.world().resource::<Assets<A>>().len()
    }

    fn byte_count(&self) -> usize {
        self.app
            .world()
            .resource::<Assets<Document>>()
            .iter()
            .map(|(_, document)| document.bytes.len())
            .sum()
    }
}
