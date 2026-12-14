use serde::Deserialize;

use super::{AppProvider, Database, DbConnection, Tool, Wire};
use crate::config::ProjectName;
use crate::edit::Edit;
use crate::plan::Step;

/// Laravel, configured by the recipe's `[laravel]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Laravel {
    /// Composer version constraint for laravel/laravel.
    pub version: String,
}

impl Default for Laravel {
    fn default() -> Self {
        Laravel {
            version: "^13.0".into(),
        }
    }
}

impl Laravel {
    /// Minimum PHP for the selected Laravel major, when Kiln knows it.
    fn min_php(&self) -> Option<&'static str> {
        let major: String = self
            .version
            .trim_start_matches(['^', '~', '=', 'v', ' '])
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        match major.as_str() {
            "13" => Some("8.3"),
            "11" | "12" => Some("8.2"),
            _ => None,
        }
    }
}

/// `php artisan serve`'s default address.
const API_URL: &str = "http://localhost:8000";

impl AppProvider for Laravel {
    fn name(&self) -> &'static str {
        "Laravel"
    }

    fn required_tools(&self) -> Vec<Tool> {
        let php = match self.min_php() {
            Some(v) => Tool::at_least("php", v),
            None => Tool::any("php"),
        };
        vec![php, Tool::at_least("composer", "2.2")]
    }

    fn init_steps(&self, dir: &str, _project: &ProjectName) -> Vec<Step> {
        vec![Step::run(
            "Create Laravel app",
            "composer",
            &[
                "create-project",
                "laravel/laravel",
                dir,
                &self.version,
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
            &[
                "artisan",
                "install:api",
                "--without-migration-prompt",
                "--no-interaction",
            ],
        )
        .in_dir(dir);
        let note = format!(
            "API routes are installed (`php artisan install:api`: `{dir}/routes/api.php` and Sanctum). \
             Laravel's default CORS settings allow the frontend to call `api/*`; \
             run `php artisan config:publish cors` to customize them."
        );
        Some((
            API_URL.to_string(),
            Wire {
                steps: vec![step],
                note,
            },
        ))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_minimum_follows_laravel_major() {
        let l = |v: &str| Laravel { version: v.into() };
        assert_eq!(l("^13.0").min_php(), Some("8.3"));
        assert_eq!(l("~12.1").min_php(), Some("8.2"));
        assert_eq!(l("dev-master").min_php(), None);
        assert_eq!(
            Laravel::default().required_tools()[0],
            Tool::at_least("php", "8.3")
        );
    }

    #[test]
    fn version_constraint_is_passed_to_composer() {
        let steps = Laravel::default().init_steps("backend", &ProjectName::parse("x").unwrap());
        let Step::Run { args, .. } = &steps[0] else {
            panic!()
        };
        assert_eq!(
            args[..4],
            ["create-project", "laravel/laravel", "backend", "^13.0"].map(String::from)
        );
    }
}
