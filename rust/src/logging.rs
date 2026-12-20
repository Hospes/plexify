//! What the pipeline prints (Kotlin: `logging/Logger.kt`): lines indented by how deep in the pipeline they are, the
//! verbose ones only with `--verbose`.

use std::rc::Rc;

const INDENT: &str = "  ";

/// Where lines go and how deep in the pipeline the code that prints them is (Kotlin: `LoggingContext`). Tests pass
/// their own output to capture the transcript.
#[derive(Clone)]
pub struct Log {
    depth: usize,
    verbose: bool,
    output: Rc<dyn Fn(&str)>,
}

impl Log {
    pub fn new(verbose: bool, output: impl Fn(&str) + 'static) -> Log {
        Log {
            depth: 0,
            verbose,
            output: Rc::new(output),
        }
    }

    /// Prints to standard output, as Kotlin's `println` does.
    pub fn stdout(verbose: bool) -> Log {
        Log::new(verbose, crate::kotlin::console::println)
    }

    pub fn is_verbose(&self) -> bool {
        self.verbose
    }

    /// Always printed, indented by depth. Structural messages, warnings and errors.
    pub fn log(&self, message: &str) {
        let arrow = if self.depth > 0 { "-> " } else { "" };
        (self.output)(&format!("{}{arrow}{message}", INDENT.repeat(self.depth)));
    }

    /// Pipeline internals (parsing, cache, providers, scoring): printed only in verbose mode.
    pub fn debug(&self, message: &str) {
        if self.verbose {
            self.log(message);
        }
    }

    /// A file's outcome line: one flat indent in concise mode, indented by depth in verbose mode.
    pub fn status(&self, message: &str) {
        if self.verbose {
            self.log(message);
        } else {
            (self.output)(&format!("{INDENT}{message}"));
        }
    }

    /// The context one level deeper, for a nested pipeline step (Kotlin: `indent { … }`).
    pub fn indent(&self) -> Log {
        Log {
            depth: self.depth + 1,
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn captured(verbose: bool) -> (Log, Rc<RefCell<Vec<String>>>) {
        let lines = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lines);
        let log = Log::new(verbose, move |line| {
            sink.borrow_mut().push(line.to_string())
        });
        (log, lines)
    }

    #[test]
    fn lines_are_indented_by_depth_and_verbose_ones_are_printed_only_in_verbose_mode() {
        let (log, lines) = captured(false);
        log.log("top");
        log.indent().log("nested");
        log.indent().indent().debug("hidden");
        log.indent().indent().status("outcome");
        assert_eq!(*lines.borrow(), ["top", "  -> nested", "  outcome"]);

        let (log, lines) = captured(true);
        log.indent().indent().debug("shown");
        log.indent().indent().status("outcome");
        assert_eq!(*lines.borrow(), ["    -> shown", "    -> outcome"]);
    }
}
