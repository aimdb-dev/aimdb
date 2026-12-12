//! Poll declared record schemas across a bounded set of AimX endpoints.
use crate::{ClientError, ClientResult, RecordMetadata};
use futures::future::join_all;
use serde::Serialize;
use std::{collections::BTreeMap, future::Future, time::Duration};
use tokio::time::{sleep, timeout};

pub type SchemaSnapshot = BTreeMap<String, (String, u32)>;

/// The most endpoints one watch accepts.
pub const MAX_ENDPOINTS: usize = 16;
/// The `reason` of the error [`InstanceWatch::new`] returns for an endpoint
/// given twice, under any spelling.
pub const DUPLICATE_ENDPOINT: &str = "duplicate watch endpoint";

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Unreachable {
        endpoint: String,
    },
    Reachable {
        endpoint: String,
    },
    SchemaChanged {
        endpoint: String,
        record_key: String,
        previous_type: String,
        schema_type: String,
        previous_version: u32,
        current_version: u32,
    },
}

#[derive(Default)]
struct InstanceState {
    failures: u8,
    last: Option<SchemaSnapshot>,
}

impl InstanceState {
    fn observe(&mut self, endpoint: &str, sample: Option<SchemaSnapshot>, events: &mut Vec<Event>) {
        let Some(now) = sample else {
            if self.failures == 1 {
                events.push(Event::Unreachable {
                    endpoint: endpoint.into(),
                });
            }
            self.failures = self.failures.saturating_add(1);
            return;
        };
        // An endpoint that failed its first read had no known state yet: its
        // first success is a recovery too, though it was never `unreachable`.
        if self.failures >= 2 || (self.failures == 1 && self.last.is_none()) {
            events.push(Event::Reachable {
                endpoint: endpoint.into(),
            });
        }
        self.failures = 0;
        let mut now = now;
        if let Some(old) = &self.last {
            for (key, (name, version)) in &now {
                if let Some((prior, previous)) = old.get(key) {
                    if name != prior || version != previous {
                        events.push(Event::SchemaChanged {
                            endpoint: endpoint.into(),
                            record_key: key.clone(),
                            previous_type: prior.clone(),
                            schema_type: name.clone(),
                            previous_version: *previous,
                            current_version: *version,
                        });
                    }
                }
            }
            // A record read without its contract, or absent for a while, keeps
            // its last known one, so a later version is compared against it.
            for (key, contract) in old {
                now.entry(key.clone()).or_insert_with(|| contract.clone());
            }
        }
        self.last = Some(now);
    }
}

#[derive(Serialize)]
pub struct Instance<'a> {
    pub endpoint: &'a str,
    pub status: &'static str,
    pub last_known_contracts: Option<&'a SchemaSnapshot>,
}

/// One baseline, owned by a CLI invocation or MCP session.
pub struct InstanceWatch {
    states: BTreeMap<String, InstanceState>,
    // Parsed and normalized, so that spellings of one endpoint compare equal.
    targets: Vec<crate::endpoint::ParsedEndpoint>,
    initialized: bool,
}

impl InstanceWatch {
    pub fn new(endpoints: &[String]) -> ClientResult<Self> {
        if !(1..=MAX_ENDPOINTS).contains(&endpoints.len()) {
            return Err(ClientError::unsupported_endpoint(
                "watch instance",
                "expected 1–16 endpoints",
            ));
        }
        let mut states = BTreeMap::new();
        let mut targets = Vec::new();
        for target in endpoints {
            let endpoint = crate::targets::resolve(target)?;
            let mut parsed = crate::endpoint::parse_endpoint(&endpoint)?;
            if parsed.scheme == crate::endpoint::Scheme::Serial {
                parsed
                    .baud
                    .get_or_insert(crate::endpoint::DEFAULT_SERIAL_BAUD);
            }
            if targets.contains(&parsed) {
                return Err(ClientError::unsupported_endpoint(
                    target,
                    DUPLICATE_ENDPOINT,
                ));
            }
            targets.push(parsed);
            states.insert(endpoint, InstanceState::default());
        }
        Ok(Self {
            states,
            targets,
            initialized: false,
        })
    }

    /// Whether both watch the same endpoints, however each one is spelled
    /// (`/tmp/a.sock` and `unix:///tmp/a.sock`, a saved `@name`, a default baud).
    pub fn same_targets(&self, other: &Self) -> bool {
        self.targets.len() == other.targets.len()
            && self.targets.iter().all(|t| other.targets.contains(t))
    }

    pub fn initialized(&self) -> bool {
        self.initialized
    }

