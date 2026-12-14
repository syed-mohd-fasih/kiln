use super::{AppProvider, Database, DbConnection, Wire};
use crate::config::ProjectName;
use crate::edit::Edit;
use crate::plan::Step;

pub struct Laravel;

/// `php artisan serve`'s default address.
const API_URL: &str = "http://localhost:8000";

impl AppProvider for Laravel {
    fn name(&self) -> &'static str {
        "Laravel"
    }

    fn required_tools(&self) -> &'static [&'static str] {
        &["php", "composer"]
    }

    fn init_steps(&self, dir: &str, _project: &ProjectName) -> Vec<Step> {
        vec![Step::run(
            "Create Laravel app",
            "composer",
            &[
                "create-project",
                "laravel/laravel",
                dir,
                "--prefer-dist",
                "--no-interaction",
            ],
        )]
    }

    fn run_instructions(&self, dir: &str) -> String {
        format!(
            "```sh\ncd {dir}\nphp artisan serve\n```\n\n\
             The app runs on {API_URL}. Laravel's own settings live in `{dir}/.env`.\n"
        )
    }

    fn serve_api(&self, dir: &str, _origin: &str) -> Option<(String, Wire)> {
        // Laravel 11+ ships without API routes. `install:api` adds
        // routes/api.php and Sanctum; the framework's default CORS config
        // already allows cross-origin requests to `api/*`.
        let step = Step::run(
            "Install Laravel API routes",
            "php",
            &["artisan", "install:api", "--without-migration-prompt", "--no-interaction"],
        )
        .in_dir(dir);
        let note = format!(
            "API routes are installed (`php artisan install:api`: `{dir}/routes/api.php` and Sanctum). \
             Laravel's default CORS settings allow the frontend to call `api/*`; \
             run `php artisan config:publish cors` to customize them."
        );
        Some((API_URL.to_string(), Wire { steps: vec![step], note }))
    }

    fn connect_database(&self, dir: &str, db: &DbConnection) -> Option<Wire> {
        let driver = match db.engine {
            Database::Postgres => "pgsql",
            Database::Mysql => "mysql",
            Database::SqlServer => "sqlsrv",
        };
        let values = Edit::set_env([
            ("DB_CONNECTION", driver.to_string()),
            ("DB_HOST", db.host.to_string()),
            ("DB_PORT", db.port.to_string()),
            ("DB_DATABASE", db.database.clone()),
            ("DB_USERNAME", db.username.clone()),
            ("DB_PASSWORD", db.password.clone()),
        ]);
        // Both: .env for this machine, .env.example for everyone who clones.
        let steps = vec![
            Step::edit(format!("{dir}/.env"), values.clone()),
            Step::edit(format!("{dir}/.env.example"), values),
        ];
        let mut note = format!(
            "`{dir}/.env` uses the database (`DB_CONNECTION={driver}` and matching `DB_*` values). \
             If you change the credentials in the root `.env`, change them here too."
        );
        if db.engine == Database::SqlServer {
            note.push_str(" PHP needs the `pdo_sqlsrv` extension for SQL Server.");
        }
        Some(Wire { steps, note })
    }
}
