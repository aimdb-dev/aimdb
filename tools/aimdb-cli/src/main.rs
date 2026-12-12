//! AimDB CLI - Command-line interface for AimDB introspection and management
//!
//! This tool provides commands to discover, inspect, and interact with running
//! AimDB instances via the AimX remote access protocol (v2 NDJSON wire).

use std::time::Duration;

use clap::{Parser, Subcommand};
use commands::{
    graph::GraphCommand, instance::InstanceCommand, mcp::McpCommand, record::RecordCommand,
    run::RunCommand, target::TargetCommand, watch::WatchCommand, Target,
};

mod commands;
mod error;
mod output;

/// AimDB CLI - Introspect and manage running AimDB instances
#[derive(Debug, Parser)]
#[command(name = "aimdb")]
#[command(author, version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,

    /// Endpoint of the AimDB instance: a `scheme://` URL (`unix://PATH`,
    /// `serial://DEVICE?baud=N`, `tcp://HOST:PORT`), a bare path (the
    /// `unix://` shorthand), or `@NAME` for a target saved with
    /// `aimdb target add`.
    /// Falls back to the `AIMDB_CONNECT` env var, then auto-discovery.
    #[arg(long, global = true)]
    connect: Option<String>,

    /// Seconds to wait for each reply from the instance before failing with
    /// exit code 3. Covers requests after the handshake (`record get/set`,
    /// `graph …`, `instance info`), not the updates `watch` waits for: that
    /// has its own `--timeout`.
    #[arg(
        long,
        global = true,
        value_name = "SECS",
        default_value_t = aimdb_client::engine::DEFAULT_REQUEST_TIMEOUT.as_secs(),
        value_parser = clap::value_parser!(u64).range(1..),
    )]
    request_timeout: u64,

    /// Enable verbose output
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Instance management commands
    #[command(name = "instance")]
    Instance(InstanceCommand),

    /// Record management commands
    #[command(name = "record")]
    Record(RecordCommand),

    /// Graph introspection commands
    #[command(name = "graph")]
    Graph(GraphCommand),

    /// Watch a record or monitor instance reachability and schemas
    #[command(name = "watch")]
    Watch(WatchCommand),

    /// List serial ports a board could be on
    #[cfg(feature = "transport-serial")]
    #[command(name = "serial")]
    Serial(commands::serial::SerialCommand),

    /// Save endpoints under a name, for `--connect @NAME`
    #[command(name = "target")]
    Target(TargetCommand),

    /// Build and run an AimDB application from Git or a local Cargo project
    #[command(name = "run")]
    Run(RunCommand),

    /// Serve MCP over stdio for an LLM client; `mcp install` registers it
    #[command(name = "mcp")]
    Mcp(McpCommand),
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    // `aimdb mcp` gets only an explicit --connect: its tools fall back to
    // AIMDB_CONNECT themselves when they run, and `mcp install` must not write
    // the installing shell's AIMDB_CONNECT into a client config.
    let explicit_connect = cli.connect.clone().filter(|s| !s.is_empty());
    if explicit_connect.is_some()
        && matches!(&cli.command, Command::Watch(cmd) if cmd.is_instance())
    {
        fail(error::CliError::WatchUsage(
            "Pass endpoints after watch instance without --connect".into(),
        ));
    }

    // Endpoint precedence: --connect, then AIMDB_CONNECT, else auto-discovery (None).
    let endpoint = cli
        .connect
        .or_else(|| std::env::var("AIMDB_CONNECT").ok())
        .filter(|s| !s.is_empty());
    // Resolve `@NAME` only for the commands that dial: `aimdb mcp` resolves
    // per call, and `target` must work with a stale AIMDB_CONNECT.
    let dials = matches!(
        cli.command,
        Command::Instance(_) | Command::Record(_) | Command::Graph(_)
    ) || matches!(&cli.command, Command::Watch(cmd) if !cmd.is_instance());
    let endpoint = match endpoint {
        Some(ep) if dials => match aimdb_client::targets::resolve(&ep) {
            Ok(ep) => Some(ep),
            Err(e) => fail(e.into()),
        },
        other => other,
    };
    let target = Target {
        endpoint: endpoint.as_deref(),
        request_timeout: Duration::from_secs(cli.request_timeout),
    };

    let result = match cli.command {
        Command::Instance(cmd) => cmd.execute(target).await,
        Command::Record(cmd) => cmd.execute(target).await,
        Command::Graph(cmd) => cmd.execute(target).await,
        Command::Watch(cmd) => cmd.execute(target).await,
        #[cfg(feature = "transport-serial")]
        Command::Serial(cmd) => cmd.execute().await,
        Command::Target(cmd) => cmd.execute().await,
        Command::Mcp(cmd) => cmd.execute(explicit_connect).await,
        Command::Run(cmd) => cmd.execute().await,
    };

    if let Err(e) = result {
        fail(e);
    }
}

fn fail(e: error::CliError) -> ! {
    eprintln!("Error: {}", e);
    std::process::exit(e.exit_code());
}
