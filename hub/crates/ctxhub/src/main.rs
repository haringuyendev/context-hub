use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "ctxhub", version, about = "Context Hub")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the hub server
    Serve,
    /// Manage users and hub setup
    Admin,
    /// Index a repository
    Index,
    /// Claude Code hook entry
    Hook,
    /// Claude Code Stop hook entry
    Stop,
    /// MCP stdio bridge
    Bridge,
    /// Install the plugin
    Install,
}

fn main() -> anyhow::Result<()> {
    // Subcommands are filled in by later tasks.
    match Cli::parse().command {
        Command::Serve | Command::Admin | Command::Index | Command::Hook | Command::Stop | Command::Bridge | Command::Install => Ok(()),
    }
}
