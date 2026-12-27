//! The binary: the server without arguments or with `serve`, and every console command.

use std::process::ExitCode;

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// Hands out the memory. A server that runs for weeks must not grow by breaking it into pieces. Under days of changing
/// load this one stayed where it was and gave back what a peak had taken, while the one of Linux and the one that the
/// framework comes with went on growing: see `parity/search-time`.
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

fn main() -> ExitCode {
    raise_open_files();
    let is_server = matches!(std::env::args().nth(1).as_deref(), None | Some("serve"));
    let application = if is_server { app::create_server() } else { app::create() };
    application.run()
}

/// Allows this process as many open files and connections as the computer gives it. Every program starts with far fewer,
/// 1,024 on many servers, for the sake of old ones, and a busy hour needs more: each search asks all suppliers at once.
/// The Go service never meets that border, because every Go program does this by itself.
fn raise_open_files() {
    let allowed = getrlimit(Resource::Nofile).maximum;
    let limit = Rlimit {
        current: allowed,
        maximum: allowed,
    };
    // Where it is refused the server works with what it has.
    let _ = setrlimit(Resource::Nofile, limit);
}
