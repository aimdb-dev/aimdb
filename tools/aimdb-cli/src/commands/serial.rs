//! `aimdb serial`: the serial ports a board could be on.

use std::time::Duration;

use aimdb_client::endpoint::DEFAULT_SERIAL_BAUD;
use aimdb_client::serial::{self, PortKind, ProbeOutcome, SerialPortCandidate};
use clap::{Args, Subcommand};
use serde_json::json;
use tabled::{builder::Builder, settings::Style};

use crate::error::CliResult;
use crate::output::{json as out_json, OutputFormat};

/// Serial ports on this host
#[derive(Debug, Args)]
pub struct SerialCommand {
    #[command(subcommand)]
    pub subcommand: SerialSubcommand,
}

#[derive(Debug, Subcommand)]
pub enum SerialSubcommand {
    /// List serial ports a board could be on: USB ports, with their USB IDs
    List {
        /// Also list ports that are not USB (built-in UARTs, Bluetooth)
        #[arg(long)]
        all: bool,

        /// Ask each listed port for an AimX server. Opens the port and writes
        /// one `hello`; opening can reset a board wired to reset on DTR. Ports
        /// another program holds are reported, not touched.
        #[arg(long)]
        probe: bool,

        /// Baud to probe at
        #[arg(long, default_value_t = DEFAULT_SERIAL_BAUD, requires = "probe")]
        baud: u32,

        /// Milliseconds to wait for each port's answer
        #[arg(long, value_name = "MS", default_value_t = 1500, requires = "probe")]
        probe_timeout: u64,

        /// Output format
        #[arg(short, long, value_enum, default_value = "table")]
        format: OutputFormat,
    },
}

impl SerialCommand {
    pub async fn execute(self) -> CliResult<()> {
        match self.subcommand {
            SerialSubcommand::List {
                all,
                probe,
                baud,
                probe_timeout,
                format,
            } => {
                let ports = serial::list_ports(all)?;
                let mut probes = Vec::new();
                if probe {
                    // One at a time: probing writes to each port, and a slow
                    // answer from one must not be mistaken for another's.
                    let timeout = Duration::from_millis(probe_timeout);
                    for port in &ports {
                        probes.push(serial::probe(&port.path, baud, timeout).await);
                    }
                }
                let rows: Vec<Row> = ports
                    .iter()
                    .enumerate()
                    .map(|(i, port)| Row {
                        port,
                        probe: probes.get(i),
                    })
                    .collect();
                let output = match format {
                    OutputFormat::Table => table(&rows, all, probe, baud),
                    OutputFormat::Json => out_json::format_json_pretty(&value(&rows, baud))?,
                    OutputFormat::JsonCompact => {
                        out_json::format_json_compact(&value(&rows, baud))?
                    }
                    #[cfg(feature = "yaml")]
                    OutputFormat::Yaml => serde_yaml::to_string(&value(&rows, baud))
                        .map_err(|e| anyhow::anyhow!("YAML serialization error: {}", e))?,
                };
                println!("{output}");
                Ok(())
            }
        }
    }
}

struct Row<'a> {
    port: &'a SerialPortCandidate,
    probe: Option<&'a ProbeOutcome>,
}

const UNSET: &str = "–";

