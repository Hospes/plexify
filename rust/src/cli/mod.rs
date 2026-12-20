//! The command line (Kotlin: `App`, a Clikt 5.1.0 command with Mordant output). [`parser`] reads it as Clikt does,
//! [`echo`] prints as Mordant does, and [`crate::app`] runs the command.

pub mod argfile;
mod cell_width_table;
pub mod echo;
mod emoji_sequences;
pub mod help;
pub mod parser;
pub mod suggest;

use std::rc::Rc;

use crate::app::{self, Build, EXIT_FAILED, EXIT_OK, Environment};
use crate::data::tmdb::{TmdbTimeouts, Transport};
use parser::Command;

/// The synopsis Clikt prints above a usage error.
pub const USAGE: &str = "Usage: plexify [<options>] <source>... <destination>";

/// An environment variable's value by its name.
pub type Env = Box<dyn Fn(&str) -> Option<String>>;

/// What the command needs from outside, so tests can give their own.
pub struct Io {
    pub env: Env,
    pub build: Build,
    pub transport: Box<dyn FnOnce() -> Box<dyn Transport>>,
    pub timeouts: TmdbTimeouts,
    /// A line for standard output, without its line break.
    pub stdout: Rc<dyn Fn(&str)>,
    /// A line for standard error, without its line break.
    pub stderr: Rc<dyn Fn(&str)>,
}

/// Runs the command line [args] (without the program's name) and returns the exit status (Kotlin: `App.main`).
pub fn main(args: &[String], io: Io) -> i32 {
    let Io {
        env,
        build,
        transport,
        timeouts,
        stdout,
        stderr,
    } = io;
    let echo_out = {
        let stdout = Rc::clone(&stdout);
        move |message: &str| stdout(&echo::render(message))
    };
    let echo_err = move |message: &str| stderr(&echo::render(message));
    match parser::parse(args, &*env) {
        Err(error) => {
            let errors: Vec<String> = error
                .0
                .iter()
                .map(|message| format!("Error: {message}"))
                .collect();
            echo_err(&format!("{USAGE}\n\n{}", errors.join("\n")));
            EXIT_FAILED
        }
        Ok(Command::Version) => {
            echo_out(&format!("Plexify version {}", build.version));
            EXIT_OK
        }
        Ok(Command::Help) => {
            echo_out(help::HELP);
            EXIT_OK
        }
        Ok(Command::Run(options)) => {
            let environment = Environment {
                build,
                transport,
                timeouts,
                echo: Rc::new(echo_out),
                output: stdout,
            };
            match app::run(&options, environment) {
                Ok(status) => status,
                Err(fatal) => {
                    echo_err(&fatal.0);
                    EXIT_FAILED
                }
            }
        }
    }
}
