//! Technology providers.
//!
//! Adding a framework means: add a variant to the relevant enum, write a
//! module implementing [`AppProvider`] (or a database spec), and wire the
//! variant to it in `provider()`. Nothing else in the core needs to change.
//!
//! Wiring between components goes through the optional hooks on
//! [`AppProvider`]: each provider knows how *its own* config is shaped, and
//! the core only passes along plain values (URLs, database credentials).

pub mod database;
pub mod dotnet;
pub mod laravel;
pub mod nextjs;

use clap::ValueEnum;

use crate::config::ProjectName;
use crate::plan::Step;

/// Steps that connect two components, plus a Markdown line for the README
/// saying what was configured and where.
#[derive(Debug, Clone)]
pub struct Wire {
    pub steps: Vec<Step>,
    pub note: String,
}

/// Where the generated database service listens, and the placeholder
/// credentials from `.env.example`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbConnection {
    pub engine: Database,
    pub host: &'static str,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
}

/// An application component that is created by a native scaffolding tool.
pub trait AppProvider {
    /// Human-readable name, e.g. "Next.js".
    fn name(&self) -> &'static str;
    /// Programs that must be on PATH before we start.
    fn required_tools(&self) -> &'static [&'static str];
    /// Steps that create the application inside `dir` (relative to the root).
    fn init_steps(&self, dir: &str, project: &ProjectName) -> Vec<Step>;
    /// Markdown describing how to run the app, for the generated README.
    fn run_instructions(&self, dir: &str) -> String;

    /// Frontends: the origin the dev server runs on.
    fn dev_origin(&self) -> Option<&'static str> {
        None
    }
    /// Backends: make the API reachable from a frontend at `origin`.
    /// Returns the API base URL and the steps that set it up.
    fn serve_api(&self, _dir: &str, _origin: &str) -> Option<(String, Wire)> {
        None
    }
    /// Frontends: point the app at the API at `api_url`.
    fn use_api(&self, _dir: &str, _api_url: &str) -> Option<Wire> {
        None
    }
    /// Backends: point the app at the project's database.
    fn connect_database(&self, _dir: &str, _db: &DbConnection) -> Option<Wire> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Frontend {
    /// Next.js via create-next-app
    #[value(name = "nextjs")]
    NextJs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Backend {
    /// Laravel via composer create-project
    Laravel,
    /// ASP.NET Core Web API via dotnet new
    Dotnet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Database {
    /// PostgreSQL (Docker Compose)
    Postgres,
    /// MySQL (Docker Compose)
    Mysql,
    /// Microsoft SQL Server (Docker Compose)
    #[value(name = "sqlserver")]
    SqlServer,
}

impl Frontend {
    pub fn provider(self) -> &'static dyn AppProvider {
        match self {
            Frontend::NextJs => &nextjs::NextJs,
        }
    }
}

impl Backend {
    pub fn provider(self) -> &'static dyn AppProvider {
        match self {
            Backend::Laravel => &laravel::Laravel,
            Backend::Dotnet => &dotnet::Dotnet,
        }
    }
}

impl Database {
    pub fn spec(self) -> &'static dyn database::DatabaseProvider {
        match self {
            Database::Postgres => &database::Postgres,
            Database::Mysql => &database::Mysql,
            Database::SqlServer => &database::SqlServer,
        }
    }

    /// Connection details matching the generated compose.yaml and .env.example.
    pub fn connection(self, project: &ProjectName) -> DbConnection {
        let d = self.spec().defaults();
        DbConnection {
            engine: self,
            host: "127.0.0.1",
            port: d.port,
            database: project.db_name(),
            username: d.username.into(),
            password: d.password.into(),
        }
    }
}
