//! Tool used to build Bevy examples for wasm.

#[cfg(test)]
mod tests;

use std::{fs, path::PathBuf};

use clap::{Parser, ValueEnum};
use xshell::{cmd, Shell};

#[derive(Debug, Copy, Clone, ValueEnum)]
enum WebApi {
    Webgl2,
    Webgpu,
}

#[derive(Parser, Debug)]
struct Args {
    /// Examples to build
    examples: Vec<String>,

    #[arg(short, long)]
    /// Run tests
    test: bool,

    #[arg(short, long)]
    /// Run on the given browsers. By default, chromium, firefox, webkit
    browsers: Vec<String>,

    #[arg(short, long)]
    /// Stop after this number of frames
    frames: Option<usize>,

    #[arg(long, value_name = "FILE", conflicts_with = "frames")]
    /// CI testing config to embed in the example, which has to exit for a test to pass
    ci_testing_config: Option<PathBuf>,

    #[arg(
        long,
        value_name = "FOLDER",
        default_value = "examples/wasm/target",
        conflicts_with = "test"
    )]
    /// Write the files for the browser to this folder. The tests only load the default one
    out_dir: PathBuf,

    #[arg(long, conflicts_with = "test")]
    /// Write the files of each example to a folder of its own in the output folder
    folder_per_example: bool,

    #[arg(value_enum, short, long, default_value_t = WebApi::Webgl2)]
    /// Browser API to use for rendering
    api: WebApi,

    #[arg(short, long)]
    /// Optimize the wasm file for size with wasm-opt
    optimize_size: bool,

    #[arg(long)]
    /// Additional features to enable
    features: Vec<String>,

    #[arg(long)]
    /// Build the example in debug mode instead of release
    debug: bool,
}

impl Args {
    fn out_dir_of(&self, example: &str) -> PathBuf {
        if self.folder_per_example {
            self.out_dir.join(example)
        } else {
            self.out_dir.clone()
        }
    }

    fn ci_testing_config(&self) -> Option<String> {
        if let Some(path) = &self.ci_testing_config {
            let config = fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("Error reading {}: {error}", path.display()));
            return Some(config);
        }
        self.frames
            .map(|frames| format!("(events: [({frames}, AppExit)])"))
    }
}

fn main() {
    let cli = Args::parse();

    assert!(!cli.examples.is_empty(), "must have at least one example");

    let default_features = true;
    let mut features: Vec<&str> = cli.features.iter().map(String::as_str).collect();
    if let Some(config) = cli.ci_testing_config() {
        fs::write("ci_testing_config.ron", config).unwrap();
        features.push("bevy_ci_testing");
        features.push("bevy_feathers");
    }

    match cli.api {
        WebApi::Webgl2 => (),
        WebApi::Webgpu => {
            features.push("webgpu");
        }
    }

    let sh = Shell::new().unwrap();
    let features_string = features.join(",");
    let mut parameters = vec![];
    if !default_features {
        parameters.push("--no-default-features");
    }
    if !features.is_empty() {
        parameters.push("--features");
        parameters.push(&features_string);
    }
    // Cargo can compile several examples at the same time
    for example in &cli.examples {
        parameters.extend(["--example", example]);
    }

    let (profile, profile_dir) = if cli.debug {
        ("dev", "debug")
    } else if cli.optimize_size {
        ("wasm-release", "wasm-release")
    } else {
        ("release", "release")
    };

    let cmd = cmd!(
        sh,
        "cargo build {parameters...} --profile {profile} --target wasm32-unknown-unknown"
    );
    cmd.env("RUSTFLAGS", "--cfg getrandom_backend=\"wasm_js\"")
        .run()
        .expect("Error building example");

    for example in &cli.examples {
        let out_dir = cli.out_dir_of(example);
        let wasm_file = out_dir.join("wasm_example_bg.wasm");
        let optimized_wasm_file = out_dir.join("wasm_example_bg.wasm.optimized");

        cmd!(
            sh,
            "wasm-bindgen --out-dir {out_dir} --out-name wasm_example --target web target/wasm32-unknown-unknown/{profile_dir}/examples/{example}.wasm"
        )
        .run()
        .expect("Error creating wasm binding");

        if cli.optimize_size {
            cmd!(
                sh,
                "wasm-opt -Oz --output {optimized_wasm_file} {wasm_file}"
            )
            .run()
            .expect("Failed to optimize for size. Do you have wasm-opt correctly set up?");
        }

        if cli.test {
            let _dir = sh.push_dir(".github/start-wasm-example");
            let mut browsers = cli.browsers.clone();
            if !browsers.is_empty() {
                browsers.insert(0, "--project".to_string());
            }
            cmd!(sh, "pnpm exec playwright test --headed {browsers...}")
                .env("SCREENSHOT_PREFIX", format!("screenshot-{example}"))
                .run()
                .expect("Error running playwright test");
        }
    }
}
