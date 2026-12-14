//! Carries out a [`Plan`]: preflight checks, step execution and rollback.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};

use crate::edit::Edit;
use crate::plan::{Lane, Plan, Step, ToolRequirement};
use crate::ui::{Mode, Ui};
use crate::version;

/// Set by the Ctrl-C handler. Checked between steps; running children
/// receive the signal themselves and exit, which fails their step.
pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Finding and running external programs. Abstracted so tests don't need the
/// real toolchains installed. `Sync` because lanes run on several threads.
pub trait Runner: Sync {
    fn locate(&self, program: &str) -> Option<PathBuf>;
    /// Output of `<program> --version`.
    fn version(&self, program: &Path) -> Result<String>;
    /// Run to completion. Output goes to `log` if given, else the terminal.
    fn run(&self, program: &Path, args: &[String], cwd: &Path, log: Option<&Path>) -> Result<()>;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn locate(&self, program: &str) -> Option<PathBuf> {
        // `which` also resolves Windows shims like npx.cmd.
        which::which(program).ok()
    }

    fn version(&self, program: &Path) -> Result<String> {
        let out = Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("could not run {} --version", program.display()))?;
        Ok(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }

    fn run(&self, program: &Path, args: &[String], cwd: &Path, log: Option<&Path>) -> Result<()> {
        let mut command = Command::new(program);
        // No stdin: a tool that unexpectedly prompts fails instead of hanging.
        command.args(args).current_dir(cwd).stdin(Stdio::null());
        if let Some(log) = log {
            let file = File::create(log)
                .with_context(|| format!("could not create log {}", log.display()))?;
            command.stdout(file.try_clone()?).stderr(file);
        }
        let status = command
            .status()
            .with_context(|| format!("could not start {}", program.display()))?;
        if !status.success() {
            bail!("exited with {status}");
        }
        Ok(())
    }
}

/// Checks that can fail before anything is touched on disk.
#[derive(Debug, PartialEq, Eq)]
pub enum ToolStatus {
    /// Found; the version is reported when one was required.
    Ok(Option<(u64, u64, u64)>),
    Missing,
    TooOld((u64, u64, u64)),
    UnknownVersion,
}

/// Look up every required tool and compare versions.
pub fn check_tools<'p>(
    plan: &'p Plan,
    runner: &dyn Runner,
) -> Vec<(&'p ToolRequirement, ToolStatus)> {
    plan.tools
        .iter()
        .map(|tool| {
            let status = match runner.locate(tool.program) {
                None => ToolStatus::Missing,
                Some(path) => match &tool.min_version {
                    None => ToolStatus::Ok(None),
                    Some(min) => match runner
                        .version(&path)
                        .ok()
                        .as_deref()
                        .and_then(version::parse)
                    {
                        None => ToolStatus::UnknownVersion,
                        Some(v) if Some(v) >= version::parse(min) => ToolStatus::Ok(Some(v)),
                        Some(v) => ToolStatus::TooOld(v),
                    },
                },
            };
            (tool, status)
        })
        .collect()
}

/// Checks that can fail before anything is touched on disk.
pub fn preflight(plan: &Plan, runner: &dyn Runner) -> Result<()> {
    let problems: Vec<String> = check_tools(plan, runner)
        .into_iter()
        .filter_map(|(tool, status)| {
            let min = tool.min_version.as_deref().unwrap_or("");
            match status {
                ToolStatus::Ok(_) => None,
                ToolStatus::Missing => Some(format!(
                    "  - `{}` not found on PATH (needed by {})",
                    tool.program, tool.needed_by
                )),
                ToolStatus::TooOld((a, b, c)) => Some(format!(
                    "  - `{}` {a}.{b}.{c} is too old; {} needs {min} or newer",
                    tool.program, tool.needed_by
                )),
                ToolStatus::UnknownVersion => Some(format!(
                    "  - could not tell which version of `{}` is installed; {} needs {min} or newer",
                    tool.program, tool.needed_by
                )),
            }
        })
        .collect();
    if !problems.is_empty() {
        bail!("missing or outdated tools:\n{}", problems.join("\n"));
    }

    let parent = plan.root.parent().unwrap_or(Path::new("."));
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if !parent.is_dir() {
        bail!("parent directory {} does not exist", parent.display());
    }
    if plan.root.symlink_metadata().is_ok() {
        bail!(
            "{} already exists; choose another name or location",
            plan.root.display()
        );
    }
    Ok(())
}

