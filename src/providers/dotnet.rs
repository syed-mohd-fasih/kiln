use super::AppProvider;
use crate::config::ProjectName;
use crate::plan::Step;

pub struct Dotnet;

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
}
