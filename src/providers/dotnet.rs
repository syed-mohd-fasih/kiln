use serde::Deserialize;
use serde_json::json;

use super::{AppProvider, Database, DbConnection, Tool, Wire};
use crate::config::ProjectName;
use crate::edit::Edit;
use crate::plan::Step;

/// ASP.NET Core Web API, configured by the recipe's `[dotnet]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Dotnet {
    /// Target framework moniker, e.g. `net10.0`.
    pub framework: String,
    /// Controllers instead of minimal APIs.
    pub controllers: bool,
    /// Include OpenAPI document generation.
    pub openapi: bool,
}

impl Default for Dotnet {
    fn default() -> Self {
        Dotnet {
            framework: "net10.0".into(),
            controllers: false,
            openapi: true,
        }
    }
}

impl Dotnet {
    /// `net10.0` needs SDK 10.0 or newer.
    fn min_sdk(&self) -> Option<&str> {
        self.framework
            .strip_prefix("net")
            .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
    }
}

/// The template picks random ports; when a frontend needs a known API URL we
/// pin these instead (same port as Laravel, so the frontend config is alike).
const HTTP_URL: &str = "http://localhost:8000";
const HTTPS_URL: &str = "https://localhost:8443";

const BUILDER_ANCHOR: &str = "var builder = WebApplication.CreateBuilder(args);";
const APP_ANCHOR: &str = "var app = builder.Build();";

impl AppProvider for Dotnet {
    fn name(&self) -> &'static str {
        "ASP.NET Core"
    }

    fn required_tools(&self) -> Vec<Tool> {
        match self.min_sdk() {
            Some(v) => vec![Tool::at_least("dotnet", v)],
            None => vec![Tool::any("dotnet")],
        }
    }

    fn init_steps(&self, dir: &str, project: &ProjectName) -> Vec<Step> {
        let name = project.pascal_case();
        let mut args = vec![
            "new",
            "webapi",
            "--output",
            dir,
            "--name",
            &name,
            "--framework",
            &self.framework,
        ];
        if self.controllers {
            args.push("--use-controllers");
        }
        if !self.openapi {
            args.push("--no-openapi");
        }
        vec![
            Step::run("Create ASP.NET Core Web API", "dotnet", &args),
            // Unlike the other templates, webapi ships without a .gitignore.
            Step::run(
                "Add .NET .gitignore",
                "dotnet",
                &["new", "gitignore", "--output", dir],
            ),
        ]
    }

    fn run_instructions(&self, dir: &str) -> String {
        format!(
            "```sh\ncd {dir}\ndotnet run\n```\n\n\
             The listening URL is printed on startup (see `{dir}/Properties/launchSettings.json`).\n"
        )
    }

    fn serve_api(&self, dir: &str, origin: &str) -> Option<(String, Wire)> {
        let launch = format!("{dir}/Properties/launchSettings.json");
        let program = format!("{dir}/Program.cs");
        let cors_services = format!(
            "\n// Added by Kiln: let the frontend call this API. Set FrontendOrigin in\n\
             // configuration (e.g. an environment variable) outside development.\n\
             var frontendOrigin = builder.Configuration[\"FrontendOrigin\"] ?? \"{origin}\";\n\
             builder.Services.AddCors(options => options.AddDefaultPolicy(policy =>\n    \
             policy.WithOrigins(frontendOrigin).AllowAnyHeader().AllowAnyMethod()));\n"
        );
        let steps = vec![
            Step::edit(
                &launch,
                Edit::SetJson {
                    pointer: "/profiles/http/applicationUrl".into(),
                    value: json!(HTTP_URL),
                },
            ),
            Step::edit(
                &launch,
                Edit::SetJson {
                    pointer: "/profiles/https/applicationUrl".into(),
                    value: json!(format!("{HTTPS_URL};{HTTP_URL}")),
                },
            ),
            Step::edit(
                &program,
                Edit::InsertAfter {
                    anchor: BUILDER_ANCHOR.into(),
                    text: cors_services,
                },
            ),
            Step::edit(
                &program,
                Edit::InsertAfter {
                    anchor: APP_ANCHOR.into(),
                    text: "app.UseCors();".into(),
                },
            ),
        ];
        let note = format!(
            "The API listens on {HTTP_URL} (`{dir}/Properties/launchSettings.json`) and allows \
             CORS requests from {origin} (`{dir}/Program.cs`, overridable with the `FrontendOrigin` setting)."
        );
        Some((HTTP_URL.to_string(), Wire { steps, note }))
    }

    fn connect_database(&self, dir: &str, db: &DbConnection) -> Option<Wire> {
        let (conn, driver) = match db.engine {
            Database::Postgres => (
                format!(
                    "Host={};Port={};Database={};Username={};Password={}",
                    db.host, db.port, db.database, db.username, db.password
                ),
                "Npgsql",
            ),
            Database::Mysql => (
                format!(
                    "Server={};Port={};Database={};User ID={};Password={}",
                    db.host, db.port, db.database, db.username, db.password
                ),
                "MySqlConnector",
            ),
            Database::SqlServer => (
                format!(
                    "Server={},{};Database={};User ID={};Password={};TrustServerCertificate=True",
                    db.host, db.port, db.database, db.username, db.password
                ),
                "Microsoft.Data.SqlClient",
            ),
        };
        // Development settings only, holding the same placeholders as the
        // committed .env.example: no real secret is written anywhere.
        let step = Step::edit(
            format!("{dir}/appsettings.Development.json"),
            Edit::SetJson {
                pointer: "/ConnectionStrings/Default".into(),
                value: json!(conn),
            },
        );
        let note = format!(
            "`{dir}/appsettings.Development.json` has a `Default` connection string for the database; \
             read it with `builder.Configuration.GetConnectionString(\"Default\")`. Kiln adds no database \
             driver: install one (e.g. `dotnet add package {driver}`) or an EF Core provider. \
             If you change the credentials in the root `.env`, change them here too."
        );
        Some(Wire {
            steps: vec![step],
            note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_minimum_follows_framework() {
        assert_eq!(
            Dotnet::default().required_tools(),
            [Tool::at_least("dotnet", "10.0")]
        );
        let d = Dotnet {
            framework: "netstandard2.1".into(),
            ..Default::default()
        };
        assert_eq!(d.required_tools(), [Tool::any("dotnet")]);
    }

    #[test]
    fn options_become_template_flags() {
        let d = Dotnet {
            controllers: true,
            openapi: false,
            ..Default::default()
        };
        let steps = d.init_steps("backend", &ProjectName::parse("x").unwrap());
        let Step::Run { args, .. } = &steps[0] else {
            panic!()
        };
        for f in [
            "--framework",
            "net10.0",
            "--use-controllers",
            "--no-openapi",
        ] {
            assert!(args.contains(&f.to_string()), "{f}");
        }
    }
}
