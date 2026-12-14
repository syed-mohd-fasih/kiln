use std::path::PathBuf;

use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::providers::{Backend, Database, Frontend};

#[derive(Debug, Parser)]
#[command(
    name = "kiln",
    version,
    about = "Compose new projects from native framework tooling"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a new project
    New(NewArgs),
    /// Update Kiln to the latest release
    Update(UpdateArgs),
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    /// Only check whether a newer version exists
    #[arg(long)]
    pub check: bool,
}

#[derive(Debug, Args)]
#[command(after_help = "\
Missing selections are prompted for when running in a terminal.
With --yes, or when stdin is not a terminal, missing selections mean \"none\".

Examples:
  kiln new shop --frontend nextjs --backend laravel --database postgres
  kiln new api --backend dotnet --yes
  kiln new site --frontend nextjs --backend none --database none
  kiln new shop --recipe stack.toml")]
pub struct NewArgs {
    /// Project name; also the directory to create
    pub name: String,

    /// Frontend application
    #[arg(long, value_name = "PROVIDER", value_parser = choice_parser::<Frontend>())]
    pub frontend: Option<Choice<Frontend>>,

    /// Backend application
    #[arg(long, value_name = "PROVIDER", value_parser = choice_parser::<Backend>())]
    pub backend: Option<Choice<Backend>>,

    /// Database (generates Docker Compose config; nothing is started)
    #[arg(long, value_name = "PROVIDER", value_parser = choice_parser::<Database>())]
    pub database: Option<Choice<Database>>,

    /// Never prompt; unspecified components are left out
    #[arg(short, long)]
    pub yes: bool,

    /// Print what would be done without doing it
    #[arg(long)]
    pub dry_run: bool,

    /// Show the output of every tool as it runs (runs apps one at a time)
    #[arg(short, long)]
    pub verbose: bool,

    /// Keep the partially created project if something fails
    #[arg(long)]
    pub keep_on_failure: bool,

    /// Read the stack (and provider options) from a recipe file; flags override it
    #[arg(long, value_name = "FILE")]
    pub recipe: Option<PathBuf>,

    /// Directory to create the project in
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub path: PathBuf,
}

/// A component selection given on the command line: a provider, or explicitly
/// none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice<T>(pub Option<T>);

/// Accepts every variant of `T` plus `none`, with all of them listed in --help.
fn choice_parser<T>() -> impl TypedValueParser<Value = Choice<T>>
where
    T: ValueEnum + Clone + Send + Sync + 'static,
{
    let values = T::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .chain([PossibleValue::new("none").help("Leave this component out")]);
    PossibleValuesParser::new(values).map(|s: String| Choice(T::from_str(&s, false).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<NewArgs, clap::Error> {
        let mut argv = vec!["kiln", "new"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).map(|cli| match cli.command {
            Command::New(a) => a,
            Command::Update(_) => unreachable!(),
        })
    }

    #[test]
    fn parses_full_selection() {
        let a = parse(&[
            "shop",
            "--frontend",
            "nextjs",
            "--backend",
            "laravel",
            "--database",
            "postgres",
        ])
        .unwrap();
        assert_eq!(a.name, "shop");
        assert_eq!(a.frontend, Some(Choice(Some(Frontend::NextJs))));
        assert_eq!(a.backend, Some(Choice(Some(Backend::Laravel))));
        assert_eq!(a.database, Some(Choice(Some(Database::Postgres))));
        assert!(!a.yes && !a.dry_run);
    }

    #[test]
    fn omitted_and_none_are_distinct() {
        let a = parse(&["svc", "--backend", "dotnet", "--database", "none"]).unwrap();
        assert_eq!(a.frontend, None);
        assert_eq!(a.database, Some(Choice(None)));
    }

    #[test]
    fn accepts_all_providers() {
        for db in ["postgres", "mysql", "sqlserver"] {
            assert!(parse(&["x", "--database", db]).is_ok(), "{db}");
        }
        for be in ["laravel", "dotnet"] {
            assert!(parse(&["x", "--backend", be]).is_ok(), "{be}");
        }
    }

    #[test]
    fn rejects_unknown_provider() {
        let err = parse(&["x", "--frontend", "angular"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::InvalidValue);
    }

    #[test]
    fn requires_name() {
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn parses_update() {
        let cli = Cli::try_parse_from(["kiln", "update", "--check"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Update(UpdateArgs { check: true })
        ));
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
