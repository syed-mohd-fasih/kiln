use super::{AppProvider, Wire};
use crate::edit::Edit;
use crate::config::ProjectName;
use crate::plan::Step;

/// Pinning to `latest` keeps projects current; change here to pin a version.
const CREATE_NEXT_APP: &str = "create-next-app@latest";

/// `next dev`'s default address.
const ORIGIN: &str = "http://localhost:3000";

pub struct NextJs;

impl AppProvider for NextJs {
    fn name(&self) -> &'static str {
        "Next.js"
    }

    fn required_tools(&self) -> &'static [&'static str] {
        &["node", "npx"]
    }

    fn init_steps(&self, dir: &str, _project: &ProjectName) -> Vec<Step> {
        // Every option is spelled out so the result doesn't depend on
        // create-next-app's saved preferences on this machine. `--yes`
        // covers any prompt added in future versions.
        vec![Step::run(
            "Create Next.js app",
            "npx",
            &[
                "--yes",
                CREATE_NEXT_APP,
                dir,
                "--ts",
                "--tailwind",
                "--eslint",
                "--app",
                "--src-dir",
                "--import-alias",
                "@/*",
                "--use-npm",
                // Kiln owns the single repository at the project root.
                "--disable-git",
                "--yes",
            ],
        )]
    }

    fn run_instructions(&self, dir: &str) -> String {
        format!("```sh\ncd {dir}\nnpm run dev\n```\n\nThe app runs on {ORIGIN}.\n")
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
                format!("# Backend API base URL (added by Kiln). Override in .env.local.\nNEXT_PUBLIC_API_URL={api_url}\n"),
            ),
            Step::edit(
                format!("{dir}/.gitignore"),
                Edit::Append("\n# Non-secret development defaults (added by Kiln)\n!.env.development\n".into()),
            ),
        ];
        let note = format!(
            "`{dir}/.env.development` sets `NEXT_PUBLIC_API_URL={api_url}`; use \
             `process.env.NEXT_PUBLIC_API_URL` to call the backend. Override it in `{dir}/.env.local`."
        );
        Some(Wire { steps, note })
    }
}
