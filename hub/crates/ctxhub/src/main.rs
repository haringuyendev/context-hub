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
    /// Claude Code hook entry: the event on stdin
    Hook {
        /// The agent whose hook this is (claude-code, codex, antigravity)
        #[arg(long)]
        agent: Option<String>,
        /// The detached index job the session-start hook starts: <root> <head>
        #[arg(long, num_args = 2, value_names = ["ROOT", "HEAD"], hide = true)]
        index_job: Vec<String>,
        /// The detached job the session-end hook starts: <cwd> <session> [<agent>]
        #[arg(long, num_args = 2..=3, value_names = ["CWD", "SESSION", "AGENT"], hide = true)]
        session_end_job: Vec<String>,
    },
    /// Claude Code Stop hook entry: the event on stdin
    Stop {
        /// The agent whose stop hook this is; without it Claude Code
        #[arg(long)]
        agent: Option<String>,
    },
    /// MCP stdio bridge
    Bridge,
    /// Install into Codex, Antigravity or the plugin folder: codex install|uninstall, antigravity build|install|uninstall, plugin
    #[command(disable_help_flag = true)]
    Install {
        /// Words of the install command, e.g. plugin --repo-root <dir>
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// `ctxhub serve`: the data under CTXHUB_DATA (default ./data), listening on HOST (default 0.0.0.0) and PORT (default 7777; 0 picks a free one).
/// The runtime is built here and only here: the hook and the bridge never start one.
fn serve() -> anyhow::Result<std::process::ExitCode> {
    use std::net::ToSocketAddrs;
    let data_dir =
        std::path::PathBuf::from(std::env::var("CTXHUB_DATA").unwrap_or_else(|_| "./data".into()));
    let host = std::env::var("HOST").unwrap_or_else(|_| "0.0.0.0".into());
    let port: u16 = std::env::var("PORT")
        .ok()
        .map(|p| p.parse())
        .transpose()?
        .unwrap_or(7777);
    let addr = (host.as_str(), port)
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow::anyhow!("no address for {host}:{port}"))?;
    let db = data_dir.join("hub.sqlite");
    // Before Store::open, which would add the new tables to the file: an unmigrated Bun hub would answer every code query empty.
    if let Some(version) = ctxhub_store::migrate::unmigrated_version(&db)? {
        eprintln!(
            "{}",
            ctxhub_store::migrate::unmigrated_message(&db, version)
        );
        return Ok(std::process::ExitCode::from(1));
    }
    let store = std::sync::Arc::new(ctxhub_store::Store::open(&db)?);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(ctxhub_server::serve(
        addr,
        ctxhub_server::AppState { store, data_dir },
    ))?;
    Ok(std::process::ExitCode::SUCCESS)
}

fn main() -> anyhow::Result<std::process::ExitCode> {
    // The other subcommands are filled in by later tasks.
    match Cli::parse().command {
        Command::Serve => serve(),
        Command::Admin { args } => {
            ctxhub_server::admin::run(ctxhub_server::admin::AdminArgs { args })
        }
        Command::Index { args } => ctxhub_index::cli::run(ctxhub_index::cli::IndexArgs { args }),
        Command::Hook {
            agent,
            index_job,
            session_end_job,
        } => Ok(ctxhub_plugin::hook::cli(ctxhub_plugin::hook::HookArgs {
            agent,
            index_job,
            session_end_job,
        })),
        Command::Stop { agent } => Ok(ctxhub_plugin::events::stop::cli(agent.as_deref())),
        Command::Bridge => Ok(ctxhub_plugin::bridge::cli()),
        Command::Install { args } => Ok(ctxhub_plugin::install::cli(&args)),
    }
}
