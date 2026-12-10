//! Dependency graph for AimDB record topology
//!
//! This module provides the `DependencyGraph` and related types that represent
//! the entire database topology — sources, links, transforms, taps, and their
//! relationships.
//!
//! The graph is constructed once during `build()` and is immutable thereafter.
//! It enables:
//! - Build-time validation (cycle detection, missing inputs; input types are
//!   checked by `AimDbBuilder::build()` against the record registry)
//! - Spawn ordering (topological sort)
//! - Runtime introspection (AimX protocol, MCP tools, CLI)

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

// ============================================================================
// Record Origin
// ============================================================================

/// How a record gets its values — part of the dependency graph.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum RecordOrigin {
    /// Autonomous producer via `.source()`
    Source,
    /// Inbound connector via `.link_from()`
    Link { protocol: String, address: String },
    /// Single-input reactive derivation via `.transform()`
    Transform { input: String },
    /// Multi-input reactive join via `.transform_join()`
    TransformJoin { inputs: Vec<String> },
    /// No registered producer (writable via `record.set` / `db.produce()`)
    Passive,
}

impl RecordOrigin {
    pub(crate) fn transform(mut inputs: Vec<String>) -> Self {
        if inputs.len() == 1 {
            Self::Transform {
                input: inputs.remove(0),
            }
        } else {
            Self::TransformJoin { inputs }
        }
    }

    /// Trigger inputs of the writer, in declaration order.
    fn triggers(&self) -> &[String] {
        match self {
            Self::Transform { input } => core::slice::from_ref(input),
            Self::TransformJoin { inputs } => inputs,
            _ => &[],
        }
    }
}

// ============================================================================
// Schema
// ============================================================================

/// The data-contract schema a record carries, set while it is configured
/// (`RecordRegistrar::schema`; `aimdb-data-contracts` fills it from
/// `SchemaType`).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SchemaInfo {
    /// Schema name (e.g. "temperature")
    pub name: String,
    /// Schema version
    pub version: u32,
}

// ============================================================================
// Graph Node
// ============================================================================

/// Metadata for one node in the dependency graph.
#[derive(Clone, Debug)]
pub struct GraphNode {
    /// Record key (e.g. "temp.vienna")
    pub key: String,
    /// Registered stages in declaration order.
    pub stages: Vec<GraphStage>,
    /// Buffer type ("spmc_ring", "single_latest", "mailbox", "none")
    pub buffer_type: String,
    /// Buffer capacity (None for unbounded or non-ring buffers)
    pub buffer_capacity: Option<usize>,
    /// Whether an outbound link is configured; `!outbound_links.is_empty()`,
    /// kept for peers that read only this flag.
    pub has_outbound_link: bool,
    /// The address of each outbound link (e.g. "mqtt://plant/boiler/flow_avg")
    pub outbound_links: Vec<String>,
    /// The schema the record carries, if one was set
    pub schema: Option<SchemaInfo>,
}

/// Inputs sampled by one writer or observer. The writer origin owns its
/// trigger keys. A tap always has the enclosing record as its sole trigger.
#[derive(Clone, Debug)]
pub struct GraphStage {
    pub role: StageRole,
    pub sampled: Vec<String>,
}

#[derive(Clone, Debug)]
/// Determines the trigger inputs and output of a stage on its owning record.
pub enum StageRole {
    Writer(RecordOrigin),
    Tap,
}

/// Resolved endpoints of a registered stage. Writer output and tap index
/// are derived from ownership and registration order.
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct StageView<'a> {
    pub triggers: &'a [String],
    pub sampled: &'a [String],
    pub output: Option<&'a str>,
    pub tap_index: Option<usize>,
}

impl GraphNode {
    fn writer(&self) -> Option<(&RecordOrigin, &[String])> {
        self.stages.iter().find_map(|stage| match &stage.role {
            StageRole::Writer(origin) => Some((origin, stage.sampled.as_slice())),
            StageRole::Tap => None,
        })
    }

