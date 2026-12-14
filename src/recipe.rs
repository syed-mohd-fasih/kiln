//! Recipes: a TOML file describing a stack, reusable across projects.
//!
//! ```toml
//! frontend = "nextjs"       # or "none"
//! backend = "dotnet"
//! database = "postgres"
//!
//! [nextjs]                  # options for a provider; all optional
//! package-manager = "pnpm"
//! ```
//!
//! The project name is not part of a recipe: the same recipe makes many
//! projects. Command-line flags override the recipe.

use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::Deserialize;

use crate::cli::Choice;
use crate::providers::{Backend, Database, Frontend, Options, dotnet, laravel, nextjs};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    frontend: Option<String>,
    backend: Option<String>,
    database: Option<String>,
    nextjs: Option<nextjs::NextJs>,
    laravel: Option<laravel::Laravel>,
    dotnet: Option<dotnet::Dotnet>,
}

impl Recipe {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("could not read recipe {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid recipe {}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self> {
        let recipe: Recipe = toml::from_str(text)?;
        // Validate selections now so errors point at the recipe.
        recipe.frontend()?;
        recipe.backend()?;
        recipe.database()?;
        Ok(recipe)
    }

    pub fn frontend(&self) -> Result<Option<Choice<Frontend>>> {
        selection(&self.frontend, "frontend")
    }

    pub fn backend(&self) -> Result<Option<Choice<Backend>>> {
        selection(&self.backend, "backend")
    }

    pub fn database(&self) -> Result<Option<Choice<Database>>> {
        selection(&self.database, "database")
    }

    pub fn options(&self) -> Options {
        Options {
            nextjs: self.nextjs.clone().unwrap_or_default(),
            laravel: self.laravel.clone().unwrap_or_default(),
            dotnet: self.dotnet.clone().unwrap_or_default(),
        }
    }

    /// Names of the provider option tables present in the file.
    pub fn option_tables(&self) -> Vec<&'static str> {
        [
            ("nextjs", self.nextjs.is_some()),
            ("laravel", self.laravel.is_some()),
            ("dotnet", self.dotnet.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, present)| present.then_some(name))
        .collect()
    }
}

fn selection<T: ValueEnum>(value: &Option<String>, key: &str) -> Result<Option<Choice<T>>> {
    let Some(value) = value else { return Ok(None) };
    if value == "none" {
        return Ok(Some(Choice(None)));
    }
    match T::from_str(value, false) {
        Ok(v) => Ok(Some(Choice(Some(v)))),
        Err(_) => {
            let valid: Vec<String> = T::value_variants()
                .iter()
                .filter_map(|v| v.to_possible_value())
                .map(|p| p.get_name().to_string())
                .chain(["none".to_string()])
                .collect();
            bail!(
                "{key} = \"{value}\" is not supported; use one of: {}",
                valid.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::nextjs::PackageManager;

    #[test]
    fn parses_selections_and_options() {
        let r = Recipe::parse(
            r#"
            frontend = "nextjs"
            backend = "none"
            database = "sqlserver"

            [nextjs]
            package-manager = "bun"
            src-dir = false
            "#,
        )
        .unwrap();
        assert_eq!(r.frontend().unwrap(), Some(Choice(Some(Frontend::NextJs))));
        assert_eq!(r.backend().unwrap(), Some(Choice(None)));
        assert_eq!(
            r.database().unwrap(),
            Some(Choice(Some(Database::SqlServer)))
        );
        let o = r.options();
        assert_eq!(o.nextjs.package_manager, PackageManager::Bun);
        assert!(!o.nextjs.src_dir);
        assert!(o.nextjs.typescript, "unset options keep their defaults");
        assert_eq!(o.dotnet, dotnet::Dotnet::default());
        assert_eq!(r.option_tables(), ["nextjs"]);
    }

    #[test]
    fn empty_recipe_is_valid() {
        let r = Recipe::parse("").unwrap();
        assert_eq!(r.frontend().unwrap(), None);
        assert_eq!(r.options(), Options::default());
    }

    #[test]
    fn unknown_provider_lists_valid_values() {
        let err = Recipe::parse(r#"backend = "rails""#).unwrap_err();
        assert!(err.to_string().contains("laravel, dotnet, none"), "{err}");
    }

    #[test]
    fn unknown_keys_are_errors() {
        assert!(Recipe::parse(r#"frontnd = "nextjs""#).is_err());
        assert!(Recipe::parse("[nextjs]\ntypscript = true").is_err());
        assert!(Recipe::parse("[nextjs]\npackage-manager = \"npn\"").is_err());
        assert!(Recipe::parse("[django]\nx = 1").is_err());
    }
}
