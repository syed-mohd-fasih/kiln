use super::AppProvider;
use crate::config::ProjectName;
use crate::plan::Step;

/// Pinning to `latest` keeps projects current; change here to pin a version.
const CREATE_NEXT_APP: &str = "create-next-app@latest";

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
        format!(
            "```sh\ncd {dir}\nnpm run dev\n```\n\nThe app runs on http://localhost:3000.\n"
        )
    }
}
