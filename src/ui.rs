//! Progress display for plan execution.
//!
//! - `Spinners`: an interactive terminal; one live line per running step,
//!   child output goes to log files.
//! - `Plain`: not a terminal (CI, pipes); one line per step, same logs.
//! - `Verbose`: child output streams to the terminal as-is.

use std::time::Duration;

use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Spinners,
    Plain,
    Verbose,
}

pub struct Ui {
    mode: Mode,
    bars: MultiProgress,
    capture: bool,
    quiet: bool,
}

pub struct Task<'a> {
    ui: &'a Ui,
    bar: Option<ProgressBar>,
    label: String,
}

impl Ui {
    pub fn new(mode: Mode) -> Self {
        let target = if mode == Mode::Spinners {
            ProgressDrawTarget::stderr()
        } else {
            ProgressDrawTarget::hidden()
        };
        Ui {
            mode,
            bars: MultiProgress::with_draw_target(target),
            capture: mode != Mode::Verbose,
            quiet: false,
        }
    }

    /// A UI that prints nothing and writes no logs (tests).
    #[cfg(test)]
    pub fn silent() -> Self {
        Ui {
            mode: Mode::Plain,
            bars: MultiProgress::with_draw_target(ProgressDrawTarget::hidden()),
            capture: false,
            quiet: true,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether child output should go to log files rather than the terminal.
    pub fn captures_output(&self) -> bool {
        self.capture
    }

    /// Start a long-running step, shown with a spinner where possible.
    pub fn start(&self, lane: Option<&str>, description: &str) -> Task<'_> {
        let label = match lane {
            Some(lane) => format!("[{lane}] {description}"),
            None => description.to_string(),
        };
        let bar = match self.mode {
            Mode::Spinners => {
                let bar = self.bars.add(ProgressBar::new_spinner());
                bar.set_style(
                    ProgressStyle::with_template("{spinner:.cyan} {msg} {elapsed:.dim}")
                        .expect("valid template"),
                );
                bar.set_message(label.clone());
                bar.enable_steady_tick(Duration::from_millis(100));
                Some(bar)
            }
            Mode::Plain | Mode::Verbose => {
                self.line(&format!("==> {label}"));
                None
            }
        };
        Task {
            ui: self,
            bar,
            label,
        }
    }

    /// A step that completes instantly (file writes and edits).
    pub fn done(&self, description: &str) {
        if self.mode == Mode::Spinners {
            self.line(&format!("✓ {description}"));
        } else {
            self.line(&format!("==> {description}"));
        }
    }

    /// Print a line without corrupting the spinners.
    pub fn line(&self, text: &str) {
        if self.quiet {
            return;
        }
        match self.mode {
            Mode::Spinners => {
                let _ = self.bars.println(text);
            }
            Mode::Plain | Mode::Verbose => eprintln!("{text}"),
        }
    }
}

impl Task<'_> {
    pub fn ok(self) {
        if let Some(bar) = &self.bar {
            bar.set_style(
                ProgressStyle::with_template("✓ {msg} {elapsed:.dim}").expect("valid template"),
            );
            bar.finish();
        }
    }

    pub fn skipped(self) {
        if let Some(bar) = &self.bar {
            bar.set_style(
                ProgressStyle::with_template("- {msg} (skipped)").expect("valid template"),
            );
            bar.finish();
        }
    }

    /// Mark the step failed and show `details` (e.g. the log's last lines).
    pub fn fail(self, details: Option<&str>) {
        match &self.bar {
            Some(bar) => {
                bar.set_style(ProgressStyle::with_template("✗ {msg}").expect("valid template"));
                bar.finish();
            }
            None => self.ui.line(&format!("    failed: {}", self.label)),
        }
        if let Some(details) = details {
            self.ui.line(details);
        }
    }
}
