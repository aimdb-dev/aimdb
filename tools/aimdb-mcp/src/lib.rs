//! AimDB MCP Server
//!
//! Model Context Protocol (MCP) server implementation for AimDB.
//! Enables Large Language Models to interact with running AimDB instances
//! for introspection, debugging, and monitoring.
//!
//! # Architecture
//!
//! ```text
//! LLM Host (VS Code/Claude)
//!   ↓ stdio (JSON-RPC 2.0)
//! aimdb-mcp server
//!   ↓ aimdb-client library
//! AimDB instances (Unix sockets)
//! ```
//!
//! # MCP Protocol
//!
//! - **Transport**: stdio with NDJSON
//! - **Protocol**: JSON-RPC 2.0
//! - **Version**: 2025-06-18
//! - **Capabilities**: Tools (14), Resources (instances, records), Prompts (1)

pub mod connection;
pub mod error;
mod events;
pub mod install;
pub mod prompts;
pub mod protocol;
pub mod resources;
pub mod serve;
pub mod server;
pub mod tools;
pub mod transport;

pub use error::{McpError, McpResult};
pub use server::McpServer;
pub use transport::StdioTransport;
