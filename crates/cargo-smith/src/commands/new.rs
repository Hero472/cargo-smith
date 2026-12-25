use std::path::Path;

use anyhow::{Result, bail};
use clap::Args;
use dialoguer::{Confirm, Input, Select, theme::ColorfulTheme};

use crate::templates::{AuthMode, ProjectOptions, TemplateType};
use crate::utils::validate_project_name;

/// Arguments for the `new` command.
#[derive(Args, Default)]
pub struct NewArgs {
    /// Name of the project to create. Prompts for every option when omitted.
    pub project_name: Option<String>,
    /// Template type to use.
    #[arg(default_value = "modular")]
    pub template_type: TemplateType,
    /// Add registration and login, and protect all features.
    ///
    /// Uses JWT unless you write `--auth session`.
    #[arg(long, value_name = "MODE", num_args = 0..=1, default_missing_value = "jwt")]
    pub auth: Option<AuthMode>,
    /// Use a path dependency to the local cargo-smith source instead of crates.io.
    #[arg(long)]
    pub local: bool,
}

/// Executes the `new` command, creating a project from the chosen template.
pub fn execute(args: NewArgs) -> Result<()> {
    let (name, template, options) = match args.project_name {
        Some(name) => (
            name,
            args.template_type,
            ProjectOptions {
                auth: args.auth,
                local: args.local,
            },
        ),
        None => match prompt(args)? {
            Some(answers) => answers,
            None => {
                println!("Project creation cancelled.");
                return Ok(());
            }
        },
    };

    validate_project_name(&name)?;
    let root = Path::new(&name);
    if root.exists() && (!root.is_dir() || root.read_dir()?.next().is_some()) {
        bail!("'{name}' already exists and is not an empty directory");
    }

    template.create().generate(&name, options)?;

    println!("Project '{name}' created successfully!");
    println!("Next steps:");
    println!("   cd {name}");
    println!("   cargo-smith add feature <name>");
    println!("   cargo run");
    if options.auth.is_some() {
        println!("To become an admin, register and run:");
        println!("   cargo run -- make-admin <username>");
    }
    Ok(())
}

fn prompt(defaults: NewArgs) -> Result<Option<(String, TemplateType, ProjectOptions)>> {
    let theme = ColorfulTheme::default();

    let name: String = Input::with_theme(&theme)
        .with_prompt("Project name")
        .validate_with(|input: &String| validate_project_name(input))
        .interact_text()?;

    let templates = [TemplateType::Modular];
    let choice = Select::with_theme(&theme)
        .with_prompt("Choose template type")
        .items(templates)
        .default(0)
        .interact()?;

    let modes = [None, Some(AuthMode::Jwt), Some(AuthMode::Session)];
    let choice_auth = Select::with_theme(&theme)
        .with_prompt("How do users log in?")
        .items([
            "No login",
            "JWT (mobile apps and API clients)",
            "Session cookie (websites)",
        ])
        .default(modes.iter().position(|m| *m == defaults.auth).unwrap_or(0))
        .interact()?;
    let auth = modes[choice_auth];

    let local = Confirm::with_theme(&theme)
        .with_prompt("Use local cargo-smith source? (only for developing cargo-smith)")
        .default(defaults.local)
        .interact()?;

    let confirmed = Confirm::with_theme(&theme)
        .with_prompt(format!("Create project '{name}'?"))
        .default(true)
        .interact()?;

    Ok(confirmed.then(|| (name, templates[choice], ProjectOptions { auth, local })))
}