    /// The record's writer origin, or passive for a record with observers only.
    pub fn origin(&self) -> &RecordOrigin {
        self.writer()
            .map_or(&RecordOrigin::Passive, |(origin, _)| origin)
    }

    /// Sampled inputs of the writer, also exposed as `shared` on the wire.
    pub fn shared(&self) -> &[String] {
        self.writer().map_or(&[], |(_, sampled)| sampled)
    }

    /// Number of registered observers, including observers without sampled reads.
    pub fn tap_count(&self) -> usize {
        self.stages
            .iter()
            .filter(|s| matches!(s.role, StageRole::Tap))
            .count()
    }

    /// Resolve stage endpoints, numbering taps in callback registration order.
    pub fn stage_views(&self) -> impl Iterator<Item = StageView<'_>> {
        let mut next_index = 0;
        self.stages.iter().map(move |stage| match &stage.role {
            StageRole::Writer(origin) => StageView {
                triggers: origin.triggers(),
                sampled: &stage.sampled,
                output: Some(&self.key),
                tap_index: None,
            },
            StageRole::Tap => {
                let index = next_index;
                next_index += 1;
                StageView {
                    triggers: core::slice::from_ref(&self.key),
                    sampled: &stage.sampled,
                    output: None,
                    tap_index: Some(index),
                }
            }
        })
    }
}

// Existing graph clients also read origin, tap_count and shared directly.
#[cfg(feature = "serde")]
impl serde::Serialize for GraphNode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut node = serializer.serialize_struct("GraphNode", 10)?;
        node.serialize_field("key", &self.key)?;
        node.serialize_field("origin", self.origin())?;
        node.serialize_field("buffer_type", &self.buffer_type)?;
        node.serialize_field("buffer_capacity", &self.buffer_capacity)?;
        node.serialize_field("tap_count", &self.tap_count())?;
        node.serialize_field("has_outbound_link", &self.has_outbound_link)?;
        node.serialize_field("outbound_links", &self.outbound_links)?;
        node.serialize_field("schema", &self.schema)?;
        node.serialize_field("shared", self.shared())?;
        node.serialize_field("stages", &self.stage_views().collect::<Vec<_>>())?;
        node.end()
    }
}

// ============================================================================
// Graph Edge
// ============================================================================

/// One directed edge in the dependency graph.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct GraphEdge {
    /// Source record key (None for external origins like source/link)
    pub from: Option<String>,
    /// Target record key (None for side-effects like taps/link_out)
    pub to: Option<String>,
    /// Classification of this edge
    pub edge_type: EdgeType,
}

/// Classification of a dependency graph edge.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum EdgeType {
    Source,
    Link {
        protocol: String,
    },
    Transform,
    TransformJoin,
    Tap {
        index: usize,
    },
    LinkOut {
        protocol: String,
    },
    /// A `.shared()` read: from the record read to the record whose
    /// source or transform reads it. Not a trigger and not part of the start order.
    Shared,
    /// Sampled input to a tap. The side effect has no output record;
    /// `record` and `index` identify the same observer as its trigger edge.
    TapShared {
        record: String,
        index: usize,
    },
}

// ============================================================================
// Read skew
// ============================================================================

/// A stage that reads two records derived from a common record; see
/// [`DependencyGraph::read_skew_risks`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadSkewRisk {
    /// The record key for a writer, or the record key and tap index for an observer.
    pub stage: String,
    /// The two records it reads, in the order the stage declares them:
    /// trigger inputs first, then `.shared()` reads.
    pub reads: (String, String),
    /// The records both derive from, in start order: the first is the
    /// common root. It may be one of `reads`, when one derives from the
    /// other.
    pub common: Vec<String>,
    /// Whether at least one of the two is a `.shared()` read. `build()`
    /// rejects those; a join over trigger inputs alone is logged as a
    /// warning.
    pub via_shared: bool,
}

