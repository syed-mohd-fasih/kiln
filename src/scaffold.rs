//! Builds the plan for `kiln new` and generates Kiln's own files (README,
//! docs, .gitignore, compose.yaml, .env.example).

use std::fmt::Write as _;
use std::path::Path;

use crate::config::ProjectConfig;
use crate::plan::{Lane, Plan, Step};
use crate::providers::database;
use crate::providers::{AppProvider, Wire};

pub const FRONTEND_DIR: &str = "frontend";
pub const BACKEND_DIR: &str = "backend";

pub fn build_plan(config: &ProjectConfig, parent: &Path) -> Plan {
    let mut plan = Plan::new(parent.join(config.name.as_str()));

    let apps = apps(config);
    for (dir, app) in &apps {
        for tool in app.required_tools() {
            plan.require(tool.program, app.name(), tool.min_version);
        }
        plan.lanes.push(Lane {
            label: dir.to_string(),
            steps: app.init_steps(dir, &config.name),
        });
    }
    plan.require("git", "Git initialization", None);

    for wire in wiring(config) {
        plan.steps.extend(wire.steps);
    }

    if let Some(db) = config.database {
        let db = db.spec();
        plan.steps.push(Step::write(
            "compose.yaml",
            database::compose_file(db, &config.name),
        ));
        plan.steps
            .push(Step::write(".env.example", db.env_example(&config.name)));
    }

    plan.steps.push(Step::write("README.md", readme(config)));
    plan.steps
        .push(Step::write("docs/README.md", docs_readme(config)));
    plan.steps.push(Step::write(".gitignore", gitignore()));

    // Last, so a repository only appears once everything else succeeded.
    plan.steps.push(Step::run(
        "Initialize Git repository",
        "git",
        &["init", "--quiet"],
    ));
    plan
}

fn apps(config: &ProjectConfig) -> Vec<(&'static str, &dyn AppProvider)> {
    let mut apps = Vec::new();
    if let Some(f) = config.frontend_provider() {
        apps.push((FRONTEND_DIR, f));
    }
    if let Some(b) = config.backend_provider() {
        apps.push((BACKEND_DIR, b));
    }
    apps
}

/// How the selected components are connected to each other. Each provider
/// configures its own side; this only decides which pairs to connect.
pub fn wiring(config: &ProjectConfig) -> Vec<Wire> {
    let mut wires = Vec::new();
    let frontend = config.frontend_provider();
    let backend = config.backend_provider();

    if let (Some(fe), Some(be)) = (frontend, backend)
        && let Some(origin) = fe.dev_origin()
        && let Some((api_url, wire)) = be.serve_api(BACKEND_DIR, origin)
    {
        wires.push(wire);
        wires.extend(fe.use_api(FRONTEND_DIR, &api_url));
    }
    if let (Some(be), Some(db)) = (backend, config.database) {
        wires.extend(be.connect_database(BACKEND_DIR, &db.connection(&config.name)));
    }
    wires
}

pub fn readme(config: &ProjectConfig) -> String {
    let db = config.database.map(|d| d.spec());
    let mut s = String::new();
    let name = &config.name;

    let _ = writeln!(s, "# {name}\n");
    let _ = writeln!(s, "<!-- Describe the project here. -->\n");

    s.push_str("## Stack\n\n");
    s.push_str("| Component | Technology |\n|---|---|\n");
    let label = |p: Option<&dyn AppProvider>| p.map_or("None", |p| p.name());
    let _ = writeln!(s, "| Frontend | {} |", label(config.frontend_provider()));
    let _ = writeln!(s, "| Backend | {} |", label(config.backend_provider()));
    let _ = writeln!(s, "| Database | {} |\n", db.map_or("None", |d| d.name()));

    s.push_str("## Layout\n\n```text\n");
    let _ = writeln!(s, "{name}/");
    if config.frontend.is_some() {
        let _ = writeln!(s, "├── {FRONTEND_DIR}/        frontend application");
    }
    if config.backend.is_some() {
        let _ = writeln!(s, "├── {BACKEND_DIR}/         backend application");
    }
    s.push_str("├── docs/            project documentation\n");
    if db.is_some() {
        s.push_str("├── compose.yaml     database service\n");
        s.push_str("├── .env.example     database settings template\n");
    }
    s.push_str("└── README.md\n```\n\n");

    s.push_str("## Getting started\n\n");
    if let Some(db) = db {
        s.push_str("### Database\n\nRequires Docker. Create your local settings and start the database:\n\n");
        s.push_str("```sh\ncp .env.example .env\ndocker compose up -d\n```\n\n");
        s.push_str("Edit `.env` before the first start; it is ignored by Git. ");
        s.push_str(db.connection_notes());
        s.push('\n');
    }
    for (dir, app) in apps(config) {
        let _ = writeln!(s, "### {} ({dir}/)\n", app.name());
        s.push_str(&app.run_instructions(dir));
        s.push('\n');
    }

    let wires = wiring(config);
    if !wires.is_empty() {
        s.push_str("## How the parts are connected\n\nKiln configured:\n\n");
        for wire in &wires {
            let _ = writeln!(s, "- {}", wire.note);
        }
        s.push('\n');
    }

    s.push_str("## Documentation\n\nSee [`docs/`](docs/README.md).\n");
    s
}

