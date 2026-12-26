//! A small persistent queue: one append-only JSON-lines file.
//!
//! An event leaves the file only after the hub acknowledged its ID, because the
//! MQTT connector does not report delivery. Plain files instead of SQLite keep
//! the native build free of C code.

use phone_contract::PhoneEvent;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Entry {
    Put(PhoneEvent),
    Ack(String),
}

pub struct Outbox {
    file: File,
    pending: Vec<PhoneEvent>,
}

impl Outbox {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut pending: Vec<PhoneEvent> = Vec::new();
        match fs::read(path) {
            Ok(bytes) => {
                for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
                    match serde_json::from_slice(line) {
                        Ok(Entry::Put(e)) => pending.push(e),
                        Ok(Entry::Ack(id)) => pending.retain(|e| e.event_id != id),
                        // A write torn by a crash. `put` had not returned, so
                        // nobody was told this event is safe.
                        Err(_) => continue,
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        // Compact into a new file and swap it in.
        let tmp: PathBuf = path.with_extension("tmp");
        let mut file = File::create(&tmp)?;
        for e in &pending {
            write_line(&mut file, &Entry::Put(e.clone()))?;
        }
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        let file = OpenOptions::new().append(true).open(path)?;
        Ok(Self { file, pending })
    }

    /// On `Ok` the event survives a crash of the process.
    pub fn put(&mut self, event: PhoneEvent) -> io::Result<()> {
        write_line(&mut self.file, &Entry::Put(event.clone()))?;
        self.file.sync_data()?;
        self.pending.push(event);
        Ok(())
    }

    /// Not synced: losing an ack only costs one resend.
    pub fn ack(&mut self, event_id: &str) -> io::Result<()> {
        if self.pending.iter().any(|e| e.event_id == event_id) {
            write_line(&mut self.file, &Entry::Ack(event_id.to_string()))?;
            self.pending.retain(|e| e.event_id != event_id);
        }
        Ok(())
    }

    pub fn pending(&self) -> &[PhoneEvent] {
        &self.pending
    }
}

fn write_line(file: &mut File, entry: &Entry) -> io::Result<()> {
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    file.write_all(&line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phone_contract::EventKind;

    fn event(id: &str, at: u64) -> PhoneEvent {
        PhoneEvent {
            event_id: id.into(),
            household: "h1".into(),
            area: "4020".into(),
            kind: EventKind::ExternalPowerLost,
            observed_at_ms: at,
        }
    }

    fn path() -> PathBuf {
        std::env::temp_dir().join(format!("outbox-{}.jsonl", uuid::Uuid::new_v4()))
    }

    #[test]
    fn keeps_id_and_time_across_restart_and_forgets_acked() {
        let p = path();
        let mut o = Outbox::open(&p).unwrap();
        o.put(event("a", 1)).unwrap();
        o.put(event("b", 2)).unwrap();
        o.ack("a").unwrap();
        drop(o);
        assert_eq!(Outbox::open(&p).unwrap().pending(), &[event("b", 2)]);
    }

    #[test]
    fn a_torn_last_line_is_dropped_and_later_events_survive() {
        let p = path();
        Outbox::open(&p).unwrap().put(event("a", 1)).unwrap();
        let mut f = OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(br#"{"put":{"event_id":"tor"#).unwrap();
        let mut o = Outbox::open(&p).unwrap();
        o.put(event("b", 2)).unwrap();
        drop(o);
        assert_eq!(
            Outbox::open(&p).unwrap().pending(),
            &[event("a", 1), event("b", 2)]
        );
    }
}
