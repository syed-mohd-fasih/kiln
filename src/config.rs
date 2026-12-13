//! Turning CLI input (plus optional prompts) into a validated project config.

use std::fmt;

use anyhow::{Result, bail};

use crate::cli::{Choice, NewArgs};
use crate::providers::{Backend, Database, Frontend};

/// A project name that is safe to use as a directory name and to derive
/// package, namespace and database names from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectName(String);

impl ProjectName {
    pub const MAX_LEN: usize = 64;

    pub fn parse(raw: &str) -> Result<Self> {
        if raw.is_empty() {
            bail!("project name cannot be empty");
        }
        if raw.len() > Self::MAX_LEN {
            bail!("project name must be at most {} characters", Self::MAX_LEN);
        }
        if !raw.starts_with(|c: char| c.is_ascii_alphabetic()) {
            bail!("project name `{raw}` must start with a letter");
        }
        if let Some(c) = raw
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '_'))
        {
            bail!("project name `{raw}` contains `{c}`; use letters, digits, `-` and `_` only");
        }
        if raw.ends_with(['-', '_']) {
            bail!("project name `{raw}` must end with a letter or digit");
        }
        Ok(Self(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `my-shop_api` -> `MyShopApi`, for .NET project and namespace names.
    pub fn pascal_case(&self) -> String {
        self.0
            .split(['-', '_'])
            .filter(|p| !p.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                let first = chars.next().unwrap().to_ascii_uppercase();
                std::iter::once(first).chain(chars).collect::<String>()
            })
            .collect()
    }

    /// `My-Shop` -> `my_shop`, valid as a database name in every engine.
    pub fn db_name(&self) -> String {
        self.0.to_ascii_lowercase().replace('-', "_")
    }

    /// Docker Compose project names must be lowercase.
    pub fn compose_name(&self) -> String {
        self.0.to_ascii_lowercase()
    }
}

impl fmt::Display for ProjectName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectConfig {
    pub name: ProjectName,
    pub frontend: Option<Frontend>,
    pub backend: Option<Backend>,
    pub database: Option<Database>,
}

/// Asks the user to pick one of `options`, returning its index.
pub trait Prompter {
    fn select(&mut self, question: &str, options: &[&str]) -> Result<usize>;
}

/// Resolve the final configuration. With `prompter` set, any component not
/// given on the command line is asked for; without it, it is left out.
pub fn resolve(args: &NewArgs, mut prompter: Option<&mut dyn Prompter>) -> Result<ProjectConfig> {
    let name = ProjectName::parse(&args.name)?;

    let frontend = pick(args.frontend, &mut prompter, "Frontend?", &[
        ("Next.js", Frontend::NextJs),
    ])?;
    let backend = pick(args.backend, &mut prompter, "Backend?", &[
        ("Laravel", Backend::Laravel),
        ("ASP.NET Core", Backend::Dotnet),
    ])?;
    let database = pick(args.database, &mut prompter, "Database?", &[
        ("PostgreSQL", Database::Postgres),
        ("MySQL", Database::Mysql),
        ("Microsoft SQL Server", Database::SqlServer),
    ])?;

    if frontend.is_none() && backend.is_none() && database.is_none() {
        bail!(
            "nothing to create: select at least one of --frontend, --backend or --database \
             (run `kiln new --help` for the options)"
        );
    }

    Ok(ProjectConfig { name, frontend, backend, database })
}

fn pick<T: Copy>(
    given: Option<Choice<T>>,
    prompter: &mut Option<&mut dyn Prompter>,
    question: &str,
    choices: &[(&str, T)],
) -> Result<Option<T>> {
    if let Some(Choice(value)) = given {
        return Ok(value);
    }
    let Some(prompter) = prompter.as_deref_mut() else {
        return Ok(None);
    };
    let labels: Vec<&str> = choices
        .iter()
        .map(|(label, _)| *label)
        .chain(["None"])
        .collect();
    let index = prompter.select(question, &labels)?;
    Ok(choices.get(index).map(|(_, value)| *value))
}