pub fn docs_readme(config: &ProjectConfig) -> String {
    format!(
        "# {} documentation\n\n\
         Project documentation lives here. Suggested topics:\n\n\
         - Architecture overview\n\
         - Local development setup\n\
         - Deployment\n\
         - Decisions (consider one file per decision under `decisions/`)\n",
        config.name
    )
}

/// Root-level ignores only. Each application keeps its own `.gitignore`
/// (generated by its native tooling), which Git applies to its directory.
pub fn gitignore() -> String {
    "# Local environment (keep the example)\n\
     .env\n\
     .env.*\n\
     !.env.example\n\
     \n\
     # OS and editor files\n\
     .DS_Store\n\
     Thumbs.db\n\
     .idea/\n\
     *.swp\n\
     \n\
     # Logs\n\
     *.log\n"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProjectName;
    use crate::edit::Edit;
    use crate::providers::{Backend, Database, Frontend};
    use std::path::PathBuf;

    fn config(f: Option<Frontend>, b: Option<Backend>, d: Option<Database>) -> ProjectConfig {
        ProjectConfig {
            name: ProjectName::parse("shop").unwrap(),
            frontend: f,
            backend: b,
            database: d,
            options: Default::default(),
        }
    }

    fn written(plan: &Plan) -> Vec<String> {
        plan.all_steps()
            .filter_map(|s| match s {
                Step::Write { path, .. } => Some(path.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    }

    fn file<'a>(plan: &'a Plan, name: &str) -> &'a str {
        plan.all_steps()
            .find_map(|s| match s {
                Step::Write { path, contents } if path == Path::new(name) => {
                    Some(contents.as_str())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} not in plan"))
    }

    fn programs(plan: &Plan) -> Vec<&str> {
        plan.all_steps()
            .filter_map(|s| match s {
                Step::Run { program, .. } => Some(*program),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn full_stack_plan() {
        let plan = build_plan(
            &config(
                Some(Frontend::NextJs),
                Some(Backend::Laravel),
                Some(Database::Postgres),
            ),
            Path::new("/work"),
        );
        assert_eq!(plan.root, PathBuf::from("/work/shop"));
        assert_eq!(programs(&plan), ["npx", "composer", "php", "git"]);
        assert_eq!(
            written(&plan),
            [
                "frontend/.env.development",
                "compose.yaml",
                ".env.example",
                "README.md",
                "docs/README.md",
                ".gitignore"
            ]
        );
        let tools: Vec<_> = plan.tools.iter().map(|t| t.program).collect();
        assert_eq!(tools, ["node", "npx", "php", "composer", "git"]);
    }

    fn edits(plan: &Plan) -> Vec<(String, &Edit)> {
        plan.all_steps()
            .filter_map(|s| match s {
                Step::Edit { path, edit } => Some((path.to_string_lossy().into_owned(), edit)),
                _ => None,
            })
            .collect()
    }

    fn env_value<'a>(edit: &'a Edit, key: &str) -> &'a str {
        let Edit::SetEnv(pairs) = edit else {
            panic!("not an env edit")
        };
        pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap()
    }

    #[test]
    fn laravel_is_pointed_at_the_database_in_env_and_example() {
        let plan = build_plan(
            &config(None, Some(Backend::Laravel), Some(Database::Mysql)),
            Path::new("."),
        );
        let e = edits(&plan);
        let paths: Vec<_> = e.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["backend/.env", "backend/.env.example"]);
        for (_, edit) in &e {
            assert_eq!(env_value(edit, "DB_CONNECTION"), "mysql");
            assert_eq!(env_value(edit, "DB_PORT"), "3306");
            assert_eq!(env_value(edit, "DB_DATABASE"), "shop");
            assert_eq!(env_value(edit, "DB_USERNAME"), "app");
        }
        // No frontend: no API setup.
        assert_eq!(programs(&plan), ["composer", "git"]);
    }

    #[test]
    fn wiring_matches_env_example_credentials() {
        for db in [Database::Postgres, Database::Mysql, Database::SqlServer] {
            let plan = build_plan(
                &config(None, Some(Backend::Laravel), Some(db)),
                Path::new("."),
            );
            let env = file(&plan, ".env.example");
            let (_, edit) = &edits(&plan)[0];
            for key in ["DB_PORT", "DB_PASSWORD"] {
                let v = env_value(edit, key);
                assert!(
                    env.contains(&format!("={v}\n")),
                    "{db:?}: {key}={v} not in .env.example"
                );
            }
        }
    }

    #[test]
    fn dotnet_gets_connection_string() {
        let plan = build_plan(
            &config(None, Some(Backend::Dotnet), Some(Database::Postgres)),
            Path::new("."),
        );
        let e = edits(&plan);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0, "backend/appsettings.Development.json");
        let Edit::SetJson { pointer, value } = e[0].1 else {
            panic!()
        };
        assert_eq!(pointer, "/ConnectionStrings/Default");
        assert_eq!(
            value,
            "Host=127.0.0.1;Port=5432;Database=shop;Username=app;Password=change_me"
        );
    }

    #[test]
    fn nextjs_and_dotnet_are_connected() {
        let plan = build_plan(
            &config(Some(Frontend::NextJs), Some(Backend::Dotnet), None),
            Path::new("."),
        );
        let paths: Vec<_> = edits(&plan).into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            paths,
            [
                "backend/Properties/launchSettings.json",
                "backend/Properties/launchSettings.json",
                "backend/Program.cs",
                "backend/Program.cs",
                "frontend/.gitignore",
            ]
        );
        let env = file(&plan, "frontend/.env.development");
        assert!(env.contains("NEXT_PUBLIC_API_URL=http://localhost:8000\n"));
        let readme = file(&plan, "README.md");
        assert!(readme.contains("## How the parts are connected"));
        assert!(readme.contains("CORS requests from http://localhost:3000"));
    }

    #[test]
    fn nextjs_and_laravel_installs_api_routes() {
        let plan = build_plan(
            &config(Some(Frontend::NextJs), Some(Backend::Laravel), None),
            Path::new("."),
        );
        let artisan = plan.all_steps().find_map(|s| match s {
            Step::Run {
                program: "php",
                args,
                cwd,
                ..
            } => Some((args, cwd)),
            _ => None,
        });
        let (args, cwd) = artisan.expect("install:api step");
        assert_eq!(
            args[..2],
            ["artisan".to_string(), "install:api".to_string()]
        );
        assert_eq!(cwd, Path::new("backend"));
    }

    #[test]
    fn single_component_has_no_wiring() {
        for c in [
            config(Some(Frontend::NextJs), None, None),
            config(None, Some(Backend::Dotnet), None),
            config(Some(Frontend::NextJs), None, Some(Database::Postgres)),
        ] {
            let plan = build_plan(&c, Path::new("."));
            assert!(edits(&plan).is_empty(), "{c:?}");
            assert!(!file(&plan, "README.md").contains("How the parts are connected"));
        }
    }

    #[test]
    fn wiring_runs_after_apps_exist() {
        let plan = build_plan(
            &config(
                Some(Frontend::NextJs),
                Some(Backend::Dotnet),
                Some(Database::Mysql),
            ),
            Path::new("."),
        );
        let labels: Vec<_> = plan.lanes.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["frontend", "backend"]);
        // Lanes only create apps; everything that touches them comes after.
        assert!(
            plan.lanes
                .iter()
                .flat_map(|l| &l.steps)
                .all(|s| matches!(s, Step::Run { .. }))
        );
        assert!(plan.steps.iter().any(|s| matches!(s, Step::Edit { .. })));
    }

    #[test]
    fn git_init_is_last_and_only_once() {
        let plan = build_plan(
            &config(Some(Frontend::NextJs), Some(Backend::Dotnet), None),
            Path::new("."),
        );
        let last = plan.steps.last().unwrap();
        assert!(matches!(last, Step::Run { program: "git", .. }));
        assert_eq!(programs(&plan).iter().filter(|p| **p == "git").count(), 1);
    }

    #[test]
    fn nextjs_does_not_create_nested_repo() {
        let plan = build_plan(&config(Some(Frontend::NextJs), None, None), Path::new("."));
        let Step::Run { args, .. } = plan.all_steps().next().unwrap() else {
            panic!()
        };
        assert!(args.contains(&"--disable-git".to_string()));
        assert!(args.contains(&FRONTEND_DIR.to_string()));
    }

    #[test]
    fn dotnet_uses_pascal_case_name_and_adds_gitignore() {
        let mut c = config(None, Some(Backend::Dotnet), None);
        c.name = ProjectName::parse("my-api").unwrap();
        let plan = build_plan(&c, Path::new("."));
        let all: Vec<_> = plan.all_steps().collect();
        let Step::Run { args, .. } = all[0] else {
            panic!()
        };
        assert_eq!(
            args,
            &[
                "new",
                "webapi",
                "--output",
                "backend",
                "--name",
                "MyApi",
                "--framework",
                "net10.0"
            ]
        );
        let Step::Run { args, .. } = all[1] else {
            panic!()
        };
        assert_eq!(args, &["new", "gitignore", "--output", "backend"]);
    }

    #[test]
    fn frontend_only_has_no_database_files() {
        let plan = build_plan(&config(Some(Frontend::NextJs), None, None), Path::new("."));
        assert_eq!(
            written(&plan),
            ["README.md", "docs/README.md", ".gitignore"]
        );
        let readme = file(&plan, "README.md");
        assert!(!readme.contains("docker compose"));
        assert!(!readme.contains("backend/"));
        assert!(readme.contains("npm run dev"));
    }

    #[test]
    fn database_only_needs_only_git() {
        let plan = build_plan(&config(None, None, Some(Database::Mysql)), Path::new("."));
        let tools: Vec<_> = plan.tools.iter().map(|t| t.program).collect();
        assert_eq!(
            tools,
            ["git"],
            "docker must not be required to generate config"
        );
    }

    #[test]
    fn compose_files_reference_env_vars_that_env_example_defines() {
        for db in [Database::Postgres, Database::Mysql, Database::SqlServer] {
            let plan = build_plan(&config(None, None, Some(db)), Path::new("."));
            let compose = file(&plan, "compose.yaml");
            let env = file(&plan, ".env.example");
            assert!(compose.starts_with("# Generated by Kiln"));
            assert!(compose.contains("name: shop\n"));
            assert!(compose.contains("restart: unless-stopped"));
            assert!(
                compose.contains("\"127.0.0.1:${"),
                "{db:?}: ports bound to localhost"
            );
            // Every ${VAR...} used by compose is documented in .env.example.
            for var in compose
                .split("${")
                .skip(1)
                .map(|r| r.split([':', '}']).next().unwrap())
            {
                assert!(
                    env.contains(&format!("\n{var}=")) || env.starts_with(&format!("{var}=")),
                    "{db:?}: {var} missing from .env.example"
                );
            }
        }
    }

    #[test]
    fn env_example_uses_placeholders_and_project_db_name() {
        let plan = build_plan(
            &config(None, None, Some(Database::Postgres)),
            Path::new("."),
        );
        let env = file(&plan, ".env.example");
        assert!(env.contains("POSTGRES_DB=shop\n"));
        assert!(env.contains("POSTGRES_PASSWORD=change_me\n"));
    }

    #[test]
    fn sqlserver_eula_is_not_preaccepted() {
        let plan = build_plan(
            &config(None, None, Some(Database::SqlServer)),
            Path::new("."),
        );
        assert!(file(&plan, ".env.example").contains("MSSQL_ACCEPT_EULA=\n"));
    }

    #[test]
    fn readme_mentions_selected_stack_and_laravel_db_driver() {
        let plan = build_plan(
            &config(
                Some(Frontend::NextJs),
                Some(Backend::Laravel),
                Some(Database::Postgres),
            ),
            Path::new("."),
        );
        let readme = file(&plan, "README.md");
        assert!(readme.starts_with("# shop\n"));
        for needle in [
            "| Frontend | Next.js |",
            "| Backend | Laravel |",
            "| Database | PostgreSQL |",
            "cp .env.example .env",
            "docker compose up -d",
            "`DB_CONNECTION=pgsql`",
            "php artisan serve",
            "docs/README.md",
        ] {
            assert!(readme.contains(needle), "README missing {needle:?}");
        }
    }

    #[test]
    fn gitignore_ignores_env_but_keeps_example() {
        let g = gitignore();
        assert!(g.lines().any(|l| l == ".env"));
        assert!(g.lines().any(|l| l == "!.env.example"));
    }
}