pub struct Options {
    pub keep_on_failure: bool,
}

/// Where child output is written while it is not shown live.
struct Logs {
    dir: Option<PathBuf>,
}

impl Logs {
    fn new(capture: bool) -> Result<Self> {
        if !capture {
            return Ok(Logs { dir: None });
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!("kiln-logs-{}-{nanos}", std::process::id()));
        fs::create_dir(&dir).with_context(|| format!("could not create {}", dir.display()))?;
        Ok(Logs { dir: Some(dir) })
    }

    fn path(&self, index: usize, lane: Option<&str>) -> Option<PathBuf> {
        let name = format!("{index:02}-{}.log", lane.unwrap_or("project"));
        self.dir.as_ref().map(|d| d.join(name))
    }

    fn remove(&self) {
        if let Some(dir) = &self.dir {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Last lines of a log, indented, for showing under a failed step.
fn log_tail(path: &Path, lines: usize) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let all: Vec<&str> = text.lines().collect();
    let tail = &all[all.len().saturating_sub(lines)..];
    let mut out: String = tail.iter().map(|l| format!("    | {l}\n")).collect();
    out.push_str(&format!("    full log: {}", path.display()));
    Some(out)
}

/// Run the plan. On failure the project root (which this call created, so
/// cannot contain pre-existing user data) is removed unless asked otherwise.
pub fn execute(plan: &Plan, runner: &dyn Runner, ui: &Ui, opts: &Options) -> Result<()> {
    preflight(plan, runner)?;

    // `create_dir` (not `create_dir_all`) fails if the path appeared since
    // preflight, so we only ever clean up a directory we created ourselves.
    fs::create_dir(&plan.root)
        .with_context(|| format!("could not create {}", plan.root.display()))?;

    let logs = Logs::new(ui.captures_output())?;
    let result =
        run_lanes(plan, runner, ui, &logs).and_then(|()| run_steps(plan, runner, ui, &logs));
    let Err(err) = result else {
        logs.remove();
        return Ok(());
    };
    let root = plan.root.display();
    let cleanup = if opts.keep_on_failure {
        format!("the incomplete project was kept at {root}")
    } else {
        match fs::remove_dir_all(&plan.root) {
            Ok(()) => format!("the incomplete project {root} was removed"),
            Err(e) => {
                format!("could not remove the incomplete project {root} ({e}); delete it manually")
            }
        }
    };
    Err(anyhow!("{err:#}\n       {cleanup}"))
}

/// Run each lane on its own thread (one after another in verbose mode, so
/// streamed output doesn't interleave). After one lane fails, the others
/// finish their current command but start nothing new.
fn run_lanes(plan: &Plan, runner: &dyn Runner, ui: &Ui, logs: &Logs) -> Result<()> {
    let failed = AtomicBool::new(false);
    let run_lane = |lane_index: usize, lane: &Lane| -> Result<()> {
        for (i, step) in lane.steps.iter().enumerate() {
            if failed.load(Ordering::SeqCst) || INTERRUPTED.load(Ordering::SeqCst) {
                return Ok(());
            }
            let log = logs.path(lane_index * 10 + i, Some(&lane.label));
            if let Err(e) = run_step(plan, step, runner, ui, Some(&lane.label), log.as_deref()) {
                failed.store(true, Ordering::SeqCst);
                return Err(e);
            }
        }
        Ok(())
    };

    let results: Vec<Result<()>> = if ui.mode() == Mode::Verbose {
        plan.lanes
            .iter()
            .enumerate()
            .map(|(i, lane)| run_lane(i, lane))
            .collect()
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = plan
                .lanes
                .iter()
                .enumerate()
                .map(|(i, lane)| scope.spawn(move || run_lane(i, lane)))
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("a lane panicked"))))
                .collect()
        })
    };
    if INTERRUPTED.load(Ordering::SeqCst) {
        bail!("interrupted");
    }
    results.into_iter().collect()
}

