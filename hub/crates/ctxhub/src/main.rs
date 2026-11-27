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
    #[command(disable_help_flag = true)]
    Admin {
        /// Words of the admin command, e.g. user add <name> --role dev
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Index a repository, submit it, set up the hook, enroll repos
    #[command(disable_help_flag = true)]
    Index {
        /// Words of the index command, e.g. run --repo <path>
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Claude Code hook entry
    Hook,
    /// Claude Code Stop hook entry
    Stop,
    /// MCP stdio bridge
    Bridge,
    /// Install the plugin
    Install,
}

/// `ctxhub serve`: the data under CTXHUB_DATA (default ./data), listening on HOST (default 0.0.0.0) and PORT (default 7777; 0 picks a free one).
/// The runtime is built here and only here: the hook and the bridge never start one.
fn serve() -> anyhow::Result<()> {
    use std::net::ToSocketAddrs;
    let data_dir = std::path::PathBuf::from(std::env::var("CTXHUB_DATA").unwrap_or_else(|_| "./data".into()));
    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port: u16 = std::env::var("PORT").ok().map(|p| p.parse()).transpose()?.unwrap_or(7777);
    let addr = (host.as_str(), port).to_socket_addrs()?.next().ok_or_else(|| anyhow::anyhow!("no address for {host}:{port}"))?;
    let store = std::sync::Arc::new(ctxhub_store::Store::open(&data_dir.join("hub.sqlite"))?);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(ctxhub_server::serve(addr, ctxhub_server::AppState { store, data_dir }))
}

fn main() -> anyhow::Result<std::process::ExitCode> {
    // The other subcommands are filled in by later tasks.
    match Cli::parse().command {
        Command::Serve => serve().map(|()| std::process::ExitCode::SUCCESS),
        Command::Admin { args } => ctxhub_server::admin::run(ctxhub_server::admin::AdminArgs { args }),
        Command::Index { args } => ctxhub_index::cli::run(ctxhub_index::cli::IndexArgs { args }),
        Command::Hook | Command::Stop | Command::Bridge | Command::Install => Ok(std::process::ExitCode::SUCCESS),
    }
}
