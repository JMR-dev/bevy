//! The asset processor, from its start until it has processed each file.

use crate::{
    config,
    document::{Document, DocumentLoader, DocumentSaver, EXTENSION},
    single_thread::{init_task_pools, run, run_io_tasks},
};
use benches::bench;
use bevy_asset::{
    io::{
        memory::{Data, Dir, MemoryAssetReader, MemoryAssetWriter},
        AssetSourceBuilder, AssetSourceBuilders, AssetSourceId,
    },
    processor::{
        AssetProcessor, LoadTransformAndSave, LogEntry, ProcessorState, ProcessorTransactionLog,
        ProcessorTransactionLogFactory,
    },
    transformer::IdentityAssetTransformer,
    AssetPath,
};
use bevy_ecs::{error::BevyError, system::RunSystemOnce, world::World};
use bevy_tasks::BoxedFuture;
use core::time::Duration;
use criterion::{criterion_group, Criterion, Throughput};
use std::{path::Path, time::Instant};

criterion_group!(name = benches; config = config(); targets = process);

type DocumentProcess =
    LoadTransformAndSave<DocumentLoader, IdentityAssetTransformer<Document>, DocumentSaver>;

const FILES: usize = 500;

fn process(c: &mut Criterion) {
    init_task_pools();
    let mut group = c.benchmark_group(bench!("process"));
    group.throughput(Throughput::Elements(FILES as u64));

    // The first run in a project: each file is loaded, saved and hashed.
    let source = independent_files();
    assert_processes(&source);
    group.bench_function("new", |b| {
        b.iter_custom(|iterations| (0..iterations).map(|_| run_new(&source).0).sum());
    });

    // The same for files that include others, which have to be processed first.
    let source = dependent_files();
    assert_processes(&source);
    group.bench_function("new_with_dependencies", |b| {
        b.iter_custom(|iterations| (0..iterations).map(|_| run_new(&source).0).sum());
    });

    // Each later start: the processor only finds out that nothing has changed.
    let processed = run_new(&source).1;
    group.bench_function("unchanged", |b| {
        b.iter_custom(|iterations| {
            (0..iterations)
                .map(|_| run_processor(&source, &processed))
                .sum()
        });
    });
    group.finish();
}

/// Checks that the processor writes each file once, and nothing on the next run.
fn assert_processes(source: &Dir) {
    let processed = run_new(source).1;
    let paths: Vec<String> = (0..FILES).map(file_path).collect();
    let written = |path: &String| {
        let data = processed.get_asset(Path::new(path)).expect("processed");
        assert!(data.value().starts_with(b"text"));
        assert!(processed.get_metadata(Path::new(path)).is_some());
        data
    };
    let first: Vec<Data> = paths.iter().map(written).collect();
    run_processor(source, &processed);
    let second: Vec<Data> = paths.iter().map(written).collect();
    for (before, after) in first.iter().zip(&second) {
        let is_same_data = core::ptr::eq(before.value(), after.value());
        assert!(is_same_data, "an unchanged file was written again");
    }
}

fn file_path(index: usize) -> String {
    format!("folder_{}/file_{index}.{EXTENSION}", index / 100)
}

fn independent_files() -> Dir {
    let dir = Dir::default();
    for index in 0..FILES {
        let content = format!("text of file {index}");
        dir.insert_asset(Path::new(&file_path(index)), content.into_bytes());
    }
    dir
}

/// Every tenth file stands alone. The others include it.
fn dependent_files() -> Dir {
    let dir = Dir::default();
    for index in 0..FILES {
        let base = index / 10 * 10;
        let content = if index == base {
            format!("text of file {index}")
        } else {
            format!("include {}\n", file_path(base))
        };
        dir.insert_asset(Path::new(&file_path(index)), content.into_bytes());
    }
    dir
}

/// Processes all files into an empty folder, which it returns too.
fn run_new(source: &Dir) -> (Duration, Dir) {
    let processed = Dir::default();
    (run_processor(source, &processed), processed)
}

/// Starts a new processor and returns how long it took to finish.
fn run_processor(source: &Dir, processed: &Dir) -> Duration {
    let processor = create_processor(source, processed);
    let mut world = World::new();
    world.insert_resource(processor.clone());

    let start = Instant::now();
    world
        .run_system_once(AssetProcessor::start)
        .expect("the processor is a resource");
    run(processor.data().wait_until_finished());
    let elapsed = start.elapsed();

    assert!(run(processor.get_state()) == ProcessorState::Finished);
    // Let the processor's own tasks end, so that the next run doesn't have to.
    run_io_tasks();
    elapsed
}

fn create_processor(source: &Dir, processed: &Dir) -> AssetProcessor {
    let mut sources = AssetSourceBuilders::default();
    sources.insert(AssetSourceId::Default, source_builder(source, processed));
    let (processor, _) = AssetProcessor::new(&mut sources, false);
    processor.server().register_loader(DocumentLoader);
    processor.register_processor(DocumentProcess::from(DocumentSaver));
    processor.set_default_processor::<DocumentProcess>(EXTENSION);
    processor
        .data()
        .set_log_factory(Box::new(MemoryLogFactory))
        .expect("the processor hasn't started");
    processor
}

fn source_builder(source: &Dir, processed: &Dir) -> AssetSourceBuilder {
    let reader = MemoryAssetReader {
        root: source.clone(),
    };
    let writer = MemoryAssetWriter {
        root: source.clone(),
    };
    let processed_reader = MemoryAssetReader {
        root: processed.clone(),
    };
    let processed_writer = MemoryAssetWriter {
        root: processed.clone(),
    };
    AssetSourceBuilder::new(move || Box::new(reader.clone()))
        .with_writer(move |_| Some(Box::new(writer.clone())))
        .with_processed_reader(move || Box::new(processed_reader.clone()))
        .with_processed_writer(move |_| Some(Box::new(processed_writer.clone())))
}

/// Keeps the transaction log in memory, since the default one writes to the disk.
struct MemoryLogFactory;

impl ProcessorTransactionLogFactory for MemoryLogFactory {
    fn read(&self) -> BoxedFuture<'_, Result<Vec<LogEntry>, BevyError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn create_new_log(
        &self,
    ) -> BoxedFuture<'_, Result<Box<dyn ProcessorTransactionLog>, BevyError>> {
        Box::pin(async { Ok(Box::new(MemoryLog::default()) as Box<dyn ProcessorTransactionLog>) })
    }
}

#[derive(Default)]
struct MemoryLog(Vec<LogEntry>);

impl ProcessorTransactionLog for MemoryLog {
    fn begin_processing<'a>(
        &'a mut self,
        asset: &'a AssetPath<'_>,
    ) -> BoxedFuture<'a, Result<(), BevyError>> {
        self.push(LogEntry::BeginProcessing(asset.clone_owned()))
    }

    fn end_processing<'a>(
        &'a mut self,
        asset: &'a AssetPath<'_>,
    ) -> BoxedFuture<'a, Result<(), BevyError>> {
        self.push(LogEntry::EndProcessing(asset.clone_owned()))
    }

    fn unrecoverable(&mut self) -> BoxedFuture<'_, Result<(), BevyError>> {
        self.push(LogEntry::UnrecoverableError)
    }
}

impl MemoryLog {
    fn push(&mut self, entry: LogEntry) -> BoxedFuture<'_, Result<(), BevyError>> {
        self.0.push(entry);
        Box::pin(async { Ok(()) })
    }
}
