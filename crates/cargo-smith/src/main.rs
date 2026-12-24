//! The `cargo-smith` command-line tool.

use clap::{Args, Parser, Subcommand};

mod commands;
mod manifest;
mod naming;
mod templates;

/// CLI argument parser for cargo-smith.
#[derive(Parser)]
#[command(name = "cargo-smith")]
#[command(version, about = "NestJS-inspired code generator for Rust", long_about = None)]
struct Cli {
    /// Runs interactively when omitted.
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new project
    New(commands::new::NewArgs),

    /// Add a new component to the project
    #[command(visible_aliases = ["g", "generate"])]
    Add(AddArgs),
}

#[derive(Args)]
struct AddArgs {
    #[command(subcommand)]
    command: AddCommands,
}

#[derive(Subcommand)]
enum AddCommands {
    /// Add a new feature module (controller, service, model, routes)
    #[command(alias = "f")]
    Feature(commands::feature::FeatureArgs),
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Some(Commands::New(args)) => commands::new::execute(args),
        Some(Commands::Add(AddArgs {
            command: AddCommands::Feature(args),
        })) => commands::feature::execute(args),
        None => commands::new::execute(Default::default()),
    }
}