impl core::fmt::Display for ReadSkewRisk {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (a, b) = &self.reads;
        let root = &self.common[0];
        write!(
            f,
            "reads '{a}' and '{b}', both derived from '{root}': they can come from \
             different writes of '{root}' (read skew). Read one record that holds \
             both values, derived from '{root}'"
        )
    }
}

// ============================================================================
// Dependency Graph
// ============================================================================

/// The dependency graph, constructed once during `build()` and immutable thereafter.
#[derive(Clone, Debug)]
pub struct DependencyGraph {
    /// All nodes indexed by record key.
    pub nodes: Vec<GraphNode>,
    /// All edges (both internal and external).
    pub edges: Vec<GraphEdge>,
    /// Topological order of record keys (transforms come after their inputs).
    pub topo_order: Vec<String>,
}

/// SplitMix64: a few lines of seeded PRNG for
/// [`DependencyGraph::build_and_validate_seeded`]. Not for anything that needs
/// real randomness.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// An index in `0..len` (`len > 0`).
    fn below(&mut self, len: usize) -> usize {
        ((u128::from(self.next()) * len as u128) >> 64) as usize
    }
}

impl DependencyGraph {
    /// Construct and validate the dependency graph from registered records.
    ///
    /// This builds a complete `DependencyGraph` with nodes, edges, and topological order.
    /// The graph is immutable after construction and can be used for introspection.
    ///
    /// # Arguments
    /// * `nodes` - One [`GraphNode`] per registered record (origin, buffer, etc.)
    ///
    /// # Returns
    /// * `Ok(DependencyGraph)` - The complete, validated graph
    /// * `Err(DbError::TransformInputNotFound)` - If a transform references a missing record
    /// * `Err(DbError::CyclicDependency)` - If the transform edges form a cycle
    pub fn build_and_validate(nodes: Vec<GraphNode>) -> crate::DbResult<Self> {
        Self::build_and_validate_seeded(nodes, None)
    }

