//! Everything the person running the program is meant to read.
//!
//! Diagnostics go through `tracing` instead; this module is only for the
//! handful of lines that make the program understandable while it runs.

use std::fmt::Display;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use console::{Term, style};

use miband_heart_rate::Explain;

/// Prints the program name and version as a heading.
pub fn banner() {
    let name = style("Mi Band heart rate").bold();
    let version = style(format!("v{}", env!("CARGO_PKG_VERSION"))).dim();
    println!("\n{name} {version}");
}

/// A section heading, e.g. "Setup".
pub fn heading(text: impl Display) {
    println!("\n{}", style(text).bold());
}

/// A numbered step inside the setup, e.g. "1/5  Enable sharing".
pub fn step(index: usize, total: usize, text: impl Display) {
    println!(
        "\n{} {}",
        style(format!("{index}/{total}")).cyan().bold(),
        style(text).bold()
    );
}

/// A neutral line of information.
pub fn info(text: impl Display) {
    println!("  {text}");
}

/// A secondary line, indented under whatever came before it.
pub fn detail(text: impl Display) {
    println!("  {}", style(text).dim());
}

/// A labelled value, e.g. "Widget    http://127.0.0.1:3030".
pub fn field(label: &str, value: impl Display) {
    println!("  {:<10} {}", style(label).dim(), value);
}

/// Something worked.
pub fn ok(text: impl Display) {
    println!("  {} {}", style("✓").green().bold(), text);
}

/// Something is not right but the program carries on.
pub fn warn(text: impl Display) {
    println!("  {} {}", style("!").yellow().bold(), text);
}

/// Something failed.
pub fn error(text: impl Display) {
    eprintln!("  {} {}", style("✗").red().bold(), text);
}

/// Flattens an error and its causes into one readable line.
///
/// Without this the top-level message alone is often too vague to act on, and
/// the full multi-line report is too heavy for a line inside a wizard step.
pub fn describe(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();

    while let Some(cause) = source {
        let next = cause.to_string();
        // Skip causes that only repeat what has already been said.
        if !text.contains(&next) {
            text.push_str(": ");
            text.push_str(&next);
        }
        source = cause.source();
    }

    text
}

/// Prints an error together with its causes and, when there is one, a
/// suggestion for what to do about it.
pub fn report<E>(err: &E)
where
    E: std::error::Error + Explain,
{
    eprintln!();
    eprintln!("{} {}", style("Error:").red().bold(), err);

    let mut source = std::error::Error::source(err);
    while let Some(cause) = source {
        eprintln!("       {}", style(format!("caused by: {cause}")).dim());
        source = cause.source();
    }

    if let Some(hint) = err.hint() {
        eprintln!();
        eprintln!("{} {hint}", style("Try:").cyan().bold());
    }
    eprintln!();
}

const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// A spinner that runs until it is told how it ended.
///
/// Written to stderr so that piping stdout somewhere does not fill it with
/// animation frames. Falls back to a single static line when stderr is not a
/// terminal.
pub struct Spinner {
    message: String,
    stop: Arc<AtomicBool>,
    handle: Option<tokio::task::JoinHandle<()>>,
}

impl Spinner {
    pub fn start(message: impl Into<String>) -> Self {
        let message = message.into();
        let stop = Arc::new(AtomicBool::new(false));

        let term = Term::stderr();
        if !term.is_term() {
            eprintln!("  {message}");
            return Self {
                message,
                stop,
                handle: None,
            };
        }

        let handle = {
            let stop = Arc::clone(&stop);
            let message = message.clone();
            tokio::spawn(async move {
                let mut frame = 0usize;
                let mut err = std::io::stderr();
                while !stop.load(Ordering::Relaxed) {
                    let _ = write!(
                        err,
                        "\r  {} {}",
                        style(FRAMES[frame % FRAMES.len()]).cyan(),
                        message
                    );
                    let _ = err.flush();
                    frame = frame.wrapping_add(1);
                    tokio::time::sleep(Duration::from_millis(80)).await;
                }
            })
        };

        Self {
            message,
            stop,
            handle: Some(handle),
        }
    }

    fn clear(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            handle.abort();
            let width = self.message.chars().count() + 6;
            let mut err = std::io::stderr();
            let _ = write!(err, "\r{}\r", " ".repeat(width));
            let _ = err.flush();
        }
    }

    /// Stops the spinner and replaces it with a success line.
    pub fn succeed(mut self, text: impl Display) {
        self.clear();
        ok(text);
    }

    /// Stops the spinner and replaces it with a failure line.
    pub fn fail(mut self, text: impl Display) {
        self.clear();
        error(text);
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spinner_on_a_non_terminal_does_not_spawn_anything() {
        // Under `cargo test` stderr is captured, so this exercises the
        // fallback path that simply prints the message once.
        let spinner = Spinner::start("checking");
        spinner.succeed("done");
    }
}
