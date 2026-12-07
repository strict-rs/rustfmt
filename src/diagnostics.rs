use std::cell::RefCell;
use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use rustc_errors::emitter::Destination;

thread_local! {
    static CAPTURE: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct Capture {
    output: Buffer,
    stdout_color: bool,
    stderr_color: bool,
}

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Restore(Option<Capture>);

impl Drop for Restore {
    fn drop(&mut self) {
        CAPTURE.replace(self.0.take());
    }
}

pub(crate) fn capture<T>(
    stdout_color: bool,
    stderr_color: bool,
    run: impl FnOnce() -> T,
) -> (T, Vec<u8>) {
    let output = Buffer::default();
    let previous = CAPTURE.replace(Some(Capture {
        output: output.clone(),
        stdout_color,
        stderr_color,
    }));
    let restore = Restore(previous);
    let result = run();
    drop(restore);
    let bytes = std::mem::take(&mut *output.0.lock().unwrap_or_else(PoisonError::into_inner));
    (result, bytes)
}

pub(crate) fn write(arguments: fmt::Arguments<'_>) {
    if let Some(mut output) =
        CAPTURE.with_borrow(|capture| capture.as_ref().map(|capture| capture.output.clone()))
    {
        let _ = output.write_fmt(arguments);
    } else {
        eprint!("{arguments}");
    }
}

macro_rules! warning {
    ($($argument:tt)*) => {{
        $crate::diagnostics::write(format_args!("{}\n", format_args!($($argument)*)));
    }};
}

pub(crate) use warning;

pub(crate) fn stdout_color() -> bool {
    CAPTURE.with_borrow(|capture| {
        capture.as_ref().map_or_else(
            || term::stdout().is_some_and(|terminal| terminal.supports_color()),
            |capture| capture.stdout_color,
        )
    })
}

pub(crate) fn stderr_color() -> bool {
    CAPTURE.with_borrow(|capture| {
        capture.as_ref().map_or_else(
            || term::stderr().is_some_and(|terminal| terminal.supports_color()),
            |capture| capture.stderr_color,
        )
    })
}

pub(crate) fn parser_destination(color: bool) -> Option<Destination> {
    CAPTURE.with_borrow(|capture| {
        capture.as_ref().map(|capture| {
            let output = Box::new(capture.output.clone()) as Box<dyn Write + Send>;
            if color && capture.stderr_color {
                Destination::always_ansi(output)
            } else {
                Destination::never(output)
            }
        })
    })
}