    /// [`build_and_validate`](Self::build_and_validate), with a seed that
    /// permutes the start order.
    ///
    /// Without a seed, records ready at once are taken in registration order.
    /// With one, the next record is drawn from all ready records by a seeded
    /// PRNG, so different seeds explore different valid orders and the same
    /// seed replays one. Either way every record comes after its inputs.
    pub fn build_and_validate_seeded(
        nodes: Vec<GraphNode>,
        seed: Option<u64>,
    ) -> crate::DbResult<Self> {
        use alloc::collections::VecDeque;

        // Everything in this block borrows `nodes` (&str keys); scoping it
        // lets `nodes` move into the returned graph afterwards.
        let (topo_order, edges) = {
            // Build set of all keys for validation
            let all_keys: hashbrown::HashSet<&str> =
                nodes.iter().map(|info| info.key.as_str()).collect();

            // Record ancestry has a unique writer, even when a node is
            // constructed through the public graph API.
            for node in &nodes {
                if node
                    .stages
                    .iter()
                    .filter(|s| matches!(s.role, StageRole::Writer(_)))
                    .nth(1)
                    .is_some()
                {
                    return Err(crate::DbError::InvalidConfiguration {
                        errors: alloc::vec![crate::error::ConfigError::new(
                            &node.key,
                            None,
                            "multiple writer stages"
                        )],
                    });
                }
            }

            // Extract transform inputs for validation and edge construction
            let transform_inputs = || {
                nodes
                    .iter()
                    .map(|node| (node.key.as_str(), node.origin().triggers()))
            };

            // Validate: check all transform input keys exist
            for (output_key, input_keys) in transform_inputs() {
                for input_key in input_keys {
                    if !all_keys.contains(input_key.as_str()) {
                        return Err(crate::DbError::TransformInputNotFound {
                            output_key: output_key.to_string(),
                            input_key: input_key.to_string(),
                        });
                    }
                }
            }

            // Build adjacency list and in-degree map for Kahn's algorithm
            let mut in_degree: hashbrown::HashMap<&str, usize> = hashbrown::HashMap::new();
            let mut adjacency: hashbrown::HashMap<&str, Vec<&str>> = hashbrown::HashMap::new();

            // Initialize all keys with in-degree 0
            for key in &all_keys {
                in_degree.entry(*key).or_insert(0);
                adjacency.entry(*key).or_default();
            }

            // Add transform edges: input → output
            for (output_key, input_keys) in transform_inputs() {
                for input_key in input_keys {
                    adjacency
                        .entry(input_key.as_str())
                        .or_default()
                        .push(output_key);
                    *in_degree.entry(output_key).or_insert(0) += 1;
                }
            }

            // Kahn's algorithm — topological sort. The queue is seeded in
            // registration order (`nodes`), not map order: the map's hasher is
            // randomly seeded, and this order is the record task start order,
            // so it must not change from build to build (#324). Neighbours
            // below follow `transform_inputs`, which is registration order too.
            let mut queue: VecDeque<&str> = nodes
                .iter()
                .map(|info| info.key.as_str())
                .filter(|key| in_degree.get(key) == Some(&0))
                .collect();
            let mut topo_order = Vec::new();
            let mut rng = seed.map(SplitMix64);

            loop {
                let next = match rng.as_mut() {
                    Some(rng) if !queue.is_empty() => {
                        queue.swap_remove_back(rng.below(queue.len()))
                    }
                    _ => queue.pop_front(),
                };
                let Some(node) = next else { break };
                topo_order.push(node.to_string());
                if let Some(neighbors) = adjacency.get(node) {
                    for &neighbor in neighbors {
                        if let Some(deg) = in_degree.get_mut(neighbor) {
                            *deg -= 1;
                            if *deg == 0 {
                                queue.push_back(neighbor);
                            }
                        }
                    }
                }
            }

            if topo_order.len() != all_keys.len() {
                // Find the cycle participants for a helpful error message
                let cycle_records: Vec<String> = nodes
                    .iter()
                    .map(|info| info.key.as_str())
                    .filter(|key| in_degree.get(key).is_some_and(|&deg| deg > 0))
                    .map(|k| k.to_string())
                    .collect();

                return Err(crate::DbError::CyclicDependency {
                    records: cycle_records,
                });
            }

            // Build edges from origins
            let mut edges: Vec<GraphEdge> = Vec::new();
            for info in &nodes {
                match info.origin() {
                    RecordOrigin::Source => {
                        edges.push(GraphEdge {
                            from: None,
                            to: Some(info.key.clone()),
                            edge_type: EdgeType::Source,
                        });
                    }
                    RecordOrigin::Link { protocol, .. } => {
                        edges.push(GraphEdge {
                            from: None,
                            to: Some(info.key.clone()),
                            edge_type: EdgeType::Link {
                                protocol: protocol.clone(),
                            },
                        });
                    }
                    RecordOrigin::Transform { input } => {
                        edges.push(GraphEdge {
                            from: Some(input.clone()),
                            to: Some(info.key.clone()),
                            edge_type: EdgeType::Transform,
                        });
                    }
                    RecordOrigin::TransformJoin { inputs } => {
                        for input in inputs {
                            edges.push(GraphEdge {
                                from: Some(input.clone()),
                                to: Some(info.key.clone()),
                                edge_type: EdgeType::TransformJoin,
                            });
                        }
                    }
                    RecordOrigin::Passive => {
                        // No inbound edge for passive records
                    }
                }

                for stage in info.stage_views() {
                    if let Some(index) = stage.tap_index {
                        edges.push(GraphEdge {
                            from: Some(info.key.clone()),
                            to: None,
                            edge_type: EdgeType::Tap { index },
                        });
                    }
                    for key in stage.sampled {
                        let edge_type = match stage.tap_index {
                            Some(index) => EdgeType::TapShared {
                                record: info.key.clone(),
                                index,
                            },
                            None => EdgeType::Shared,
                        };
                        edges.push(GraphEdge {
                            from: Some(key.clone()),
                            to: stage.output.map(String::from),
                            edge_type,
                        });
                    }
                }

                // One edge per outbound link, named by its scheme
                for address in &info.outbound_links {
                    let protocol = address.split_once("://").map_or("", |(scheme, _)| scheme);
                    edges.push(GraphEdge {
                        from: Some(info.key.clone()),
                        to: None,
                        edge_type: EdgeType::LinkOut {
                            protocol: protocol.to_string(),
                        },
                    });
                }
            }

            (topo_order, edges)
        };

        Ok(DependencyGraph {
            nodes,
            edges,
            topo_order,
        })
    }

