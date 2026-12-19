use latech_alloc_observer::{CountingAllocator, PROCESS_COUNTER};
use std::{env, fs, path::PathBuf, process::ExitCode};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn main() -> ExitCode {
    let report_path = env::var_os("LATECH_ALLOCATION_REPORT").map(PathBuf::from);
    let baseline = PROCESS_COUNTER.snapshot();
    let code = latech_cli::main_entry();
    let counts = PROCESS_COUNTER.snapshot().since(baseline);
    if let Some(path) = report_path
        && let Err(error) = fs::write(&path, counts.report())
    {
        eprintln!(
            "latech-alloc-observer: cannot write allocation report {}: {error}",
            path.display()
        );
        return ExitCode::FAILURE;
    }
    code
}