/// Terminal prompts.
pub struct InquirePrompter;

impl Prompter for InquirePrompter {
    fn select(&mut self, question: &str, options: &[&str]) -> Result<usize> {
        use inquire::{InquireError, Select};
        match Select::new(question, options.to_vec()).raw_prompt() {
            Ok(choice) => Ok(choice.index),
            Err(InquireError::OperationCanceled | InquireError::OperationInterrupted) => {
                bail!("cancelled")
            }
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn args(name: &str) -> NewArgs {
        NewArgs {
            name: name.into(),
            frontend: None,
            backend: None,
            database: None,
            yes: false,
            dry_run: false,
            keep_on_failure: false,
            path: PathBuf::from("."),
        }
    }

    /// Answers prompts from a script and records what was asked.
    struct Scripted {
        answers: Vec<usize>,
        asked: Vec<String>,
    }

    impl Prompter for Scripted {
        fn select(&mut self, question: &str, options: &[&str]) -> Result<usize> {
            self.asked.push(question.to_string());
            let answer = self.answers.remove(0);
            assert!(answer < options.len());
            Ok(answer)
        }
    }

    #[test]
    fn valid_names() {
        for name in ["shop", "my-shop", "my_shop2", "A", "Shop-API-v2"] {
            assert!(ProjectName::parse(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn invalid_names() {
        let long = "a".repeat(65);
        for name in [
            "", "1shop", "-shop", "shop-", "my shop", "../etc", "a/b", "a\\b", ".", "..",
            "shöp", "shop.", &long,
        ] {
            assert!(ProjectName::parse(name).is_err(), "{name:?} should be rejected");
        }
    }

    #[test]
    fn derived_names() {
        let n = ProjectName::parse("My-shop_api").unwrap();
        assert_eq!(n.pascal_case(), "MyShopApi");
        assert_eq!(n.db_name(), "my_shop_api");
        assert_eq!(n.compose_name(), "my-shop_api");
    }

    #[test]
    fn non_interactive_uses_flags_and_defaults_to_none() {
        let mut a = args("api");
        a.backend = Some(Choice(Some(Backend::Laravel)));
        let c = resolve(&a, None).unwrap();
        assert_eq!(c.frontend, None);
        assert_eq!(c.backend, Some(Backend::Laravel));
        assert_eq!(c.database, None);
    }

    #[test]
    fn non_interactive_with_nothing_selected_fails() {
        let err = resolve(&args("x"), None).unwrap_err();
        assert!(err.to_string().contains("nothing to create"));
    }

    #[test]
    fn invalid_name_fails_before_prompting() {
        let mut p = Scripted { answers: vec![], asked: vec![] };
        assert!(resolve(&args("bad name"), Some(&mut p)).is_err());
        assert!(p.asked.is_empty());
    }

    #[test]
    fn interactive_prompts_only_for_missing() {
        let mut a = args("shop");
        a.frontend = Some(Choice(Some(Frontend::NextJs)));
        a.database = Some(Choice(None)); // explicit none: no prompt
        // Backend prompt: index 1 = ASP.NET Core.
        let mut p = Scripted { answers: vec![1], asked: vec![] };
        let c = resolve(&a, Some(&mut p)).unwrap();
        assert_eq!(p.asked, ["Backend?"]);
        assert_eq!(c.frontend, Some(Frontend::NextJs));
        assert_eq!(c.backend, Some(Backend::Dotnet));
        assert_eq!(c.database, None);
    }

    #[test]
    fn interactive_none_option() {
        // Frontend: None (index 1), backend: Laravel, database: None (index 3).
        let mut p = Scripted { answers: vec![1, 0, 3], asked: vec![] };
        let c = resolve(&args("api"), Some(&mut p)).unwrap();
        assert_eq!(p.asked, ["Frontend?", "Backend?", "Database?"]);
        assert_eq!((c.frontend, c.backend, c.database), (None, Some(Backend::Laravel), None));
    }
}
