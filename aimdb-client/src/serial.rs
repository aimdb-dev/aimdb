//! Serial ports on this host: list the candidates, probe one for an AimX peer,
//! and explain why one would not open.
//!
//! Listing never opens a port. [`probe`] does, so it is something a caller asks
//! for explicitly: it writes one `hello` frame, and opening a port can reset
//! a board that wires DTR to its reset line. A port another program holds is
//! left alone, because ports open exclusively and the open fails instead.

use std::time::Duration;

use crate::endpoint::DEFAULT_SERIAL_BAUD;
use crate::engine::AimxConnection;
use crate::error::ClientError;
use crate::protocol::WelcomeMessage;

/// How a serial port is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortKind {
    /// A USB device: a board's own USB, a debug probe's virtual COM port, a
    /// USB-UART adapter.
    Usb,
    /// A PCI serial card or a built-in UART.
    Pci,
    /// A Bluetooth serial profile.
    Bluetooth,
    /// The OS did not say.
    Unknown,
}

impl PortKind {
    /// Lowercase name, as the CLI and the MCP server print it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::Pci => "pci",
            Self::Bluetooth => "bluetooth",
            Self::Unknown => "unknown",
        }
    }
}

/// A serial port the OS reports, with whatever USB identity it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialPortCandidate {
    /// The device to open: `/dev/ttyACM0`, `/dev/cu.usbmodem1103`, `COM3`.
    pub path: String,
    /// How the port is attached.
    pub kind: PortKind,
    /// USB vendor ID.
    pub vid: Option<u16>,
    /// USB product ID.
    pub pid: Option<u16>,
    /// USB serial number.
    pub serial_number: Option<String>,
    /// USB manufacturer string.
    pub manufacturer: Option<String>,
    /// USB product string.
    pub product: Option<String>,
}

impl SerialPortCandidate {
    /// `vid:pid` in lowercase hex (`0483:374e`), for USB ports.
    pub fn usb_id(&self) -> Option<String> {
        Some(format!("{:04x}:{:04x}", self.vid?, self.pid?))
    }

