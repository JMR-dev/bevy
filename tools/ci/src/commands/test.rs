use crate::{args::Args, Prepare, PreparedCommand};
use argh::FromArgs;
use xshell::cmd;

/// Runs all tests (except for doc tests).
#[derive(FromArgs, Default)]
#[argh(subcommand, name = "test")]
pub struct TestCommand {}

impl Prepare for TestCommand {
    fn prepare<'a>(&self, sh: &'a xshell::Shell, args: Args) -> Vec<PreparedCommand<'a>> {
        let no_fail_fast = args.keep_going();
        let jobs = args.build_jobs();
        let test_threads = args.test_threads();

        let jobs_ref = &jobs;
        let test_threads_ref = &test_threads;

        // The bevy_ecs error tests need this set to test backtraces
        sh.set_var("RUST_BACKTRACE", "1");

        vec![
            PreparedCommand::new::<Self>(
                cmd!(
                    sh,
                    "cargo test --workspace --lib --bins --tests --features bevy_ecs/track_location {no_fail_fast...} {jobs_ref...} -- {test_threads_ref...}"
                ),
                "Please fix failing tests in output above.",
            ),
            PreparedCommand::new::<Self>(
                cmd!(
                    sh,
                    // `--benches` runs each benchmark once in order to verify that they behave
                    // correctly and do not panic.
                    "cargo test --workspace --benches {no_fail_fast...} {jobs_ref...}"
                ),
                "Please fix failing tests in output above.",
            ),
            PreparedCommand::new::<Self>(
                cmd!(
                    sh,
                    // Nothing in the workspace turns this feature on.
                    "cargo test -p bevy_platform --lib --tests --features rayon {no_fail_fast...} {jobs_ref...} -- {test_threads_ref...}"
                ),
                "Please fix failing tests in output above.",
            ),
            PreparedCommand::new::<Self>(
                cmd!(
                    sh,
                    // Without `std`, the crate has its own locks and clock. Other crates always
                    // turn `std` on for it.
                    "cargo test -p bevy_platform --lib --tests --no-default-features {no_fail_fast...} {jobs_ref...} -- {test_threads_ref...}"
                ),
                "Please fix failing tests in output above.",
            ),
        ]
    }
}
