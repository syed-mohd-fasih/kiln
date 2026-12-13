use super::AppProvider;
use crate::config::ProjectName;
use crate::plan::Step;

pub struct Laravel;

impl AppProvider for Laravel {
    fn name(&self) -> &'static str {
        "Laravel"
    }

    fn required_tools(&self) -> &'static [&'static str] {
        &["php", "composer"]
    }

    fn init_steps(&self, dir: &str, _project: &ProjectName) -> Vec<Step> {
        vec![Step::run(
            "Create Laravel app",
            "composer",
            &[
                "create-project",
                "laravel/laravel",
                dir,
                "--prefer-dist",
                "--no-interaction",
            ],
        )]
    }

    fn run_instructions(&self, dir: &str) -> String {
        format!(
            "```sh\ncd {dir}\nphp artisan serve\n```\n\n\
             The API runs on http://localhost:8000. Laravel's own settings live in `{dir}/.env`.\n"
        )
    }
}
