//! A plan is the full, inspectable description of what `kiln new` will do.
//!
//! Providers never touch the filesystem or spawn processes themselves: they
//! contribute steps to a plan, and the executor carries it out. This keeps
//! providers trivially testable, makes `--dry-run` free, and gives future
//! front-ends (a GUI, a config file) a single data structure to build.

use std::fmt;
use std::path::PathBuf;

use crate::edit::Edit;

/// An external program the plan needs, and which component needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRequirement {
    pub program: &'static str,
    pub needed_by: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Run an external program. `cwd` is relative to the project root.
    Run {
        description: String,
        program: &'static str,
        args: Vec<String>,
        cwd: PathBuf,
    },
    /// Write a new file. `path` is relative to the project root. Never
    /// overwrites: the executor fails if the file already exists.
    Write { path: PathBuf, contents: String },
    /// Change a file that an earlier step created (e.g. a framework's .env).
    /// The file must exist; the edit fails rather than half-applying.
    Edit { path: PathBuf, edit: Edit },
}

impl Step {
    pub fn run(description: impl Into<String>, program: &'static str, args: &[&str]) -> Self {
        Step::Run {
            description: description.into(),
            program,
            args: args.iter().map(|a| a.to_string()).collect(),
            cwd: PathBuf::new(),
        }
    }

    /// Run in `dir` (relative to the project root) instead of the root.
    pub fn in_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        if let Step::Run { cwd, .. } = &mut self {
            *cwd = dir.into();
        }
        self
    }

    pub fn edit(path: impl Into<PathBuf>, edit: Edit) -> Self {
        Step::Edit { path: path.into(), edit }
    }

    pub fn write(path: impl Into<PathBuf>, contents: impl Into<String>) -> Self {
        Step::Write {
            path: path.into(),
            contents: contents.into(),
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::Run {
                description,
                program,
                args,
                ..
            } => write!(f, "{description}: {program} {}", args.join(" ")),
            Step::Write { path, .. } => write!(f, "write {}", path.display()),
            Step::Edit { path, edit } => write!(f, "edit {}: {edit}", path.display()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Plan {
    /// The directory that will be created. Must not exist yet.
    pub root: PathBuf,
    pub tools: Vec<ToolRequirement>,
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn require(&mut self, program: &'static str, needed_by: &'static str) {
        let req = ToolRequirement { program, needed_by };
        if !self.tools.contains(&req) {
            self.tools.push(req);
        }
    }
}
