//! End-to-end checks of the binary that don't need any framework installed.

use std::process::{Command, Output};

fn kiln(args: &[&str], cwd: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null()) // never interactive
        .output()
        .unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn version_and_help() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(text(&kiln(&["--version"], tmp.path())).contains(env!("CARGO_PKG_VERSION")));
    let help = text(&kiln(&["new", "--help"], tmp.path()));
    for needle in ["--frontend", "nextjs", "laravel", "dotnet", "sqlserver", "none"] {
        assert!(help.contains(needle), "help missing {needle}");
    }
}

#[test]
fn dry_run_creates_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let out = kiln(&["new", "shop", "--frontend", "nextjs", "--database", "postgres", "--dry-run"], tmp.path());
    assert!(out.status.success(), "{}", text(&out));
    let s = text(&out);
    assert!(s.contains("create-next-app"));
    assert!(s.contains("write compose.yaml"));
    assert!(!tmp.path().join("shop").exists());
}

#[test]
fn non_interactive_without_selection_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let out = kiln(&["new", "shop"], tmp.path());
    assert!(!out.status.success());
    assert!(text(&out).contains("nothing to create"));
}

#[test]
fn invalid_name_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let out = kiln(&["new", "../escape", "--database", "mysql"], tmp.path());
    assert!(!out.status.success());
    assert!(text(&out).contains("must start with a letter"));
}

#[test]
fn database_only_project_end_to_end() {
    // Needs only git, which any dev machine running these tests has.
    let tmp = tempfile::tempdir().unwrap();
    let out = kiln(&["new", "data", "--database", "postgres"], tmp.path());
    assert!(out.status.success(), "{}", text(&out));
    let root = tmp.path().join("data");
    for f in ["compose.yaml", ".env.example", "README.md", "docs/README.md", ".gitignore", ".git"] {
        assert!(root.join(f).exists(), "missing {f}");
    }
    assert!(!root.join("frontend").exists() && !root.join("backend").exists());

    // Running it again must refuse and leave the project alone.
    let again = kiln(&["new", "data", "--database", "mysql"], tmp.path());
    assert!(!again.status.success());
    assert!(text(&again).contains("already exists"));
    assert!(std::fs::read_to_string(root.join("compose.yaml")).unwrap().contains("postgres"));
}
