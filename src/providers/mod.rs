//! Technology providers.
//!
//! Adding a framework means: add a variant to the relevant enum, write a
//! module implementing [`AppProvider`] (or a database spec), and wire the
//! variant to it in `provider()`. Nothing else in the core needs to change.

pub mod database;
pub mod dotnet;
pub mod laravel;
pub mod nextjs;

use clap::ValueEnum;

use crate::config::ProjectName;
use crate::plan::Step;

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
}
