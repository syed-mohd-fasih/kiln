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
    /// Minimum `x.y[.z]` version, if the component needs one.
    pub min_version: Option<String>,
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
        Step::Edit {
            path: path.into(),
            edit,
        }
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
    /// Independent sequences (one per application) that run in parallel.
    pub lanes: Vec<Lane>,
    /// Steps that run in order once every lane has finished.
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    /// Short label shown next to its progress, e.g. "frontend".
    pub label: String,
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn new(root: PathBuf) -> Self {
        Plan {
            root,
            tools: Vec::new(),
            lanes: Vec::new(),
            steps: Vec::new(),
        }
    }

    /// Every step in execution order (lanes first, then the rest).
    pub fn all_steps(&self) -> impl Iterator<Item = &Step> {
        self.lanes.iter().flat_map(|l| &l.steps).chain(&self.steps)
    }

    /// Add a required tool. A tool needed by several components is listed
    /// once, with the strictest minimum version.
    pub fn require(
        &mut self,
        program: &'static str,
        needed_by: &'static str,
        min_version: Option<String>,
    ) {
        if let Some(existing) = self.tools.iter_mut().find(|t| t.program == program) {
            let stricter = match (&existing.min_version, &min_version) {
                (Some(a), Some(b)) => crate::version::parse(b) > crate::version::parse(a),
                (None, Some(_)) => true,
                _ => false,
            };
            if stricter {
                existing.min_version = min_version;
                existing.needed_by = needed_by;
            }
            return;
        }
        self.tools.push(ToolRequirement {
            program,
            needed_by,
            min_version,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_dedupes_and_keeps_strictest_minimum() {
        let mut p = Plan::new(PathBuf::new());
        p.require("node", "A", None);
        p.require("node", "B", Some("18".into()));
        p.require("node", "C", Some("20.9".into()));
        p.require("node", "D", Some("16".into()));
        assert_eq!(p.tools.len(), 1);
        assert_eq!(p.tools[0].min_version.as_deref(), Some("20.9"));
        assert_eq!(p.tools[0].needed_by, "C");
    }
}
