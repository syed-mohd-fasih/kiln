use serde::Deserialize;

use super::{AppProvider, Tool, Wire};
use crate::config::ProjectName;
use crate::edit::Edit;
use crate::plan::Step;

/// `next dev`'s default address.
const ORIGIN: &str = "http://localhost:3000";

/// Next.js, configured by the recipe's `[nextjs]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct NextJs {
    /// create-next-app version or npm tag. Pinned to a major Kiln is tested
    /// against: its templates (and so Kiln's edits) only change across majors.
    pub version: String,
    pub package_manager: PackageManager,
    pub typescript: bool,
    pub tailwind: bool,
    pub src_dir: bool,
}

impl Default for NextJs {
    fn default() -> Self {
        NextJs {
            version: "16".into(),
            package_manager: PackageManager::Npm,
            typescript: true,
            tailwind: true,
            src_dir: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageManager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl PackageManager {
    fn program(self) -> &'static str {
        match self {
            PackageManager::Npm => "npm",
            PackageManager::Pnpm => "pnpm",
            PackageManager::Yarn => "yarn",
            PackageManager::Bun => "bun",
        }
    }
}

impl AppProvider for NextJs {
    fn name(&self) -> &'static str {
        "Next.js"
    }

    fn required_tools(&self) -> Vec<Tool> {
        let mut tools = vec![Tool::at_least("node", "20.9"), Tool::any("npx")];
        if self.package_manager != PackageManager::Npm {
            tools.push(Tool::any(self.package_manager.program()));
        }
        tools
    }

    fn init_steps(&self, dir: &str, _project: &ProjectName) -> Vec<Step> {
        // Every option is spelled out so the result doesn't depend on
        // create-next-app's saved preferences on this machine. `--yes`
        // covers any prompt added in future versions.
        let package = format!("create-next-app@{}", self.version);
        let use_pm = format!("--use-{}", self.package_manager.program());
        let flag = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
        vec![Step::run(
            "Create Next.js app",
            "npx",
            &[
                "--yes",
                &package,
                dir,
                flag(self.typescript, "--ts", "--js"),
                flag(self.tailwind, "--tailwind", "--no-tailwind"),
                flag(self.src_dir, "--src-dir", "--no-src-dir"),
                "--eslint",
                "--app",
                "--import-alias",
                "@/*",
                &use_pm,
                // Kiln owns the single repository at the project root.
                "--disable-git",
                "--yes",
            ],
        )]
    }

    fn run_instructions(&self, dir: &str) -> String {
        let pm = self.package_manager.program();
        format!("```sh\ncd {dir}\n{pm} run dev\n```\n\nThe app runs on {ORIGIN}.\n")
    }

    fn dev_origin(&self) -> Option<&'static str> {
        Some(ORIGIN)
    }

    fn use_api(&self, dir: &str, api_url: &str) -> Option<Wire> {
        // .env.development holds non-secret defaults for `next dev` and is
        // meant to be committed, but the template ignores every `.env*`.
        let steps = vec![
            Step::write(
                format!("{dir}/.env.development"),
                format!(
                    "# Backend API base URL (added by Kiln). Override in .env.local.\nNEXT_PUBLIC_API_URL={api_url}\n"
                ),
            ),
            Step::edit(
                format!("{dir}/.gitignore"),
                Edit::Append(
                    "\n# Non-secret development defaults (added by Kiln)\n!.env.development\n"
                        .into(),
                ),
            ),
        ];
        let note = format!(
            "`{dir}/.env.development` sets `NEXT_PUBLIC_API_URL={api_url}`; use \
             `process.env.NEXT_PUBLIC_API_URL` to call the backend. Override it in `{dir}/.env.local`."
        );
        Some(Wire { steps, note })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(n: &NextJs) -> Vec<String> {
        let Step::Run { args, .. } =
            &n.init_steps("frontend", &ProjectName::parse("x").unwrap())[0]
        else {
            panic!()
        };
        args.clone()
    }

    #[test]
    fn defaults_are_pinned_and_explicit() {
        let a = args(&NextJs::default());
        assert!(a.contains(&"create-next-app@16".into()));
        for f in [
            "--ts",
            "--tailwind",
            "--src-dir",
            "--use-npm",
            "--disable-git",
        ] {
            assert!(a.contains(&f.to_string()), "{f}");
        }
    }

    #[test]
    fn options_change_flags_and_tools() {
        let n = NextJs {
            package_manager: PackageManager::Pnpm,
            typescript: false,
            tailwind: false,
            src_dir: false,
            ..Default::default()
        };
        let a = args(&n);
        for f in ["--js", "--no-tailwind", "--no-src-dir", "--use-pnpm"] {
            assert!(a.contains(&f.to_string()), "{f}");
        }
        assert!(n.required_tools().iter().any(|t| t.program == "pnpm"));
        assert!(n.run_instructions("frontend").contains("pnpm run dev"));
    }
}
