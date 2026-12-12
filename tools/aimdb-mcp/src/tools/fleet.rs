//! One bounded, read-only observation session per MCP server.
use crate::error::{McpError, McpResult};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tokio::sync::Mutex;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout, Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    endpoints: Vec<String>,
    timeout_seconds: Option<u64>,
}

type Contracts = BTreeMap<String, (String, u32)>;

#[derive(Default)]
struct Station {
    failures: u8,
    last: Option<Contracts>,
}

impl Station {
    fn observe(&mut self, endpoint: &str, sample: Option<Contracts>, events: &mut Vec<Value>) {
        let Some(now) = sample else {
            if self.failures == 1 {
                events.push(json!({"endpoint":endpoint,"event":"unreachable"}));
            }
            self.failures = self.failures.saturating_add(1);
            return;
        };
        if self.failures >= 2 {
            events.push(json!({"endpoint":endpoint,"event":"reachable"}));
        }
        self.failures = 0;
        if let Some(old) = &self.last {
            for (key, (name, version)) in &now {
                if let Some((prior, previous)) = old.get(key) {
                    if name != prior || version != previous {
                        events.push(json!({"event":"schema_changed","endpoint":endpoint,
                            "record_key":key,"previous_type":prior,"schema_type":name,
                            "previous_version":previous,"current_version":version}));
                    }
                }
            }
        }
        self.last = Some(now);
    }
}

#[derive(Default)]
pub struct Fleet(BTreeMap<String, Station>);

async fn read(endpoint: &str) -> McpResult<Contracts> {
    let client = super::shared_client(endpoint).await?;
    let records = client
        .lock()
        .await
        .list_records()
        .await
        .map_err(McpError::Client)?;
    Ok(records
        .into_iter()
        .filter_map(|r| Some((r.record_key, (r.schema_type?, r.schema_version?))))
        .collect())
}

pub async fn watch(state: &Mutex<Fleet>, args: Option<Value>) -> McpResult<Value> {
    let request: Request = serde_json::from_value(args.unwrap_or_default())
        .map_err(|e| McpError::InvalidParams(e.to_string()))?;
    let seconds = request.timeout_seconds.unwrap_or(10);
    if !(1..=16).contains(&request.endpoints.len()) || !(2..=30).contains(&seconds) {
        return Err(McpError::InvalidParams(
            "Expected 1–16 endpoints and 2–30 seconds".into(),
        ));
    }
    let mut targets = BTreeMap::new();
    for target in request.endpoints {
        if target.trim().is_empty()
            || targets
                .insert(super::resolve_endpoint(Some(target))?, Station::default())
                .is_some()
        {
            return Err(McpError::InvalidParams(
                "Provide distinct nonempty endpoints".into(),
            ));
        }
    }
    let mut fleet = state
        .try_lock()
        .map_err(|_| McpError::InvalidParams("Watch already active".into()))?;
    let baseline = fleet.0.keys().ne(targets.keys());
    if baseline {
        fleet.0 = targets;
    }
    let mut events = Vec::new();
    let poll = async {
        loop {
            let mut tasks = JoinSet::new();
            for endpoint in fleet.0.keys() {
                let key = endpoint.clone();
                tasks.spawn(async move {
                    let sample = timeout(Duration::from_millis(1500), read(&key))
                        .await
                        .ok()
                        .and_then(Result::ok);
                    (key, sample)
                });
            }
            // Commit complete rounds only. A deadline must not consume an event.
            let mut round = BTreeMap::new();
            while let Some(result) = tasks.join_next().await {
                let (key, sample) = result.map_err(|e| McpError::Internal(e.to_string()))?;
                round.insert(key, sample);
            }
            for (key, sample) in round {
                if let Some(node) = fleet.0.get_mut(&key) {
                    node.observe(&key, sample, &mut events);
                }
            }
            if baseline || !events.is_empty() {
                return Ok::<_, McpError>(());
            }
            sleep(Duration::from_secs(1)).await;
        }
    };
    let status = match timeout(Duration::from_secs(seconds), poll).await {
        Err(_) => "timeout",
        Ok(result) => {
            result?;
            if baseline {
                "baseline"
            } else {
                "changed"
            }
        }
    };
    let stations: Vec<_> = fleet
        .0
        .iter()
        .map(|(endpoint, station)| {
            let reachability = match station.failures {
                0 if station.last.is_some() => "reachable",
                0 | 1 => "unknown",
                _ => "unreachable",
            };
            json!({
                "endpoint": endpoint,
                "status": reachability,
                "last_known_contracts": station.last,
            })
        })
        .collect();
    Ok(json!({"status":status,"events":events,"stations":stations}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn rejects_invalid_requests_before_connecting() {
        for args in [
            json!({"endpoints":[]}),
            json!({"endpoints":["/tmp/a","/tmp/a"]}),
            json!({"endpoints":["/tmp/a"],"timeout_seconds":31}),
            json!({"endpoints":["/tmp/a"],"write":true}),
        ] {
            let state = Mutex::new(Fleet::default());
            assert!(watch(&state, Some(args)).await.is_err());
            assert!(state.lock().await.0.is_empty());
        }
    }

    #[test]
    fn outage_preserves_prior_version_and_emits_once() {
        let mut s = Station::default();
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
            s.observe("alpha", item, &mut events);
        }
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["event"], "unreachable");
        assert_eq!(events[1]["event"], "reachable");
        assert_eq!(events[2]["previous_version"], 1);
        assert_eq!(events[2]["current_version"], 2);
    }

    #[test]
    fn missing_metadata_is_not_a_version() {
        let mut s = Station::default();
        let mut events = vec![];
        for v in [1, 0, 2] {
            let mut map = Contracts::new();
            if v != 0 {
                map.insert("power".into(), ("power_reading".into(), v));
            }
            s.observe("alpha", Some(map), &mut events);
        }
        assert!(events.is_empty());
    }
}