    /// Stages that read two records derived from a common record: a read
    /// skew risk (design 064 §2.5).
    ///
    /// A stage reads its trigger inputs and its `.shared()` records. When two
    /// of them derive from the same record, or one derives from the other,
    /// their transforms run independently, so the stage can see one updated
    /// from a new write of that record and the other still from an old one:
    /// a combination that never existed. Which it sees depends on task
    /// timing, so tests rarely catch it. The shape is visible here before
    /// anything runs.
    ///
    /// Derivation follows trigger and `.shared()` edges alike: a value
    /// computed with a shared read depends on it.
    pub fn read_skew_risks(&self) -> Vec<ReadSkewRisk> {
        let by_key: hashbrown::HashMap<&str, &GraphNode> =
            self.nodes.iter().map(|n| (n.key.as_str(), n)).collect();
        // What a record is computed from.
        let parents = |key: &str| -> Vec<&str> {
            let Some(node) = by_key.get(key) else {
                return Vec::new();
            };
            let Some((origin, sampled)) = node.writer() else {
                return Vec::new();
            };
            origin
                .triggers()
                .iter()
                .chain(sampled)
                .map(String::as_str)
                .collect()
        };
        // The record itself and everything it derives from.
        let lineage = |key: &str| -> hashbrown::HashSet<String> {
            let mut seen = hashbrown::HashSet::new();
            let mut stack = alloc::vec![key.to_string()];
            while let Some(k) = stack.pop() {
                let next = parents(&k);
                if seen.insert(k) {
                    stack.extend(next.into_iter().map(String::from));
                }
            }
            seen
        };
        let start_position = |key: &String| self.topo_order.iter().position(|t| t == key);

        let mut risks = Vec::new();
        let mut check = |stage: &str, reads: Vec<(&String, bool)>| {
            let lineages: Vec<_> = reads.iter().map(|(k, _)| lineage(k)).collect();
            for i in 0..reads.len() {
                for j in i + 1..reads.len() {
                    let mut common: Vec<String> =
                        lineages[i].intersection(&lineages[j]).cloned().collect();
                    if common.is_empty() {
                        continue;
                    }
                    common.sort_by_key(start_position);
                    risks.push(ReadSkewRisk {
                        stage: stage.to_string(),
                        reads: (reads[i].0.clone(), reads[j].0.clone()),
                        common,
                        via_shared: reads[i].1 || reads[j].1,
                    });
                }
            }
        };
        for node in &self.nodes {
            for stage in node.stage_views() {
                if stage.triggers.len() + stage.sampled.len() < 2 {
                    continue;
                }
                let reads = stage
                    .triggers
                    .iter()
                    .map(|key| (key, false))
                    .chain(stage.sampled.iter().map(|key| (key, true)))
                    .collect();
                match stage.tap_index {
                    Some(index) => check(&alloc::format!("{} tap {}", node.key, index), reads),
                    None => check(&node.key, reads),
                }
            }
        }
        risks
    }

