//! `aimdb mcp`: the MCP server, and registering it with MCP clients.

use clap::{Args, Subcommand};

use crate::error::{CliError, CliResult};

/// Serve MCP over stdio, or register `aimdb mcp` with an MCP client.
#[derive(Debug, Args)]
pub struct McpCommand {
    /// Public mode: only read-only tools (discover_instances, list_records,
    /// get_record).
    #[arg(long)]
    pub public: bool,

    /// Also offer the tools that change a running instance (set_record,
    /// reset_stage_profiling, reset_buffer_metrics). Ignored with --public.
    #[arg(long)]
    pub allow_writes: bool,

    /// Register instead of serving.
    #[command(subcommand)]
    pub action: Option<McpAction>,
}

/// `aimdb mcp` actions.
#[derive(Debug, Subcommand)]
pub enum McpAction {
    /// Write the MCP client's config so it runs this `aimdb` as `aimdb mcp`
    /// (with the flags given before `install`, and `--connect` if given on
    /// the command line; `AIMDB_CONNECT` is not written).
    Install(aimdb_mcp::install::InstallArgs),
}

impl McpCommand {
    pub async fn execute(self, connect: Option<String>) -> CliResult<()> {
        let server = aimdb_mcp::serve::McpArgs {
            public: self.public,
            allow_writes: self.allow_writes,
            connect,
        };
        match self.action {
            None => {
                aimdb_mcp::serve::run(server).await;
                Ok(())
            }
            Some(McpAction::Install(opts)) => {
                let exe = std::env::current_exe()
                    .and_then(|p| p.canonicalize())
                    .map_err(|e| {
                        CliError::Other(anyhow::anyhow!("cannot locate this executable: {e}"))
                    })?;
                for line in aimdb_mcp::install::install(&opts, &exe, &server)
                    .map_err(|e| CliError::Other(anyhow::anyhow!(e)))?
                {
                    println!("{line}");
                }
                Ok(())
            }
        }
    }
}