fn run_steps(plan: &Plan, runner: &dyn Runner, ui: &Ui, logs: &Logs) -> Result<()> {
    let first = plan.lanes.iter().map(|l| l.steps.len()).sum::<usize>() + 100;
    for (i, step) in plan.steps.iter().enumerate() {
        if INTERRUPTED.load(Ordering::SeqCst) {
            bail!("interrupted");
        }
        run_step(
            plan,
            step,
            runner,
            ui,
            None,
            logs.path(first + i, None).as_deref(),
        )?;
    }
    Ok(())
}

fn run_step(
    plan: &Plan,
    step: &Step,
    runner: &dyn Runner,
    ui: &Ui,
    lane: Option<&str>,
    log: Option<&Path>,
) -> Result<()> {
    match step {
        Step::Run {
            description,
            program,
            args,
            cwd,
        } => {
            let task = ui.start(lane, description);
            let result = runner
                .locate(program)
                .ok_or_else(|| anyhow!("`{program}` not found on PATH"))
                .and_then(|path| runner.run(&path, args, &plan.root.join(cwd), log));
            match result {
                Ok(()) if INTERRUPTED.load(Ordering::SeqCst) => {
                    task.skipped();
                    bail!("interrupted during: {description}")
                }
                Ok(()) => {
                    task.ok();
                    Ok(())
                }
                Err(e) => {
                    task.fail(log.and_then(|l| log_tail(l, 15)).as_deref());
                    Err(e.context(format!(
                        "step failed: {description} (`{program} {}`)",
                        args.join(" ")
                    )))
                }
            }
        }
        Step::Edit { path, edit } => {
            edit_existing(&plan.root.join(path), edit)
                .with_context(|| format!("step failed: edit {} ({edit})", path.display()))?;
            ui.done(&format!("Edit {}", path.display()));
            Ok(())
        }
        Step::Write { path, contents } => {
            write_new(&plan.root.join(path), contents)
                .with_context(|| format!("step failed: write {}", path.display()))?;
            ui.done(&format!("Write {}", path.display()));
            Ok(())
        }
    }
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

    /// Pretends every listed program exists; records calls; can fail one.
    #[derive(Default)]
    struct FakeRunner {
        installed: Vec<&'static str>,
        versions: Vec<(&'static str, &'static str)>,
        fail_on: Option<&'static str>,
        calls: std::sync::Mutex<Vec<(String, Vec<String>, PathBuf)>>,
    }

    impl FakeRunner {
        fn calls(&self) -> Vec<(String, Vec<String>, PathBuf)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Runner for FakeRunner {
        fn locate(&self, program: &str) -> Option<PathBuf> {
            self.installed
                .contains(&program)
                .then(|| PathBuf::from("/fake/bin").join(program))
        }

        fn version(&self, program: &Path) -> Result<String> {
            let name = program.file_name().unwrap().to_string_lossy();
            self.versions
                .iter()
                .find(|(p, _)| *p == name)
                .map(|(_, v)| v.to_string())
                .ok_or_else(|| anyhow!("no version"))
        }

        fn run(
            &self,
            program: &Path,
            args: &[String],
            cwd: &Path,
            log: Option<&Path>,
        ) -> Result<()> {
            let name = program.file_name().unwrap().to_string_lossy().into_owned();
            self.calls
                .lock()
                .unwrap()
                .push((name.clone(), args.to_vec(), cwd.to_path_buf()));
            if let Some(log) = log {
                fs::write(log, format!("output of {name}\nlast line from {name}\n"))?;
            }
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
            lanes: vec![],
            tools: vec![
                ToolRequirement {
                    program: "npx",
                    needed_by: "Next.js",
                    min_version: None,
                },
                ToolRequirement {
                    program: "git",
                    needed_by: "Git initialization",
                    min_version: None,
                },
            ],
            steps: vec![
                Step::run("Create app", "npx", &["create", "frontend"]),
                Step::write("README.md", "# hi\n"),
                Step::write("docs/README.md", "docs\n"),
                Step::run("Init git", "git", &["init"]),
            ],
        }
    }

    const KEEP: Options = Options {
        keep_on_failure: true,
    };
    const CLEAN: Options = Options {
        keep_on_failure: false,
    };

    #[test]
    fn runs_all_steps_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        execute(&plan(root.clone()), &runner, &Ui::silent(), &CLEAN).unwrap();

        let calls = runner.calls();
        let names: Vec<_> = calls.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(names, ["npx", "git"]);
        assert!(
            runner.calls().iter().all(|c| c.2 == root),
            "commands run in project root"
        );
        assert_eq!(
            fs::read_to_string(root.join("README.md")).unwrap(),
            "# hi\n"
        );
        assert!(root.join("docs/README.md").is_file());
        assert!(root.join("frontend/app.txt").is_file());
    }

    #[test]
    fn missing_tools_are_reported_before_touching_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["git"],
            ..Default::default()
        };
        let err = execute(&plan(root.clone()), &runner, &Ui::silent(), &CLEAN).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("`npx` not found on PATH (needed by Next.js)"),
            "{msg}"
        );
        assert!(!root.exists());
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn outdated_tools_are_reported_before_touching_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.require("node", "Next.js", Some("20.9".into()));
        p.require("php", "Laravel", Some("8.3".into()));
        p.require("dotnet", "ASP.NET Core", Some("10.0".into()));
        let runner = FakeRunner {
            installed: vec!["npx", "git", "node", "php", "dotnet"],
            versions: vec![
                ("node", "v18.19.0"),
                ("php", "PHP 8.3.0 (cli)"),
                ("dotnet", "garbage"),
            ],
            ..Default::default()
        };
        let msg = format!(
            "{:#}",
            execute(&p, &runner, &Ui::silent(), &CLEAN).unwrap_err()
        );
        assert!(
            msg.contains("`node` 18.19.0 is too old; Next.js needs 20.9 or newer"),
            "{msg}"
        );
        assert!(!msg.contains("`php`"), "8.3.0 satisfies 8.3: {msg}");
        assert!(
            msg.contains("could not tell which version of `dotnet`"),
            "{msg}"
        );
        assert!(!root.exists());
    }

    #[test]
    fn existing_destination_is_never_touched() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("precious.txt"), "keep me").unwrap();
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };

        let err = execute(&plan(root.clone()), &runner, &Ui::silent(), &CLEAN).unwrap_err();
        assert!(err.to_string().contains("already exists"));
        assert_eq!(
            fs::read_to_string(root.join("precious.txt")).unwrap(),
            "keep me"
        );
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn existing_file_at_destination_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        fs::write(&root, "a file").unwrap();
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        assert!(execute(&plan(root.clone()), &runner, &Ui::silent(), &CLEAN).is_err());
        assert_eq!(fs::read_to_string(&root).unwrap(), "a file");
    }

    #[test]
    fn failure_rolls_back_and_skips_later_steps() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            fail_on: Some("npx"),
            ..Default::default()
        };
        let err = execute(&plan(root.clone()), &runner, &Ui::silent(), &CLEAN).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("step failed: Create app"), "{msg}");
        assert!(msg.contains("was removed"), "{msg}");
        assert!(!root.exists());
        assert_eq!(runner.calls().len(), 1, "git must not run after a failure");
        // The parent and its other contents are untouched.
        assert!(tmp.path().is_dir());
    }

    #[test]
    fn failure_during_git_init_also_rolls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            fail_on: Some("git"),
            ..Default::default()
        };
        assert!(execute(&plan(root.clone()), &runner, &Ui::silent(), &CLEAN).is_err());
        assert!(!root.exists());
    }

    #[test]
    fn keep_on_failure_preserves_partial_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            fail_on: Some("git"),
            ..Default::default()
        };
        let err = execute(&plan(root.clone()), &runner, &Ui::silent(), &KEEP).unwrap_err();
        assert!(format!("{err:#}").contains("was kept at"));
        assert!(root.join("README.md").is_file());
    }

    #[test]
    fn write_refuses_to_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps.insert(2, Step::write("README.md", "clobber"));
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        let err = execute(&p, &runner, &Ui::silent(), &CLEAN).unwrap_err();
        assert!(format!("{err:#}").contains("write README.md"));
        assert!(!root.exists());
    }

    #[test]
    fn edits_apply_to_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps
            .insert(2, Step::edit("README.md", Edit::Append("more\n".into())));
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        execute(&p, &runner, &Ui::silent(), &CLEAN).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("README.md")).unwrap(),
            "# hi\nmore\n"
        );
    }

    #[test]
    fn edit_of_missing_file_fails_and_rolls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps.insert(
            1,
            Step::edit("frontend/missing.json", Edit::Append("x".into())),
        );
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        let err = execute(&p, &runner, &Ui::silent(), &CLEAN).unwrap_err();
        assert!(
            format!("{err:#}").contains("edit frontend/missing.json"),
            "{err:#}"
        );
        assert!(!root.exists());
    }

    #[test]
    fn run_steps_use_their_working_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let mut p = plan(root.clone());
        p.steps
            .insert(1, Step::run("Artisan", "npx", &["noop"]).in_dir("frontend"));
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        execute(&p, &runner, &Ui::silent(), &CLEAN).unwrap();
        assert_eq!(runner.calls()[1].2, root.join("frontend"));
    }

    fn lanes_plan(root: PathBuf) -> Plan {
        let mut p = plan(root);
        p.steps.remove(0);
        p.lanes = vec![
            Lane {
                label: "frontend".into(),
                steps: vec![Step::run("Create frontend", "npx", &["create", "frontend"])],
            },
            Lane {
                label: "backend".into(),
                steps: vec![
                    Step::run("Create backend", "composer", &["create", "backend"]),
                    Step::run("Configure backend", "php", &["artisan"]),
                ],
            },
        ];
        p.tools.push(ToolRequirement {
            program: "composer",
            needed_by: "Laravel",
            min_version: None,
        });
        p.tools.push(ToolRequirement {
            program: "php",
            needed_by: "Laravel",
            min_version: None,
        });
        p
    }

    #[test]
    fn lanes_all_run_before_the_remaining_steps() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git", "composer", "php"],
            ..Default::default()
        };
        execute(&lanes_plan(root.clone()), &runner, &Ui::silent(), &CLEAN).unwrap();
        let names: Vec<_> = runner.calls().into_iter().map(|c| c.0).collect();
        assert_eq!(names.len(), 4);
        assert_eq!(names.last().unwrap(), "git", "git runs after every lane");
        let composer = names.iter().position(|n| n == "composer").unwrap();
        let php = names.iter().position(|n| n == "php").unwrap();
        assert!(composer < php, "steps within a lane keep their order");
        assert!(root.join("frontend/app.txt").is_file() && root.join("backend/app.txt").is_file());
    }

    #[test]
    fn failing_lane_stops_its_sibling_and_rolls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git", "composer", "php"],
            fail_on: Some("composer"),
            ..Default::default()
        };
        let err = execute(&lanes_plan(root.clone()), &runner, &Ui::silent(), &CLEAN).unwrap_err();
        assert!(
            format!("{err:#}").contains("step failed: Create backend"),
            "{err:#}"
        );
        let names: Vec<_> = runner.calls().into_iter().map(|c| c.0).collect();
        assert!(
            !names.contains(&"php".to_string()),
            "later steps of the failed lane never start"
        );
        assert!(!names.contains(&"git".to_string()));
        assert!(!root.exists());
    }

    #[test]
    fn log_tail_shows_last_lines_and_path() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("x.log");
        fs::write(
            &log,
            (1..=20).map(|i| format!("line {i}\n")).collect::<String>(),
        )
        .unwrap();
        let tail = log_tail(&log, 3).unwrap();
        assert!(
            tail.starts_with("    | line 18\n    | line 19\n    | line 20\n"),
            "{tail}"
        );
        assert!(tail.ends_with(&format!("full log: {}", log.display())));
    }

    #[test]
    fn missing_parent_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("nope").join("shop");
        let runner = FakeRunner {
            installed: vec!["npx", "git"],
            ..Default::default()
        };
        let err = execute(&plan(root), &runner, &Ui::silent(), &CLEAN).unwrap_err();
        assert!(err.to_string().contains("does not exist"));
    }
}
