//! Reading and writing `.meta` files. The asset server looks for one with each file that it loads,
//! and the processor reads and writes up to two for each file that it processes.

use crate::{
    config,
    document::{DocumentLoader, DocumentSettings, EXTENSION},
    single_thread::{init_task_pools, run},
};
use benches::bench;
use bevy_asset::{
    io::{
        memory::{Dir, MemoryAssetReader, MemoryAssetWriter},
        AssetSourceBuilder, AssetSourceBuilders, AssetSourceId,
    },
    meta::{AssetAction, AssetMeta, AssetMetaDyn, ProcessDependencyInfo, ProcessedInfo},
    AssetMetaCheck, AssetServer, AssetServerMode, UnapprovedPathMode,
};
use bevy_reflect::TypePath;
use core::{hint::black_box, time::Duration};
use criterion::{criterion_group, Criterion, Throughput};
use std::{path::Path, sync::Arc, time::Instant};

criterion_group!(name = benches; config = config(); targets = text, write_default);

/// The `.meta` file of an asset that is loaded with [`DocumentLoader`].
type Meta = AssetMeta<DocumentLoader, ()>;

/// How many files each measurement handles.
const FILES: usize = 200;

/// Turns the text of a `.meta` file into settings, and settings into text.
///
/// `processed` is the longer file that the processor writes for a file made from four others.
fn text(c: &mut Criterion) {
    let mut group = c.benchmark_group(bench!("text"));
    group.throughput(Throughput::Elements(FILES as u64));
    for (name, meta) in [("default", default_meta()), ("processed", processed_meta())] {
        let text = meta.serialize();
        assert_eq!(Meta::deserialize(&text).unwrap().serialize(), text);

        group.bench_function(format!("parse_{name}"), |b| {
            b.iter(|| {
                for _ in 0..FILES {
                    black_box(Meta::deserialize(black_box(&text)).unwrap());
                }
            });
        });
        group.bench_function(format!("write_{name}"), |b| {
            b.iter(|| {
                for _ in 0..FILES {
                    black_box(black_box(&meta).serialize());
                }
            });
        });
    }
    group.finish();
}

/// Writes the default `.meta` file next to files that have none.
fn write_default(c: &mut Criterion) {
    init_task_pools();
    let paths: Vec<String> = (0..FILES)
        .map(|index| format!("folder/file_{index}.{EXTENSION}"))
        .collect();
    let dir = Dir::default();
    for path in &paths {
        dir.insert_asset_text(Path::new(path), "text");
    }
    let server = server(&dir);

    write_all(&server, &paths);
    let expected = default_meta().serialize();
    for path in &paths {
        let written = dir.remove_metadata(Path::new(path)).unwrap();
        assert_eq!(written.value(), expected);
    }

    let mut group = c.benchmark_group(bench!("write_default"));
    group.throughput(Throughput::Elements(FILES as u64));
    group.bench_function("files", |b| {
        b.iter_custom(|iterations| {
            let mut total = Duration::ZERO;
            for _ in 0..iterations {
                total += write_all(&server, &paths);
                for path in &paths {
                    dir.remove_metadata(Path::new(path));
                }
            }
            total
        });
    });
    group.finish();
}

fn write_all(server: &AssetServer, paths: &[String]) -> Duration {
    let start = Instant::now();
    run(async {
        for path in paths {
            server
                .write_default_loader_meta_file_for_path(path)
                .await
                .expect("the file has no meta yet");
        }
    });
    start.elapsed()
}

fn server(dir: &Dir) -> AssetServer {
    let reader = MemoryAssetReader { root: dir.clone() };
    let writer = MemoryAssetWriter { root: dir.clone() };
    let mut sources = AssetSourceBuilders::default();
    sources.insert(
        AssetSourceId::Default,
        AssetSourceBuilder::new(move || Box::new(reader.clone()))
            .with_writer(move |_| Some(Box::new(writer.clone()))),
    );
    let server = AssetServer::new_with_meta_check(
        Arc::new(sources.build_sources(false, false)),
        AssetServerMode::Unprocessed,
        AssetMetaCheck::Always,
        false,
        UnapprovedPathMode::default(),
    );
    server.register_loader(DocumentLoader);
    server
}

fn default_meta() -> Meta {
    Meta::new(AssetAction::Load {
        loader: DocumentLoader::type_path().into(),
        settings: DocumentSettings::default(),
    })
}

fn processed_meta() -> Meta {
    let mut meta = default_meta();
    meta.processed_info = Some(ProcessedInfo {
        hash: [1; 32],
        full_hash: [2; 32],
        process_dependencies: (0..4)
            .map(|index| ProcessDependencyInfo {
                full_hash: [index; 32],
                path: format!("folder/file_{index}.{EXTENSION}").into(),
            })
            .collect(),
    });
    meta
}
