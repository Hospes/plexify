use std::rc::Rc;

use plexify::app::Build;
use plexify::cli::{self, Io};
use plexify::data::tmdb::TmdbTimeouts;
use plexify::data::tmdb::net::system_transport;
use plexify::kotlin::console;

fn main() {
    // Arguments and environment variables that aren't valid Unicode get U+FFFD where they break it.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let io = Io {
        env: Box::new(|name| {
            std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
        }),
        build: Build::THIS,
        transport: Box::new(system_transport),
        timeouts: TmdbTimeouts::default(),
        stdout: Rc::new(console::println),
        stderr: Rc::new(console::eprintln),
    };
    std::process::exit(cli::main(&args, io));
}
