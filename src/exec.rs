//! Carries out a [`Plan`]: preflight checks, step execution and rollback.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};

use crate::edit::Edit;
use crate::plan::{Plan, Step};

/// Set by the Ctrl-C handler. Checked between steps; the running child
/// receives the signal itself and exits, which fails its step.
pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Finding and running external programs. Abstracted so tests don't need the
/// real toolchains installed.
pub trait Runner {
    fn locate(&self, program: &str) -> Option<PathBuf>;
    fn run(&mut self, program: &Path, args: &[String], cwd: &Path) -> Result<()>;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn locate(&self, program: &str) -> Option<PathBuf> {
        // `which` also resolves Windows shims like npx.cmd.
        which::which(program).ok()
    }

    fn run(&mut self, program: &Path, args: &[String], cwd: &Path) -> Result<()> {
        let status = Command::new(program)
            .args(args)
            .current_dir(cwd)
            // No stdin: a tool that unexpectedly prompts fails instead of hanging.
            .stdin(Stdio::null())
            .status()
            .with_context(|| format!("could not start {}", program.display()))?;
        if !status.success() {
            bail!("exited with {status}");
        }
        Ok(())
    }
}

/// Checks that can fail before anything is touched on disk.
pub fn preflight(plan: &Plan, runner: &dyn Runner) -> Result<()> {
    let missing: Vec<String> = plan
        .tools
        .iter()
        .filter(|t| runner.locate(t.program).is_none())
        .map(|t| format!("  - `{}` (needed by {})", t.program, t.needed_by))
        .collect();
    if !missing.is_empty() {
        bail!("required tools not found on PATH:\n{}", missing.join("\n"));
    }

    let parent = plan.root.parent().unwrap_or(Path::new("."));
    let parent = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
    if !parent.is_dir() {
        bail!("parent directory {} does not exist", parent.display());
    }
    if plan.root.symlink_metadata().is_ok() {
        bail!("{} already exists; choose another name or location", plan.root.display());
    }
    Ok(())
}

pub struct Options {
    pub keep_on_failure: bool,
}

/// Run the plan. On failure the project root (which this call created, so
/// cannot contain pre-existing user data) is removed unless asked otherwise.
pub fn execute(plan: &Plan, runner: &mut dyn Runner, opts: &Options) -> Result<()> {
    preflight(plan, runner)?;

    // `create_dir` (not `create_dir_all`) fails if the path appeared since
    // preflight, so we only ever clean up a directory we created ourselves.
    fs::create_dir(&plan.root)
        .with_context(|| format!("could not create {}", plan.root.display()))?;

    let Err(err) = run_steps(plan, runner) else {
        return Ok(());
    };
    let root = plan.root.display();
    let cleanup = if opts.keep_on_failure {
        format!("the incomplete project was kept at {root}")
    } else {
        match fs::remove_dir_all(&plan.root) {
            Ok(()) => format!("the incomplete project {root} was removed"),
            Err(e) => format!("could not remove the incomplete project {root} ({e}); delete it manually"),
        }
    };
    Err(anyhow!("{err:#}\n       {cleanup}"))
}

fn run_steps(plan: &Plan, runner: &mut dyn Runner) -> Result<()> {
    let total = plan.steps.len();
    for (i, step) in plan.steps.iter().enumerate() {
        if INTERRUPTED.load(Ordering::SeqCst) {
            bail!("interrupted");
        }
        match step {
            Step::Run { description, program, args, cwd } => {
                println!("==> [{}/{total}] {description}", i + 1);
                let path = runner
                    .locate(program)
                    .ok_or_else(|| anyhow!("`{program}` not found on PATH"))?;
                runner
                    .run(&path, args, &plan.root.join(cwd))
                    .with_context(|| format!("step failed: {description} (`{program} {}`)", args.join(" ")))?;
                if INTERRUPTED.load(Ordering::SeqCst) {
                    bail!("interrupted during: {description}");
                }
            }
            Step::Edit { path, edit } => {
                println!("==> [{}/{total}] Edit {}", i + 1, path.display());
                edit_existing(&plan.root.join(path), edit)
                    .with_context(|| format!("step failed: edit {} ({edit})", path.display()))?;
            }
            Step::Write { path, contents } => {
                println!("==> [{}/{total}] Write {}", i + 1, path.display());
                write_new(&plan.root.join(path), contents)
                    .with_context(|| format!("step failed: write {}", path.display()))?;
            }
        }
    }
    Ok(())
}

fn edit_existing(path: &Path, edit: &Edit) -> Result<()> {
    let input = fs::read_to_string(path)
        .with_context(|| format!("expected {} to exist", path.display()))?;
    fs::write(path, edit.apply(&input)?)?;
    Ok(())
}