fn table(rows: &[Row<'_>], all: bool, probed: bool, baud: u32) -> String {
    if rows.is_empty() {
        return if all {
            "No serial ports found".to_string()
        } else {
            "No USB serial ports found (--all lists the others)".to_string()
        };
    }
    let mut builder = Builder::default();
    let mut header = vec!["Port", "Kind", "USB ID", "Description", "Serial No."];
    if probed {
        header.push("AimDB");
    }
    builder.push_record(header);
    for row in rows {
        let port = row.port;
        let mut record = vec![
            port.path.clone(),
            port.kind.as_str().to_string(),
            port.usb_id().unwrap_or_else(|| UNSET.into()),
            port.description().unwrap_or_else(|| UNSET.into()),
            port.serial_number.clone().unwrap_or_else(|| UNSET.into()),
        ];
        if let Some(probe) = row.probe {
            record.push(match probe {
                ProbeOutcome::Instance(w) => match &w.instance_name {
                    Some(name) => format!("{name} ({}, AimX {})", w.server, w.version),
                    None => format!("{} (AimX {})", w.server, w.version),
                },
                ProbeOutcome::NoAnswer => "no answer".into(),
                ProbeOutcome::Unavailable(_) => "unavailable".into(),
            });
        }
        builder.push_record(record);
    }
    let mut out = builder.build().with(Style::modern()).to_string();

    // Why a port was unavailable is too long for a cell.
    for row in rows {
        if let Some(ProbeOutcome::Unavailable(why)) = row.probe {
            out.push_str(&format!("\n{}: {why}", row.port.path));
        }
    }
    let example = rows
        .iter()
        .find(|r| matches!(r.probe, Some(ProbeOutcome::Instance(_))))
        .or_else(|| rows.iter().find(|r| r.port.kind == PortKind::Usb))
        .unwrap_or(&rows[0])
        .port
        .endpoint(baud);
    out.push_str(&format!(
        "\n\nConnect:  aimdb --connect {example} record list\nSave it:  aimdb target add board {example}   (then --connect @board)"
    ));
    out
}

fn value(rows: &[Row<'_>], baud: u32) -> serde_json::Value {
    rows.iter()
        .map(|row| {
            let p = row.port;
            let mut v = json!({
                "path": p.path,
                "endpoint": p.endpoint(baud),
                "kind": p.kind.as_str(),
                "usb_id": p.usb_id(),
                "vid": p.vid,
                "pid": p.pid,
                "serial_number": p.serial_number,
                "manufacturer": p.manufacturer,
                "product": p.product,
            });
            if let Some(probe) = row.probe {
                v["probe"] = probe_value(probe);
            }
            v
        })
        .collect()
}

fn probe_value(probe: &ProbeOutcome) -> serde_json::Value {
    match probe {
        ProbeOutcome::Instance(w) => json!({
            "status": "running",
            "server_version": w.server,
            "protocol_version": w.version,
            "name": w.instance_name,
        }),
        ProbeOutcome::NoAnswer => json!({ "status": "no_answer" }),
        ProbeOutcome::Unavailable(why) => json!({ "status": "unavailable", "reason": why }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb_port() -> SerialPortCandidate {
        SerialPortCandidate {
            path: "/dev/ttyACM0".into(),
            kind: PortKind::Usb,
            vid: Some(0x0483),
            pid: Some(0x374e),
            serial_number: Some("0027".into()),
            manufacturer: Some("STMicroelectronics".into()),
            product: Some("STLINK-V3".into()),
        }
    }

    #[test]
    fn json_rows_carry_the_endpoint_and_usb_identity() {
        let port = usb_port();
        let v = value(
            &[Row {
                port: &port,
                probe: None,
            }],
            9600,
        );
        assert_eq!(v[0]["endpoint"], "serial:///dev/ttyACM0?baud=9600");
        assert_eq!(v[0]["vid"], 0x0483);
        assert!(v[0].get("probe").is_none());

        let probe = ProbeOutcome::Unavailable("in use".into());
        let v = value(
            &[Row {
                port: &port,
                probe: Some(&probe),
            }],
            115_200,
        );
        assert_eq!(v[0]["probe"]["status"], "unavailable");
        assert_eq!(v[0]["probe"]["reason"], "in use");
    }

    #[test]
    fn the_table_explains_unavailable_ports_and_how_to_connect() {
        let port = usb_port();
        let probe = ProbeOutcome::Unavailable("in use by another program".into());
        let out = table(
            &[Row {
                port: &port,
                probe: Some(&probe),
            }],
            false,
            true,
            115_200,
        );
        assert!(out.contains("0483:374e"), "{out}");
        assert!(
            out.contains("/dev/ttyACM0: in use by another program"),
            "{out}"
        );
        assert!(
            out.contains("aimdb --connect serial:///dev/ttyACM0 record list"),
            "{out}"
        );
    }

    #[test]
    fn an_empty_list_says_how_to_widen_it() {
        assert!(table(&[], false, false, 115_200).contains("--all"));
    }
}
