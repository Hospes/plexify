use std::rc::Rc;

use plexify::app::Build;
use plexify::cli::{self, Io};
use plexify::data::tmdb::TmdbTimeouts;
use plexify::data::tmdb::net::system_transport;
use plexify::platform::console;

fn main() {
    console::use_utf8();
    let args = plexify::platform::args::args();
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
