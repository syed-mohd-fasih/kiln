mod cli;
mod config;
mod edit;
mod exec;
mod plan;
mod providers;
mod recipe;
mod scaffold;
mod ui;
mod update;
mod version;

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
    let recipe = args
        .recipe
        .as_deref()
        .map(recipe::Recipe::load)
        .transpose()?;
    let config = config::resolve(
        &args,
        recipe.as_ref(),
        interactive.then_some(&mut prompter as &mut dyn Prompter),
    )?;
    let parent = std::path::absolute(&args.path)?;
    let plan = scaffold::build_plan(&config, &parent);

    if args.dry_run {
        print_plan(&plan, &exec::SystemRunner);
        return Ok(());
    }

    // Swallow Ctrl-C ourselves so we survive to clean up; the child process
    // still receives it and exits.
    ctrlc::set_handler(|| exec::INTERRUPTED.store(true, Ordering::SeqCst))?;

    let mode = if args.verbose {
        ui::Mode::Verbose
    } else if std::io::stderr().is_terminal() {
        ui::Mode::Spinners
    } else {
        ui::Mode::Plain
    };
    let opts = exec::Options {
        keep_on_failure: args.keep_on_failure,
    };
    exec::execute(&plan, &exec::SystemRunner, &ui::Ui::new(mode), &opts)?;
    print_report(&config, &plan);
    Ok(())
}

fn print_plan(plan: &Plan, runner: &dyn exec::Runner) {
    use exec::ToolStatus;
    println!("Would create {}", plan.root.display());
    println!("\nTools:");
    for (tool, status) in exec::check_tools(plan, runner) {
        let need = tool
            .min_version
            .as_ref()
            .map_or(String::new(), |v| format!(" >= {v}"));
        let state = match status {
            ToolStatus::Ok(Some((a, b, c))) => format!("ok ({a}.{b}.{c})"),
            ToolStatus::Ok(None) => "ok".into(),
            ToolStatus::Missing => "MISSING".into(),
            ToolStatus::TooOld((a, b, c)) => format!("TOO OLD ({a}.{b}.{c})"),
            ToolStatus::UnknownVersion => "UNKNOWN VERSION".into(),
        };
        println!(
            "  {:<20} {state:<16} for {}",
            format!("{}{need}", tool.program),
            tool.needed_by
        );
    }
    println!("\nIn parallel:");
    for lane in &plan.lanes {
        for step in &lane.steps {
            println!("  [{}] {step}", lane.label);
        }
    }
    println!("\nThen:");
    for (i, step) in plan.steps.iter().enumerate() {
        println!("  {:>2}. {step}", i + 1);
    }
}

fn print_report(config: &ProjectConfig, plan: &Plan) {
    println!("\nCreated {} at {}\n", config.name, plan.root.display());
    let show =
        |label: &str, value: Option<&str>| println!("  {label:<9} {}", value.unwrap_or("none"));
    show("Frontend", config.frontend_provider().map(|p| p.name()));
    show("Backend", config.backend_provider().map(|p| p.name()));
    show("Database", config.database.map(|d| d.spec().name()));

    let files: Vec<_> = plan
        .all_steps()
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
