//! Record Management Commands

use crate::commands::Target;
use crate::error::{CliError, CliResult};
use crate::output::{json, table, OutputFormat};
use aimdb_client::HistoryQuery;
use clap::Args;

/// Record management commands
#[derive(Debug, Args)]
pub struct RecordCommand {
    #[command(subcommand)]
    pub subcommand: RecordSubcommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum RecordSubcommand {
    /// List all registered records
    List {
        /// Output format
        #[arg(short, long, value_enum, default_value = "table")]
        format: OutputFormat,

        /// Show only writable records
        #[arg(short, long)]
        writable: bool,
    },
    /// Get current value of a record
    Get {
        /// Record name
        record: String,

        /// Output format
        #[arg(short, long, value_enum, default_value = "json")]
        format: OutputFormat,
    },
    /// Show the stored history of a record (needs `with_persistence` on the instance)
    ///
    /// Rows come oldest first. `--limit` keeps the newest rows of the range per
    /// matching record, not rows spread across it.
    History {
        /// Record name, or a pattern (`temp.*`; `*` is one segment, `#` any number)
        record: String,

        /// Start of the range: a duration back from now (`90s`, `15m`, `24h`, `7d`)
        /// or an RFC 3339 timestamp (`2026-12-12T08:00:00Z`)
        #[arg(long)]
        since: Option<String>,

        /// End of the range, in the same forms as `--since` [default: now]
        #[arg(long)]
        until: Option<String>,

        /// Newest rows to show per matching record [default: 50]
        ///
        /// The default fits one record with small values in a serial frame
        /// (8 KiB). A larger limit, or a pattern that matches several records,
        /// makes a larger reply; a reply over the transport's frame limit fails
        /// (UDS none, TCP 64 KiB, serial 8 KiB).
        #[arg(short, long, value_parser = clap::value_parser!(u64).range(1..))]
        limit: Option<u64>,

        /// Output format
        #[arg(short, long, value_enum, default_value = "table")]
        format: OutputFormat,
    },
    /// Set value of a writable record
    Set {
        /// Record name
        name: String,

        /// JSON value to set
        value: String,

        /// Dry run - validate but don't actually set
        #[arg(long)]
        dry_run: bool,
    },
}

impl RecordCommand {
    pub async fn execute(self, target: Target<'_>) -> CliResult<()> {
        match self.subcommand {
            RecordSubcommand::List { format, writable } => {
                list_records(target, format, writable).await
            }
            RecordSubcommand::Get { record, format } => get_record(&record, target, format).await,
            RecordSubcommand::History {
                record,
                since,
                until,
                limit,
                format,
            } => {
                let query = HistoryQuery::from_args(
                    record,
                    since.as_deref(),
                    until.as_deref(),
                    limit.map(|n| usize::try_from(n).unwrap_or(usize::MAX)),
                    aimdb_client::history::now_ms(),
                )
                .map_err(CliError::InvalidArgument)?;
                record_history(&query, target, format).await
            }
            RecordSubcommand::Set {
                name,
                value,
                dry_run,
            } => set_record(&name, &value, target, dry_run).await,
        }
    }
}

async fn list_records(
    target: Target<'_>,
    format: OutputFormat,
    writable_only: bool,
) -> CliResult<()> {
    let client = target.connect().await?;

    let mut records = client.list_records().await?;

    // Filter to writable only if requested
    if writable_only {
        records.retain(|r| r.writable);
    }

    let output = match format {
        OutputFormat::Table => table::format_records_table(&records),
        OutputFormat::Json => json::format_records_json(&records, true)?,
        OutputFormat::JsonCompact => json::format_records_json(&records, false)?,
        #[cfg(feature = "yaml")]
        OutputFormat::Yaml => serde_yaml::to_string(&records)
            .map_err(|e| anyhow::anyhow!("YAML serialization error: {}", e))?,
    };

    println!("{}", output);
    Ok(())
}

async fn get_record(name: &str, target: Target<'_>, format: OutputFormat) -> CliResult<()> {
    let client = target.connect().await?;

    let sample = client.get_record(name).await?;

    let output = match format {
        // A single record: the pretty value, then when it was written.
        OutputFormat::Table => format!(
            "{}\nts: {} s since instance start",
            serde_json::to_string_pretty(&sample.value)?,
            crate::output::format_ts(sample.stamp())
        ),
        OutputFormat::Json => serde_json::to_string_pretty(&crate::output::stamped_json(&sample))?,
        OutputFormat::JsonCompact => serde_json::to_string(&crate::output::stamped_json(&sample))?,
        #[cfg(feature = "yaml")]
        OutputFormat::Yaml => serde_yaml::to_string(&crate::output::stamped_json(&sample))
            .map_err(|e| anyhow::anyhow!("YAML serialization error: {}", e))?,
    };

    println!("{}", output);
    Ok(())
}

async fn record_history(
    query: &HistoryQuery,
    target: Target<'_>,
    format: OutputFormat,
) -> CliResult<()> {
    let client = target.connect().await?;

    let rows = client.history(query).await?;

    let output = match format {
        OutputFormat::Table => table::format_history_table(&query.pattern, &rows),
        OutputFormat::Json => serde_json::to_string_pretty(&rows)?,
        OutputFormat::JsonCompact => serde_json::to_string(&rows)?,
        #[cfg(feature = "yaml")]
        OutputFormat::Yaml => serde_yaml::to_string(&rows)
            .map_err(|e| anyhow::anyhow!("YAML serialization error: {}", e))?,
    };

    println!("{}", output);
    Ok(())
}

async fn set_record(
    name: &str,
    value_str: &str,
    target: Target<'_>,
    dry_run: bool,
) -> CliResult<()> {
    // Parse JSON value
    let value: serde_json::Value = serde_json::from_str(value_str)
        .map_err(|e| crate::error::CliError::invalid_json(value_str, e))?;

    if dry_run {
        println!("🔍 Dry run mode - would set:");
        println!("  Record: {}", name);
        println!("  Value: {}", serde_json::to_string_pretty(&value)?);
        return Ok(());
    }

    let client = target.connect().await?;

    let result = client.set_record(name, value).await?;

    println!("✅ Successfully set record: {}", name);
    println!();
    println!("Result:");
    println!("{}", serde_json::to_string_pretty(&result)?);

    Ok(())
}