/// Write a file, creating parent dirs, refusing to overwrite.
fn write_new(path: &Path, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("{} already exists or cannot be created", path.display()))?;
    file.write_all(contents.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::ToolRequirement;

    /// Pretends every listed program exists; records calls; can fail one.
    #[derive(Default)]
    struct FakeRunner {
        installed: Vec<&'static str>,
        fail_on: Option<&'static str>,
        calls: Vec<(String, Vec<String>, PathBuf)>,
    }

    impl Runner for FakeRunner {
        fn locate(&self, program: &str) -> Option<PathBuf> {
            self.installed.contains(&program).then(|| PathBuf::from("/fake/bin").join(program))
        }

        fn run(&mut self, program: &Path, args: &[String], cwd: &Path) -> Result<()> {
            let name = program.file_name().unwrap().to_string_lossy().into_owned();
            self.calls.push((name.clone(), args.to_vec(), cwd.to_path_buf()));
            // Simulate the tool creating its output directory.
            if let Some(dir) = args.iter().find(|a| *a == "frontend" || *a == "backend") {
                fs::create_dir_all(cwd.join(dir))?;
                fs::write(cwd.join(dir).join("app.txt"), "generated")?;
            }
            if self.fail_on == Some(name.as_str()) {
                bail!("exited with exit status: 1");
            }
            Ok(())
        }
    }

    fn plan(root: PathBuf) -> Plan {
        Plan {
            root,
            tools: vec![
                ToolRequirement { program: "npx", needed_by: "Next.js" },
                ToolRequirement { program: "git", needed_by: "Git initialization" },
            ],
            steps: vec![
                Step::run("Create app", "npx", &["create", "frontend"]),
                Step::write("README.md", "# hi\n"),
                Step::write("docs/README.md", "docs\n"),
                Step::run("Init git", "git", &["init"]),
            ],
        }
    }

    const KEEP: Options = Options { keep_on_failure: true };
    const CLEAN: Options = Options { keep_on_failure: false };

    #[test]
    fn runs_all_steps_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        execute(&plan(root.clone()), &mut runner, &CLEAN).unwrap();

        let names: Vec<_> = runner.calls.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(names, ["npx", "git"]);
        assert!(runner.calls.iter().all(|c| c.2 == root), "commands run in project root");
        assert_eq!(fs::read_to_string(root.join("README.md")).unwrap(), "# hi\n");
        assert!(root.join("docs/README.md").is_file());
        assert!(root.join("frontend/app.txt").is_file());
    }

    #[test]
    fn missing_tools_are_reported_before_touching_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut runner = FakeRunner { installed: vec!["git"], ..Default::default() };
        let err = execute(&plan(root.clone()), &mut runner, &CLEAN).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("`npx` (needed by Next.js)"), "{msg}");
        assert!(!root.exists());
        assert!(runner.calls.is_empty());
    }

    #[test]
    fn existing_destination_is_never_touched() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("precious.txt"), "keep me").unwrap();
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };

        let err = execute(&plan(root.clone()), &mut runner, &CLEAN).unwrap_err();
        assert!(err.to_string().contains("already exists"));
        assert_eq!(fs::read_to_string(root.join("precious.txt")).unwrap(), "keep me");
        assert!(runner.calls.is_empty());
    }

    #[test]
    fn existing_file_at_destination_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        fs::write(&root, "a file").unwrap();
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        assert!(execute(&plan(root.clone()), &mut runner, &CLEAN).is_err());
        assert_eq!(fs::read_to_string(&root).unwrap(), "a file");
    }

    #[test]
    fn failure_rolls_back_and_skips_later_steps() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut runner = FakeRunner {
            installed: vec!["npx", "git"],
            fail_on: Some("npx"),
            ..Default::default()
        };
        let err = execute(&plan(root.clone()), &mut runner, &CLEAN).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("step failed: Create app"), "{msg}");
        assert!(msg.contains("was removed"), "{msg}");
        assert!(!root.exists());
        assert_eq!(runner.calls.len(), 1, "git must not run after a failure");
        // The parent and its other contents are untouched.
        assert!(tmp.path().is_dir());
    }

    #[test]
    fn failure_during_git_init_also_rolls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut runner = FakeRunner {
            installed: vec!["npx", "git"],
            fail_on: Some("git"),
            ..Default::default()
        };
        assert!(execute(&plan(root.clone()), &mut runner, &CLEAN).is_err());
        assert!(!root.exists());
    }

    #[test]
    fn keep_on_failure_preserves_partial_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut runner = FakeRunner {
            installed: vec!["npx", "git"],
            fail_on: Some("git"),
            ..Default::default()
        };
        let err = execute(&plan(root.clone()), &mut runner, &KEEP).unwrap_err();
        assert!(format!("{err:#}").contains("was kept at"));
        assert!(root.join("README.md").is_file());
    }

    #[test]
    fn write_refuses_to_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps.insert(2, Step::write("README.md", "clobber"));
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        let err = execute(&p, &mut runner, &CLEAN).unwrap_err();
        assert!(format!("{err:#}").contains("write README.md"));
        assert!(!root.exists());
    }

    #[test]
    fn edits_apply_to_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps.insert(2, Step::edit("README.md", Edit::Append("more\n".into())));
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        execute(&p, &mut runner, &CLEAN).unwrap();
        assert_eq!(fs::read_to_string(root.join("README.md")).unwrap(), "# hi\nmore\n");
    }

    #[test]
    fn edit_of_missing_file_fails_and_rolls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps.insert(1, Step::edit("frontend/missing.json", Edit::Append("x".into())));
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        let err = execute(&p, &mut runner, &CLEAN).unwrap_err();
        assert!(format!("{err:#}").contains("edit frontend/missing.json"), "{err:#}");
        assert!(!root.exists());
    }

    #[test]
    fn run_steps_use_their_working_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps.insert(1, Step::run("Artisan", "npx", &["noop"]).in_dir("frontend"));
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        execute(&p, &mut runner, &CLEAN).unwrap();
        assert_eq!(runner.calls[1].2, root.join("frontend"));
    }

    #[test]
    fn missing_parent_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("nope").join("shop");
        let mut runner = FakeRunner { installed: vec!["npx", "git"], ..Default::default() };
        let err = execute(&plan(root), &mut runner, &CLEAN).unwrap_err();
        assert!(err.to_string().contains("does not exist"));
    }
}