    pub fn instances(&self) -> Vec<Instance<'_>> {
        self.states
            .iter()
            .map(|(endpoint, state)| Instance {
                endpoint,
                status: match state.failures {
                    0 if state.last.is_some() => "reachable",
                    0 | 1 => "unknown",
                    _ => "unreachable",
                },
                last_known_contracts: state.last.as_ref(),
            })
            .collect()
    }

    /// Return after the baseline round or the next change. Callers may cancel
    /// at a deadline. Only complete rounds advance the baseline.
    pub async fn wait<F, Fut>(&mut self, read: F) -> Vec<Event>
    where
        F: Fn(String) -> Fut,
        Fut: Future<Output = Option<Vec<RecordMetadata>>>,
    {
        loop {
            let round = join_all(self.states.keys().map(|key| {
                let request = read(key.clone());
                async move {
                    let records = timeout(Duration::from_millis(1500), request).await.ok()??;
                    Some(
                        records
                            .into_iter()
                            .filter_map(|r| {
                                Some((r.record_key, (r.schema_type?, r.schema_version?)))
                            })
                            .collect(),
                    )
                }
            }))
            .await;
            let mut events = Vec::new();
            for ((endpoint, state), sample) in self.states.iter_mut().zip(round) {
                state.observe(endpoint, sample, &mut events);
            }
            if !self.initialized || !events.is_empty() {
                self.initialized = true;
                return events;
            }
            sleep(Duration::from_secs(1)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn unchanged_times_out_and_partial_round_is_discarded() {
        let mut watch = InstanceWatch::new(&["a".into(), "b".into()]).unwrap();
        assert!(watch.wait(|_| async { Some(vec![]) }).await.is_empty());
        assert!(timeout(
            Duration::from_secs(3),
            watch.wait(|_| async { Some(vec![]) })
        )
        .await
        .is_err());
        assert!(timeout(
            Duration::from_secs(1),
            watch.wait(|key| async move {
                if key == "b" {
                    std::future::pending::<()>().await;
                }
                None
            })
        )
        .await
        .is_err());
        assert!(watch.instances().iter().all(|i| i.status == "reachable"));
    }

    #[test]
    fn unchanged_restart_only_reports_recovery() {
        let mut state = InstanceState::default();
        let mut events = vec![];
        let sample = Some(BTreeMap::from([("power".into(), ("reading".into(), 1))]));
        for item in [sample.clone(), None, None, sample] {
            state.observe("a", item, &mut events);
        }
        assert!(matches!(
            events.as_slice(),
            [Event::Unreachable { .. }, Event::Reachable { .. }]
        ));
    }
    #[test]
    fn outage_preserves_prior_version_and_emits_once() {
        let mut state = InstanceState::default();
        let mut events = vec![];
        let sample = |v| {
            Some(BTreeMap::from([(
                "power".into(),
                ("power_reading".into(), v),
            )]))
        };
        for item in [
            sample(1),
            None,
            sample(1),
            None,
            None,
            None,
            sample(2),
            sample(2),
        ] {
            state.observe("alpha", item, &mut events);
        }
        assert_eq!(events.len(), 3);
        let events = serde_json::to_value(events).unwrap();
        assert_eq!(events[0]["event"], "unreachable");
        assert_eq!(events[1]["event"], "reachable");
        assert_eq!(events[2]["previous_version"], 1);
        assert_eq!(events[2]["current_version"], 2);
    }

    #[test]
    fn missing_metadata_keeps_the_last_known_contract() {
        let mut state = InstanceState::default();
        let mut events = vec![];
        // v1, then read without a contract (or without the record), then v2.
        for v in [1, 0, 0, 2] {
            let mut map = SchemaSnapshot::new();
            if v != 0 {
                map.insert("power".into(), ("power_reading".into(), v));
            }
            state.observe("alpha", Some(map), &mut events);
            assert_eq!(state.last.as_ref().unwrap()["power"].1, v.max(1));
        }
        let events = serde_json::to_value(events).unwrap();
        assert_eq!(events.as_array().unwrap().len(), 1, "{events}");
        assert_eq!(events[0]["event"], "schema_changed");
        assert_eq!(events[0]["previous_version"], 1);
        assert_eq!(events[0]["current_version"], 2);
    }

    #[test]
    fn first_success_after_a_failed_baseline_is_reachable() {
        let mut state = InstanceState::default();
        let mut events = vec![];
        let sample = Some(BTreeMap::from([("power".into(), ("reading".into(), 1))]));
        for item in [None, sample.clone(), None, sample] {
            state.observe("a", item, &mut events);
        }
        // The later single failed read is a blip, not an outage.
        assert!(matches!(events.as_slice(), [Event::Reachable { .. }]));
    }

    #[test]
    fn spellings_of_one_endpoint_are_the_same_targets() {
        let a = InstanceWatch::new(&["/tmp/a.sock".into(), "serial:///dev/ttyX".into()]).unwrap();
        let b = InstanceWatch::new(&[
            "serial:///dev/ttyX?baud=115200".into(),
            "unix:///tmp/a.sock".into(),
        ])
        .unwrap();
        assert!(a.same_targets(&b));
        let c = InstanceWatch::new(&["/tmp/a.sock".into()]).unwrap();
        assert!(!a.same_targets(&c));
    }
}
