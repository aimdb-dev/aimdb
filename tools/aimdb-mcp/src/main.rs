//! `aimdb-mcp`: the MCP server as its own binary, for existing client
//! configs. `aimdb mcp` is the same server.

use clap::Parser;

/// AimDB MCP Server — LLM-powered introspection for AimDB instances.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(flatten)]
    args: aimdb_mcp::serve::McpArgs,
}

#[tokio::main]
async fn main() {
    aimdb_mcp::serve::run(Cli::parse().args).await;
}
