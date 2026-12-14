mod cli;
mod config;
mod edit;
mod exec;
mod plan;
mod providers;
mod scaffold;
mod update;

use std::io::IsTerminal;
use std::process::ExitCode;
use std::sync::atomic::Ordering;

use anyhow::Result;
use clap::Parser;

use cli::{Cli, Command, NewArgs};
use config::{InquirePrompter, ProjectConfig, Prompter};
use plan::{Plan, Step};

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::New(args) => new(args),
        Command::Update(args) => update::run(args.check),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn new(args: NewArgs) -> Result<()> {
    let interactive = !args.yes && std::io::stdin().is_terminal();
    let mut prompter = InquirePrompter;
    let config = config::resolve(
        &args,
        interactive.then_some(&mut prompter as &mut dyn Prompter),
    )?;
    let parent = std::path::absolute(&args.path)?;
    let plan = scaffold::build_plan(&config, &parent);

    if args.dry_run {
        print_plan(&plan);
        return Ok(());
    }

    // Swallow Ctrl-C ourselves so we survive to clean up; the child process
    // still receives it and exits.
    ctrlc::set_handler(|| exec::INTERRUPTED.store(true, Ordering::SeqCst))?;

    let opts = exec::Options { keep_on_failure: args.keep_on_failure };
    exec::execute(&plan, &mut exec::SystemRunner, &opts)?;
    print_report(&config, &plan);
    Ok(())
}

fn print_plan(plan: &Plan) {
    println!("Would create {}", plan.root.display());
    println!("\nRequires: {}", plan.tools.iter().map(|t| t.program).collect::<Vec<_>>().join(", "));
    println!("\nSteps:");
    for (i, step) in plan.steps.iter().enumerate() {
        println!("  {:>2}. {step}", i + 1);
    }
}

fn print_report(config: &ProjectConfig, plan: &Plan) {
    println!("\nCreated {} at {}\n", config.name, plan.root.display());
    let show = |label: &str, value: Option<&str>| println!("  {label:<9} {}", value.unwrap_or("none"));
    show("Frontend", config.frontend.map(|f| f.provider().name()));
    show("Backend", config.backend.map(|b| b.provider().name()));
    show("Database", config.database.map(|d| d.spec().name()));

    let files: Vec<_> = plan
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Write { path, .. } => Some(path.display().to_string()),
            _ => None,
        })
        .collect();
    println!("  {:<9} {}", "Files", files.join(", "));
    println!("  {:<9} initialized (no commits made)", "Git");

    println!("\nNext steps:");
    println!("  cd {}", plan.root.display());
    if config.database.is_some() {
        println!("  cp .env.example .env && docker compose up -d");
    }
    println!("  see README.md for how to run each part");
}