    /// Get a node by key
    pub fn node(&self, key: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.key == key)
    }

    /// Get all nodes
    pub fn nodes(&self) -> &[GraphNode] {
        &self.nodes
    }

    /// Get all edges
    pub fn edges(&self) -> &[GraphEdge] {
        &self.edges
    }

    /// Get the topological order
    pub fn topo_order(&self) -> &[String] {
        &self.topo_order
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn node(key: &str, origin: RecordOrigin) -> GraphNode {
        GraphNode {
            key: key.to_string(),
            stages: if matches!(origin, RecordOrigin::Passive) {
                Vec::new()
            } else {
                vec![GraphStage {
                    role: StageRole::Writer(origin),
                    sampled: Vec::new(),
                }]
            },
            buffer_type: "single_latest".to_string(),
            buffer_capacity: None,
            has_outbound_link: false,
            outbound_links: Vec::new(),
            schema: None,
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn tap_indices_include_plain_observers_and_legacy_fields_follow_the_stages() {
        let mut sample = node("sample", RecordOrigin::Source);
        sample.stages[0].sampled.push("config".into());
        sample.stages.push(GraphStage {
            role: StageRole::Tap,
            sampled: vec![],
        });
        sample.stages.push(GraphStage {
            role: StageRole::Tap,
            sampled: vec!["mode".into()],
        });
        let value = serde_json::to_value(&sample).unwrap();
        assert_eq!(value["origin"], "source");
        assert_eq!(value["tap_count"], 2);
        assert_eq!(value["shared"], serde_json::json!(["config"]));
        assert_eq!(
            value["stages"],
            serde_json::json!([
                {"triggers": [], "sampled": ["config"], "output": "sample", "tap_index": null},
                {"triggers": ["sample"], "sampled": [], "output": null, "tap_index": 0},
                {"triggers": ["sample"], "sampled": ["mode"], "output": null, "tap_index": 1}
            ])
        );
        let graph = DependencyGraph::build_and_validate(vec![
            sample,
            node("config", RecordOrigin::Source),
            node("mode", RecordOrigin::Source),
        ])
        .unwrap();
        assert!(graph.edges.iter().any(|e| matches!(&e.edge_type, EdgeType::TapShared { record, index: 1 } if record == "sample")));
    }

    /// Six sources and a passive record, one join, and three transforms, two
    /// of which share an input.
    fn sample_nodes() -> Vec<GraphNode> {
        vec![
            node(
                "sum",
                RecordOrigin::TransformJoin {
                    inputs: vec!["zeta".to_string(), "alpha".to_string()],
                },
            ),
            node("zeta", RecordOrigin::Source),
            node("mid", RecordOrigin::Passive),
            node("alpha", RecordOrigin::Source),
            node(
                "double",
                RecordOrigin::Transform {
                    input: "zeta".to_string(),
                },
            ),
            node("omega", RecordOrigin::Source),
            node("beta", RecordOrigin::Source),
            node("kappa", RecordOrigin::Source),
            // Two transforms on one input, released together when `beta`
            // is taken: they follow registration order, not key order.
            node(
                "y_half",
                RecordOrigin::Transform {
                    input: "beta".to_string(),
                },
            ),
            node(
                "b_triple",
                RecordOrigin::Transform {
                    input: "beta".to_string(),
                },
            ),
        ]
    }

    /// #324: records ready at once start in registration order, and records
    /// that depend on others still come after their inputs, every build.
    #[test]
    fn topo_order_is_registration_order_among_ready_records() {
        // `double` is ready once `zeta` is; `sum` waits for `alpha` as well.
        let expected = [
            "zeta", "mid", "alpha", "omega", "beta", "kappa", "double", "sum", "y_half", "b_triple",
        ];

        // Each build seeds a fresh map hasher; ask enough times that a
        // map-ordered queue would show.
        for _ in 0..20 {
            let graph = DependencyGraph::build_and_validate(sample_nodes()).unwrap();
            assert_eq!(graph.topo_order(), expected);
        }
    }

    fn seeded(seed: u64) -> Vec<String> {
        DependencyGraph::build_and_validate_seeded(sample_nodes(), Some(seed))
            .unwrap()
            .topo_order
    }

    /// A seed replays its order, which still has every record after its
    /// inputs and every record exactly once.
    #[test]
    fn a_seed_replays_a_valid_order() {
        let pos = |order: &[String], key: &str| order.iter().position(|k| k == key).unwrap();
        for seed in 0..64 {
            let order = seeded(seed);
            assert_eq!(order, seeded(seed), "seed {seed} must replay");
            assert_eq!(order.len(), sample_nodes().len());
            for (record, inputs) in [
                ("sum", &["zeta", "alpha"][..]),
                ("double", &["zeta"]),
                ("y_half", &["beta"]),
                ("b_triple", &["beta"]),
            ] {
                for input in inputs {
                    assert!(
                        pos(&order, input) < pos(&order, record),
                        "seed {seed}: {record} before its input {input}: {order:?}"
                    );
                }
            }
        }
    }

    /// Different seeds explore different orders, including among records
    /// released together (`y_half`, `b_triple`), not just the initial queue.
    #[test]
    fn seeds_explore_different_orders() {
        let unseeded = DependencyGraph::build_and_validate(sample_nodes())
            .unwrap()
            .topo_order;
        let orders: Vec<Vec<String>> = (0..64).map(seeded).collect();
        let distinct: hashbrown::HashSet<&Vec<String>> = orders.iter().collect();
        assert!(
            distinct.len() > 32,
            "only {} distinct orders",
            distinct.len()
        );
        assert!(orders.iter().any(|o| *o != unseeded));
        let first = |o: &Vec<String>| {
            o.iter()
                .find(|k| *k == "y_half" || *k == "b_triple")
                .cloned()
        };
        let firsts: hashbrown::HashSet<_> = orders.iter().map(first).collect();
        assert_eq!(
            firsts.len(),
            2,
            "both transforms of `beta` must lead sometimes"
        );
    }

    /// #332: one link-out edge per outbound link, named by its scheme.
    #[test]
    fn link_out_edges_follow_outbound_links() {
        let mut out = node("out", RecordOrigin::Source);
        out.outbound_links = vec![
            "mqtt://plant/boiler/flow_avg".to_string(),
            "knx://1/2/3".to_string(),
        ];
        out.has_outbound_link = true;
        let graph = DependencyGraph::build_and_validate(vec![out]).unwrap();
        let protocols: Vec<&str> = graph
            .edges()
            .iter()
            .filter_map(|e| match &e.edge_type {
                EdgeType::LinkOut { protocol } => Some(protocol.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(protocols, ["mqtt", "knx"]);
    }

    /// One shared edge per `.shared()` read, from the record read; shared
    /// reads add no start-order dependency, so reading downstream state is
    /// not a cycle.
    #[test]
    fn shared_edges_are_not_in_the_start_order() {
        let mut level = node(
            "level",
            RecordOrigin::Transform {
                input: "tick".to_string(),
            },
        );
        level.stages[0].sampled = vec!["mode".to_string()];
        let nodes = vec![
            node(
                "mode",
                RecordOrigin::Transform {
                    input: "level".to_string(),
                },
            ),
            level,
            node("tick", RecordOrigin::Source),
        ];
        let graph = DependencyGraph::build_and_validate(nodes).unwrap();
        assert_eq!(graph.topo_order(), ["tick", "level", "mode"]);
        let shared: Vec<_> = graph
            .edges()
            .iter()
            .filter(|e| matches!(e.edge_type, EdgeType::Shared))
            .map(|e| (e.from.as_deref(), e.to.as_deref()))
            .collect();
        assert_eq!(shared, [(Some("mode"), Some("level"))]);
    }

    // ------------------------------------------------------------------
    // Read skew
    // ------------------------------------------------------------------

    fn transform(key: &str, input: &str, shared: &[&str]) -> GraphNode {
        let mut n = node(
            key,
            RecordOrigin::Transform {
                input: input.to_string(),
            },
        );
        n.stages[0].sampled = shared.iter().map(|s| s.to_string()).collect();
        n
    }

    fn join(key: &str, inputs: &[&str]) -> GraphNode {
        node(
            key,
            RecordOrigin::TransformJoin {
                inputs: inputs.iter().map(|s| s.to_string()).collect(),
            },
        )
    }

    fn risks(nodes: Vec<GraphNode>) -> Vec<ReadSkewRisk> {
        DependencyGraph::build_and_validate(nodes)
            .unwrap()
            .read_skew_risks()
    }

    /// Two siblings of one root, both read with `.shared()`.
    #[test]
    fn two_shared_siblings_of_one_root_are_a_risk() {
        let r = risks(vec![
            node("phase", RecordOrigin::Passive),
            transform("mode", "phase", &[]),
            transform("cfg", "phase", &[]),
            node("trigger", RecordOrigin::Source),
            transform("result", "trigger", &["mode", "cfg"]),
        ]);
        assert_eq!(
            r,
            [ReadSkewRisk {
                stage: "result".into(),
                reads: ("mode".into(), "cfg".into()),
                common: vec!["phase".into()],
                via_shared: true,
            }]
        );
        assert_eq!(
            r[0].to_string(),
            "reads 'mode' and 'cfg', both derived from 'phase': they can come from \
             different writes of 'phase' (read skew). Read one record that holds both \
             values, derived from 'phase'"
        );
    }

    /// A record and one derived from it: the derived one can lag behind.
    #[test]
    fn a_record_and_its_own_derivative_are_a_risk() {
        let r = risks(vec![
            node("phase", RecordOrigin::Passive),
            transform("mode", "phase", &[]),
            node("trigger", RecordOrigin::Source),
            transform("result", "trigger", &["phase", "mode"]),
        ]);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].common, ["phase"]);
    }

    /// The trigger itself can share a root with a shared read.
    #[test]
    fn a_trigger_and_a_shared_sibling_are_a_risk() {
        let r = risks(vec![
            node("phase", RecordOrigin::Passive),
            transform("mode", "phase", &[]),
            transform("cfg", "phase", &[]),
            transform("result", "cfg", &["mode"]),
        ]);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].reads, ("cfg".into(), "mode".into()));
        assert!(r[0].via_shared);
    }

    /// Derivation follows shared reads too: `b` is computed with `root`.
    #[test]
    fn a_diamond_through_an_upstream_shared_read_is_a_risk() {
        let r = risks(vec![
            node("root", RecordOrigin::Passive),
            node("tick", RecordOrigin::Source),
            transform("a", "root", &[]),
            transform("b", "tick", &["root"]),
            node("trigger", RecordOrigin::Source),
            transform("result", "trigger", &["a", "b"]),
        ]);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].reads, ("a".into(), "b".into()));
        assert_eq!(r[0].common, ["root"]);
    }

    /// A stage reading state derived from its own output: the state and the
    /// trigger share the trigger's lineage.
    #[test]
    fn reading_state_derived_from_its_own_output_is_a_risk() {
        let r = risks(vec![
            node("tick", RecordOrigin::Source),
            transform("level", "tick", &["mode"]),
            transform("mode", "level", &[]),
        ]);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].reads, ("tick".into(), "mode".into()));
        assert_eq!(r[0].common, ["tick"]);
    }

    #[test]
    fn reading_the_root_alone_is_not_a_risk() {
        let r = risks(vec![
            node("phase", RecordOrigin::Passive),
            transform("mode", "phase", &[]),
            node("trigger", RecordOrigin::Source),
            transform("result", "trigger", &["phase"]),
        ]);
        assert!(r.is_empty(), "{r:?}");
    }

    #[test]
    fn independent_reads_are_not_a_risk() {
        let r = risks(vec![
            node("mode", RecordOrigin::Passive),
            node("cfg", RecordOrigin::Passive),
            node("trigger", RecordOrigin::Source),
            transform("result", "trigger", &["mode", "cfg"]),
        ]);
        assert!(r.is_empty(), "{r:?}");
    }

    /// A join over two siblings: the same risk, without a shared read.
    #[test]
    fn a_join_over_siblings_is_a_risk_without_shared() {
        let r = risks(vec![
            node("phase", RecordOrigin::Passive),
            transform("mode", "phase", &[]),
            transform("cfg", "phase", &[]),
            join("result", &["mode", "cfg"]),
        ]);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(!r[0].via_shared);
    }
}
