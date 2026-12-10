//! `aimdb target`: endpoints saved under a name, dialed as `--connect @NAME`.

use aimdb_client::targets::Targets;
use clap::{Args, Subcommand};
use tabled::{builder::Builder, settings::Style};

use crate::error::CliResult;
use crate::output::{json as out_json, OutputFormat};

/// Saved targets: `--connect @NAME` dials the endpoint saved as NAME
#[derive(Debug, Args)]
pub struct TargetCommand {
    #[command(subcommand)]
    pub subcommand: TargetSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum TargetSubcommand {
    /// Save ENDPOINT as NAME, replacing any endpoint saved under it
    Add {
        /// Letters, digits, '.', '_' and '-'
        name: String,
        /// `serial://DEVICE?baud=N`, `unix://PATH`, `tcp://HOST:PORT`, or a
        /// bare socket path
        endpoint: String,
    },
    /// List the saved targets
    List {
        /// Output format
        #[arg(short, long, value_enum, default_value = "table")]
        format: OutputFormat,
    },
    /// Forget a saved target
    #[command(alias = "rm")]
    Remove {
        /// The target's name
        name: String,
    },
}

impl TargetCommand {
    pub async fn execute(self) -> CliResult<()> {
        let mut targets = Targets::load()?;
        match self.subcommand {
            TargetSubcommand::Add { name, endpoint } => {
                let replaced = targets.insert(&name, &endpoint)?;
                targets.save()?;
                match replaced {
                    Some(old) => println!("Updated @{name} (was {old})"),
                    None => println!("Saved @{name}"),
                }
                println!("  Use it: aimdb --connect @{name} record list");
            }
            TargetSubcommand::List { format } => {
                let value = || {
                    serde_json::Value::Object(
                        targets
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.into()))
                            .collect(),
                    )
                };
                let output = match format {
                    OutputFormat::Table => table(&targets),
                    OutputFormat::Json => out_json::format_json_pretty(&value())?,
                    OutputFormat::JsonCompact => out_json::format_json_compact(&value())?,
                    #[cfg(feature = "yaml")]
                    OutputFormat::Yaml => serde_yaml::to_string(&value())
                        .map_err(|e| anyhow::anyhow!("YAML serialization error: {}", e))?,
                };
                println!("{output}");
            }
            TargetSubcommand::Remove { name } => match targets.remove(&name) {
                Some(endpoint) => {
                    targets.save()?;
                    println!("Removed @{name} ({endpoint})");
                }
                None => {
                    return Err(anyhow::anyhow!(
                        "no saved target {name:?} in {}",
                        targets.path().display()
                    )
                    .into())
                }
            },
        }
        Ok(())
    }
}

fn table(targets: &Targets) -> String {
    if targets.is_empty() {
        return format!(
            "No saved targets ({})\n  Add one: aimdb target add board serial:///dev/ttyACM0",
            targets.path().display()
        );
    }
    let mut builder = Builder::default();
    builder.push_record(["Target", "Endpoint"]);
    for (name, endpoint) in targets.iter() {
        builder.push_record([format!("@{name}"), endpoint.to_string()]);
    }
    format!(
        "{}\n{}",
        builder.build().with(Style::modern()),
        targets.path().display()
    )
}
