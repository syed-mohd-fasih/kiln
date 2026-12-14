use serde_json::json;

use super::{AppProvider, Database, DbConnection, Wire};
use crate::config::ProjectName;
use crate::edit::Edit;
use crate::plan::Step;

pub struct Dotnet;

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

    fn required_tools(&self) -> &'static [&'static str] {
        &["dotnet"]
    }

    fn init_steps(&self, dir: &str, project: &ProjectName) -> Vec<Step> {
        let name = project.pascal_case();
        vec![
            Step::run(
                "Create ASP.NET Core Web API",
                "dotnet",
                &["new", "webapi", "--output", dir, "--name", &name],
            ),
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
            Step::edit(&launch, Edit::SetJson {
                pointer: "/profiles/http/applicationUrl".into(),
                value: json!(HTTP_URL),
            }),
            Step::edit(&launch, Edit::SetJson {
                pointer: "/profiles/https/applicationUrl".into(),
                value: json!(format!("{HTTPS_URL};{HTTP_URL}")),
            }),
            Step::edit(&program, Edit::InsertAfter {
                anchor: BUILDER_ANCHOR.into(),
                text: cors_services,
            }),
            Step::edit(&program, Edit::InsertAfter {
                anchor: APP_ANCHOR.into(),
                text: "app.UseCors();".into(),
            }),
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
            Edit::SetJson { pointer: "/ConnectionStrings/Default".into(), value: json!(conn) },
        );
        let note = format!(
            "`{dir}/appsettings.Development.json` has a `Default` connection string for the database; \
             read it with `builder.Configuration.GetConnectionString(\"Default\")`. Kiln adds no database \
             driver: install one (e.g. `dotnet add package {driver}`) or an EF Core provider. \
             If you change the credentials in the root `.env`, change them here too."
        );
        Some(Wire { steps: vec![step], note })
    }
}