    /// Manufacturer and product, as far as the device names them.
    pub fn description(&self) -> Option<String> {
        let parts: Vec<&str> = [self.manufacturer.as_deref(), self.product.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// The endpoint that dials this port, at `baud` (omitted when it is the
    /// default).
    pub fn endpoint(&self, baud: u32) -> String {
        serial_endpoint(&self.path, baud)
    }
}

/// `serial://PATH`, with `?baud=N` unless `baud` is the default.
pub fn serial_endpoint(path: &str, baud: u32) -> String {
    if baud == DEFAULT_SERIAL_BAUD {
        format!("serial://{path}")
    } else {
        format!("serial://{path}?baud={baud}")
    }
}

/// The serial ports on this host, sorted by path.
///
/// Only USB ports unless `all`: they are where boards show up, while the rest
/// are mostly built-in UARTs (Linux lists `ttyS0`–`ttyS31` whether or not
/// anything is wired) and Bluetooth profiles, which can block when opened.
/// On macOS each device has a `/dev/tty.*` and a `/dev/cu.*` node; only the
/// `cu.*` one is listed, since opening `tty.*` waits for carrier detect.
pub fn list_ports(all: bool) -> Result<Vec<SerialPortCandidate>, ClientError> {
    let ports = available_ports()?;
    let mut candidates: Vec<SerialPortCandidate> = ports
        .into_iter()
        .map(candidate)
        .filter(|c| all || c.kind == PortKind::Usb)
        .collect();
    drop_dialin_nodes(&mut candidates);
    candidates.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(candidates)
}

fn available_ports() -> Result<Vec<tokio_serial::SerialPortInfo>, ClientError> {
    // Without libudev, `serialport` scans `/sys/class/tty` and panics if it is
    // missing (a container without sysfs). No sysfs, no ports to list.
    #[cfg(target_os = "linux")]
    if !std::path::Path::new("/sys/class/tty").is_dir() {
        return Ok(Vec::new());
    }
    tokio_serial::available_ports()
        .map_err(|e| ClientError::Other(anyhow::anyhow!("could not list serial ports: {e}")))
}

fn candidate(info: tokio_serial::SerialPortInfo) -> SerialPortCandidate {
    use tokio_serial::SerialPortType as T;
    let (kind, usb) = match info.port_type {
        T::UsbPort(usb) => (PortKind::Usb, Some(usb)),
        T::PciPort => (PortKind::Pci, None),
        T::BluetoothPort => (PortKind::Bluetooth, None),
        T::Unknown => (PortKind::Unknown, None),
    };
    SerialPortCandidate {
        path: info.port_name,
        kind,
        vid: usb.as_ref().map(|u| u.vid),
        pid: usb.as_ref().map(|u| u.pid),
        serial_number: usb.as_ref().and_then(|u| u.serial_number.clone()),
        manufacturer: usb.as_ref().and_then(|u| u.manufacturer.clone()),
        product: usb.and_then(|u| u.product),
    }
}

/// Drop each macOS `/dev/tty.X` whose `/dev/cu.X` twin is listed too.
fn drop_dialin_nodes(candidates: &mut Vec<SerialPortCandidate>) {
    let callouts: std::collections::HashSet<String> = candidates
        .iter()
        .filter_map(|c| c.path.strip_prefix("/dev/cu.").map(str::to_string))
        .collect();
    candidates.retain(|c| {
        c.path
            .strip_prefix("/dev/tty.")
            .is_none_or(|name| !callouts.contains(name))
    });
}

/// What [`probe`] found on a port.
#[derive(Debug, Clone)]
pub enum ProbeOutcome {
    /// An AimX server answered the `hello`.
    Instance(WelcomeMessage),
    /// The port opened, but nothing answered in time: not an AimX peer, a
    /// different baud, or a board still booting.
    NoAnswer,
    /// The port could not be opened: in use, no permission, gone.
    Unavailable(String),
}

/// Open `path` at `baud`, send `hello`, and wait up to `timeout` for a
/// `welcome`. The port is closed again before this returns.
///
/// This writes to the port, so call it only for ports the user asked to
/// probe. See the module docs.
pub async fn probe(path: &str, baud: u32, timeout: Duration) -> ProbeOutcome {
    let endpoint = serial_endpoint(path, baud);
    match AimxConnection::connect_with_timeout(&endpoint, timeout).await {
        Ok(conn) => ProbeOutcome::Instance(conn.server_info().clone()),
        Err(_) => match open_failure(path, baud).await {
            Some(reason) => ProbeOutcome::Unavailable(reason),
            None => ProbeOutcome::NoAnswer,
        },
    }
}

/// Why `path` will not open, with what to do about it, or `None` if it opens.
///
/// The session engine reports a failed dial only as "could not reach", so a
/// failed serial connect opens the port once more here to learn the cause.
/// When the port does open, it is closed straight away.
pub async fn open_failure(path: &str, baud: u32) -> Option<String> {
    let path = path.to_string();
    tokio::task::spawn_blocking(move || {
        let err = tokio_serial::new(&path, baud).open().err()?;
        Some(explain_open_error(&path, &err))
    })
    .await
    .ok()
    .flatten()
}

/// Turn an open error into a sentence that says what to do.
fn explain_open_error(path: &str, err: &tokio_serial::Error) -> String {
    use std::io::ErrorKind as Io;
    use tokio_serial::ErrorKind as K;
    #[cfg(unix)]
    let exists = std::path::Path::new(path).exists();
    match err.kind() {
        K::Io(Io::NotFound) => not_found(path),
        K::Io(Io::PermissionDenied) => permission_denied(path),
        // POSIX: EBUSY from the exclusive-open ioctl; the flock that follows it
        // fails with EWOULDBLOCK.
        #[cfg(unix)]
        K::NoDevice | K::Io(Io::WouldBlock) if exists => in_use(path),
        // Windows maps "not found" and "access denied" both to `NoDevice`, and
        // a COM port someone else holds is "access denied".
        #[cfg(windows)]
        K::NoDevice => format!(
            "{path} could not be opened: {err}. If the port exists, another program holds it \
             (a serial monitor, another `aimdb`, an MCP server); close it. \
             Run `aimdb serial list` to see the ports"
        ),
        #[cfg(unix)]
        K::NoDevice if !exists => not_found(path),
        _ => format!("{path} could not be opened: {err}"),
    }
}

fn not_found(path: &str) -> String {
    format!(
        "{path} does not exist; the board may be unplugged or have come back under another \
         name. Run `aimdb serial list` to see the ports"
    )
}

#[cfg(unix)]
fn in_use(path: &str) -> String {
    format!(
        "{path} is in use by another program (a serial monitor, another `aimdb`, an MCP server). \
         Close it and retry; `lsof {path}` shows who holds it"
    )
}

fn permission_denied(path: &str) -> String {
    if cfg!(target_os = "linux") {
        format!(
            "permission denied opening {path}. Add your user to the group that owns it \
             (`ls -l {path}`; usually `dialout`, `uucp` on Arch): \
             `sudo usermod -aG dialout $USER`, then log out and back in"
        )
    } else {
        format!("permission denied opening {path}")
    }
}

/// The reason a serial connect failed, for an endpoint that dialed
/// `serial://PATH`: why the port would not open, or, if it opens, that
/// nothing answered.
pub(crate) async fn explain_connect_failure(path: &str, baud: u32, reason: &str) -> String {
    match open_failure(path, baud).await {
        Some(why) => why,
        None => format!(
            "{reason}; {path} opens, but no AimX server answered at {baud} baud. Check that the \
             firmware serves AimX on this port, that the baud matches (`?baud=N`), and that the \
             board has finished booting"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(path: &str, kind: PortKind) -> SerialPortCandidate {
        SerialPortCandidate {
            path: path.to_string(),
            kind,
            vid: None,
            pid: None,
            serial_number: None,
            manufacturer: None,
            product: None,
        }
    }

    #[test]
    fn a_dialin_node_with_a_callout_twin_is_dropped() {
        let mut ports = vec![
            port("/dev/tty.usbmodem1103", PortKind::Usb),
            port("/dev/cu.usbmodem1103", PortKind::Usb),
            port("/dev/tty.lonely", PortKind::Usb),
            port("/dev/ttyACM0", PortKind::Usb),
        ];
        drop_dialin_nodes(&mut ports);
        let paths: Vec<_> = ports.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            paths,
            ["/dev/cu.usbmodem1103", "/dev/tty.lonely", "/dev/ttyACM0"]
        );
    }

    #[test]
    fn usb_identity_is_formatted_as_hex_and_text() {
        let mut p = port("/dev/ttyACM0", PortKind::Usb);
        assert_eq!(p.usb_id(), None);
        assert_eq!(p.description(), None);
        p.vid = Some(0x0483);
        p.pid = Some(0x374e);
        p.manufacturer = Some("STMicroelectronics".into());
        p.product = Some(" STLINK-V3 ".into());
        assert_eq!(p.usb_id().as_deref(), Some("0483:374e"));
        assert_eq!(
            p.description().as_deref(),
            Some("STMicroelectronics STLINK-V3")
        );
    }

    #[test]
    fn the_default_baud_is_left_out_of_the_endpoint() {
        assert_eq!(
            serial_endpoint("/dev/ttyACM0", 115_200),
            "serial:///dev/ttyACM0"
        );
        assert_eq!(serial_endpoint("COM3", 9600), "serial://COM3?baud=9600");
    }

    #[tokio::test]
    async fn a_missing_port_is_explained() {
        let why = open_failure("/dev/aimdb-no-such-port", 115_200)
            .await
            .expect("a missing port fails to open");
        assert!(why.contains("aimdb serial list"), "{why}");
    }

    #[tokio::test]
    async fn probing_a_missing_port_reports_it_unavailable() {
        let outcome = probe(
            "/dev/aimdb-no-such-port",
            115_200,
            Duration::from_millis(200),
        )
        .await;
        assert!(
            matches!(outcome, ProbeOutcome::Unavailable(_)),
            "{outcome:?}"
        );
    }

    #[test]
    fn listing_ports_does_not_fail() {
        // Whatever this host has, listing it opens nothing and does not error.
        list_ports(true).expect("list ports");
    }
}
