//! `Ros2Connector`: `ros2://` links following rmw_zenoh's conventions.

use crate::events::{report, ZenohEvent};

use std::any::{type_name, TypeId};
use std::boxed::Box;
use std::format;
use std::string::String;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use std::vec::Vec;

use aimdb_core::connector::ConnectorBuilder;
use aimdb_core::{AimDb, ExactGrammar, InboundDispatch, OutboundRoutes, RouteInfo};
use aimdb_data_contracts::{ros2, RosMessage, WireFormat};
use zenoh::key_expr::KeyExpr;
use zenoh::qos::CongestionControl;
use zenoh::sample::{Locality, SampleKind};
use zenoh::Session;

use crate::connector::BuildFuture;
use crate::native::{config_error, dispatch_guarded};
use crate::profile::{self, Attachment, Durability, EntityKind, History, Node, Qos, Reliability};
use crate::shared::Shared;

/// The URL scheme of ROS 2 topic links.
pub(crate) const SCHEME: &str = "ros2";

/// The environment variable ROS reads the domain from.
const DOMAIN_ENV: &str = "ROS_DOMAIN_ID";

/// Link config key for [`Ros2LinkExt::with_depth`](crate::Ros2LinkExt::with_depth).
pub(crate) const DEPTH_KEY: &str = "ros2.depth";
/// Link config key for [`Ros2LinkExt::with_reliability`](crate::Ros2LinkExt::with_reliability).
pub(crate) const RELIABILITY_KEY: &str = "ros2.reliability";

/// The highest domain id ROS 2 documents.
pub(crate) const DOMAIN_MAX: u32 = 232;

/// The ROS 2 node AimDB appears as.
#[derive(Debug, Clone)]
pub struct Ros2Node {
    name: String,
    namespace: String,
}

impl Ros2Node {
    /// A node in the root namespace.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            namespace: String::from("/"),
        }
    }

    /// The node's namespace, e.g. `/cell4`. It sets the node's identity, not
    /// its topics: a `ros2://` link always names a fully qualified topic.
    pub fn namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = namespace.into();
        self
    }
}

/// A type registered with [`Ros2Connector::register`].
#[derive(Debug, Clone)]
struct RosType {
    type_id: TypeId,
    rust_name: &'static str,
    dds_name: &'static str,
    hash: &'static str,
    wire_format: WireFormat,
}

/// A connector for `ros2://` links: AimDB records as ROS 2 topics, as
/// rmw_zenoh puts them on the wire.
///
/// ```rust,ignore
/// let ros2 = Ros2Connector::new("tcp/192.168.10.5:7447", Ros2Node::new("cell4_gateway"))
///     .register::<Temperature>();
/// builder.with_connector(ros2);
/// ```
///
/// Next to `zenoh://` links, derive it from the [`ZenohConnector`](crate::ZenohConnector)
/// with `.ros2(node)` instead, so both ride one session.
pub struct Ros2Connector {
    shared: Arc<Shared>,
    node: Ros2Node,
    domain: Option<u32>,
    types: Vec<RosType>,
}

impl Ros2Connector {
    /// Connect to the Zenoh router at `endpoint` (`tcp/host:port`) as `node`.
    pub fn new(endpoint: impl Into<String>, node: Ros2Node) -> Self {
        Self::on(Shared::new(endpoint.into()), node)
    }

    /// The view of an existing session.
    pub(crate) fn on(shared: Arc<Shared>, node: Ros2Node) -> Self {
        shared.ros2_view_created();
        Self {
            shared,
            node,
            domain: None,
            types: Vec::new(),
        }
    }

    /// The ROS domain. Without it the connector reads `ROS_DOMAIN_ID`, as
    /// `rcl` does, and falls back to 0.
    pub fn domain_id(mut self, domain: u32) -> Self {
        self.domain = Some(domain);
        self
    }

    /// Allow `ros2://` links on records of type `T`.
    pub fn register<T: RosMessage + 'static>(mut self) -> Self {
        self.types.push(RosType {
            type_id: TypeId::of::<T>(),
            rust_name: type_name::<T>(),
            dds_name: T::ROS_TYPE_NAME,
            hash: T::ROS_TYPE_HASH,
            wire_format: T::WIRE_FORMAT,
        });
        self
    }

    /// Start from `config` instead of Zenoh's defaults in client mode; see
    /// [`ZenohConnector::with_zenoh_config`](crate::ZenohConnector::with_zenoh_config).
    /// On a shared session it configures that session.
    pub fn with_zenoh_config(self, config: zenoh::Config) -> Self {
        self.shared.set_config(config);
        self
    }
}

impl ConnectorBuilder for Ros2Connector {
    fn build<'a>(&'a self, db: &'a AimDb) -> BuildFuture<'a> {
        Box::pin(async move {
            let domain = resolve_domain(self.domain, std::env::var(DOMAIN_ENV).ok().as_deref())
                .map_err(config_error)?;
            report_domain_warning(domain);
            let node = &self.node;
            profile::validate_node_name(&node.name)
                .map_err(|e| config_error(format!("node name '{}' {e}", node.name)))?;
            profile::validate_namespace(&node.namespace)
                .map_err(|e| config_error(format!("namespace '{}' {e}", node.namespace)))?;
            for ty in &self.types {
                check_type(ty).map_err(config_error)?;
            }

            let outbound = OutboundRoutes::new(db, SCHEME)?;
            let publishers = outbound
                .routes()
                .iter()
                .enumerate()
                .map(|(i, route)| publisher(route, &self.types, domain, i as u32 + 1))
                .collect::<Result<Vec<_>, _>>()
                .map_err(config_error)?;

            let inbound = InboundDispatch::new(db, SCHEME, &ExactGrammar)?;
            let first_id = publishers.len() as u32 + 1;
            let subscriptions =
                subscriptions(&inbound, &self.types, domain, first_id).map_err(config_error)?;

            one_type_per_topic(
                publishers
                    .iter()
                    .map(|p| &p.link)
                    .chain(subscriptions.links.iter()),
            )
            .map_err(config_error)?;

            for link in publishers
                .iter()
                .map(|p| &p.link)
                .chain(subscriptions.links.iter())
                .filter(|link| link.unchecked_codec)
            {
                report(ZenohEvent::Ros2CodecUnchecked { topic: &link.topic });
            }

            self.shared.deposit_ros2(Ros2Parts {
                domain,
                node: self.node.clone(),
                outbound,
                publishers,
                inbound,
                subscriptions,
            })
        })
    }

    fn scheme(&self) -> &str {
        SCHEME
    }

    fn owns_scheme(&self) -> bool {
        true
    }
}

/// The domain `rcl` would use: the explicit one, else `ROS_DOMAIN_ID` unless
/// it is empty, else 0. `ROS_DOMAIN_ID` is read as `strtoul(.., 0)` reads it:
/// `0x` is hex and a leading `0` octal, so `010` is domain 8.
fn resolve_domain(explicit: Option<u32>, env: Option<&str>) -> Result<u32, String> {
    let env = env.map(str::trim).filter(|v| !v.is_empty());
    match (explicit, env) {
        (Some(domain), _) => Ok(domain),
        (None, Some(value)) => {
            parse_domain(value).ok_or_else(|| format!("{DOMAIN_ENV}='{value}' is not a domain id"))
        }
        (None, None) => Ok(0),
    }
}

/// An unsigned integer in C's base-0 notation: decimal, `0x…` hex, `0…` octal.
fn parse_domain(value: &str) -> Option<u32> {
    let (digits, radix) = match value.as_bytes() {
        [b'0', b'x' | b'X', rest @ ..] if !rest.is_empty() => (&value[2..], 16),
        [b'0', rest @ ..] if !rest.is_empty() => (&value[1..], 8),
        _ => (value, 10),
    };
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok()
}

/// ROS 2 documents domains 0 to 232, the range DDS can map to ports. rmw_zenoh
/// accepts any, but a node there is out of reach of DDS-based ROS 2.
fn report_domain_warning(domain: u32) {
    if domain > DOMAIN_MAX {
        report(ZenohEvent::Ros2DomainWarning { domain });
    }
}

/// A registered type's own claims: it is CDR, and its names are well formed.
/// The derive guarantees all three; a hand-written impl may not.
fn check_type(ty: &RosType) -> Result<(), String> {
    if ty.wire_format != WireFormat::Cdr {
        return Err(format!(
            "{} is registered for ROS 2, but its Linkable encoding is not CDR",
            ty.rust_name
        ));
    }
    ros2::validate_dds_type_name(ty.dds_name)
        .map_err(|e| format!("{}: ROS type name '{}': {e}", ty.rust_name, ty.dds_name))?;
    ros2::validate_type_hash(ty.hash)
        .map_err(|e| format!("{}: type hash '{}': {e}", ty.rust_name, ty.hash))?;
    Ok(())
}

/// What one `ros2://` link of either direction needs on the wire, fixed at
/// build.
struct Link {
    /// The fully qualified topic, `/cell4/temperature`.
    topic: String,
    ty: RosType,
    qos: Qos,
    entity_id: u32,
    /// The rmw_zenoh data key.
    key: KeyExpr<'static>,
    /// Logged once the whole configuration is known to be valid.
    unchecked_codec: bool,
}

/// The checks both directions share: a ROS topic name, a registered type,
/// CDR on the wire, and the QoS overrides.
fn link(
    resource: &str,
    type_id: TypeId,
    options: &[(String, String)],
    types: &[RosType],
    domain: u32,
    entity_id: u32,
) -> Result<Link, String> {
    let topic = format!("/{resource}");
    profile::validate_topic(&topic).map_err(|e| format!("ROS topic '{topic}' {e}"))?;
    let ty = types
        .iter()
        .find(|t| t.type_id == type_id)
        .cloned()
        .ok_or_else(|| {
            format!("ros2://{resource}: the record's type is not registered with Ros2Connector")
        })?;
    let unchecked_codec = codec_is_unchecked(resource, options)?;
    framing_is_plain(resource, options)?;
    let qos = qos(options).map_err(|e| format!("ros2://{resource}: {e}"))?;
    let key = KeyExpr::try_from(profile::data_key(domain, &topic, ty.dds_name, ty.hash))
        .map_err(|e| format!("ros2://{resource}: {e}"))?;
    Ok(Link {
        topic,
        ty,
        qos,
        entity_id,
        key,
        unchecked_codec,
    })
}

/// A codec verb records CDR; any other recorded format is refused. A custom
/// serializer or deserializer records none: that is the documented escape
/// hatch, so it warns instead.
fn codec_is_unchecked(resource: &str, options: &[(String, String)]) -> Result<bool, String> {
    match WireFormat::recorded_in(options) {
        WireFormat::Cdr => Ok(false),
        WireFormat::Unspecified => Ok(true),
        other => Err(format!(
            "ros2://{resource} encodes as {other:?}; a ROS topic needs CDR"
        )),
    }
}

/// A ROS peer reads the payload as bare CDR of the topic's one type: an
/// inline envelope header, or another contract version under the current
/// type hash, would not decode. The stored value is a `zenoh://` option.
fn framing_is_plain(resource: &str, options: &[(String, String)]) -> Result<(), String> {
    use aimdb_core::connector::{WIRE_ENVELOPE_KEY, WIRE_VERSION_KEY};
    let recorded = |wanted: &str| {
        options
            .iter()
            .rev()
            .find(|(key, _)| key == wanted)
            .map(|(_, value)| value.as_str())
    };
    if recorded(crate::native::STORED_KEY).is_some() {
        return Err(format!(
            "ros2://{resource} asks for a stored value; only `zenoh://` links fetch one"
        ));
    }
    if let Some(carrier) = recorded(WIRE_ENVELOPE_KEY) {
        return Err(format!(
            "ros2://{resource} frames payloads in an {carrier} envelope; a ROS topic carries bare CDR"
        ));
    }
    if let Some(version) = recorded(WIRE_VERSION_KEY) {
        return Err(format!(
            "ros2://{resource} carries contract version {version}, not the current one; \
             a ROS topic has one type"
        ));
    }
    Ok(())
}

/// A ROS topic has one type: every link on a topic, publisher or
/// subscription, names the same ROS type and hash. Two Rust types that mirror
/// one ROS type may share a topic.
fn one_type_per_topic<'a>(links: impl Iterator<Item = &'a Link>) -> Result<(), String> {
    let mut seen: Vec<&Link> = Vec::new();
    for link in links {
        match seen.iter().find(|l| l.topic == link.topic) {
            Some(other)
                if (other.ty.dds_name, other.ty.hash) != (link.ty.dds_name, link.ty.hash) =>
            {
                return Err(format!(
                    "ros2:/{} is linked as {} ({}) and as {} ({}); a ROS topic has one type",
                    link.topic, other.ty.dds_name, other.ty.hash, link.ty.dds_name, link.ty.hash
                ));
            }
            Some(_) => {}
            None => seen.push(link),
        }
    }
    Ok(())
}

/// An outbound link: a ROS publisher.
struct Publisher {
    link: Link,
}

fn publisher(
    route: &RouteInfo,
    types: &[RosType],
    domain: u32,
    entity_id: u32,
) -> Result<Publisher, String> {
    let resource = &*route.default_topic;
    if route.topic_capacity > 0 {
        return Err(format!(
            "ros2://{resource} has a topic writer; a ROS topic is fixed by its link"
        ));
    }
    let link = link(
        resource,
        route.type_id,
        &route.config.protocol_options,
        types,
        domain,
        entity_id,
    )?;
    Ok(Publisher { link })
}

/// The inbound links: one subscription token per link, and one Zenoh
/// subscriber per distinct topic.
struct Subscriptions {
    links: Vec<Link>,
    /// Per distinct topic: its data key, and the link topic its samples are
    /// dispatched under.
    subscribers: Vec<(KeyExpr<'static>, Arc<str>)>,
}

fn subscriptions(
    inbound: &InboundDispatch,
    types: &[RosType],
    domain: u32,
    first_id: u32,
) -> Result<Subscriptions, String> {
    let mut links: Vec<Link> = Vec::with_capacity(inbound.routes().len());
    let mut subscribers: Vec<(KeyExpr<'static>, Arc<str>)> = Vec::new();
    for (i, route) in inbound.routes().iter().enumerate() {
        let resource = &*route.topic;
        let link = link(
            resource,
            route.type_id,
            &route.config.protocol_options,
            types,
            domain,
            first_id + i as u32,
        )?;
        if !links.iter().any(|l| l.topic == link.topic) {
            subscribers.push((link.key.clone(), route.topic.clone()));
        }
        links.push(link);
    }
    Ok(Subscriptions { links, subscribers })
}

/// The link's QoS overrides on top of the rmw default profile.
fn qos(options: &[(String, String)]) -> Result<Qos, String> {
    let mut qos = Qos::default();
    for (key, value) in options {
        match key.as_str() {
            DEPTH_KEY => {
                qos.depth =
                    value.parse().ok().filter(|d| *d > 0).ok_or_else(|| {
                        format!("depth must be a positive integer, got '{value}'")
                    })?;
            }
            RELIABILITY_KEY => {
                qos.reliability = Reliability::parse(value).ok_or_else(|| {
                    format!("reliability must be reliable or best_effort, got '{value}'")
                })?;
            }
            _ => {}
        }
    }
    debug_assert!(qos.durability == Durability::Volatile && qos.history == History::KeepLast);
    Ok(qos)
}

/// What `build()` prepares for the session task.
pub(crate) struct Ros2Parts {
    domain: u32,
    node: Ros2Node,
    outbound: OutboundRoutes,
    publishers: Vec<Publisher>,
    inbound: InboundDispatch,
    subscriptions: Subscriptions,
}

impl Ros2Parts {
    /// Declare the node's, every publisher's and every subscription's
    /// liveliness token; subscribe; then publish each value with its
    /// attachment.
    pub(crate) async fn serve(self, session: &Session) {
        let Ros2Parts {
            domain,
            node,
            mut outbound,
            publishers,
            inbound,
            subscriptions,
        } = self;
        let zid = session.zid().to_string();
        let identity = Node {
            domain,
            zid: &zid,
            id: 0,
            enclave: "/",
            namespace: &node.namespace,
            name: &node.name,
        };
        let token = |link: &Link, kind| {
            profile::entity_token(
                &identity,
                link.entity_id,
                kind,
                &link.topic,
                link.ty.dds_name,
                link.ty.hash,
                &link.qos,
            )
        };

        let mut tokens = Vec::with_capacity(1 + publishers.len() + subscriptions.links.len());
        tokens.push(profile::node_token(&identity));
        let mut gids = Vec::with_capacity(publishers.len());
        for publisher in &publishers {
            let token = token(&publisher.link, EntityKind::Publisher);
            gids.push(profile::gid(&token));
            tokens.push(token);
        }
        for link in &subscriptions.links {
            tokens.push(token(link, EntityKind::Subscription));
        }
        // Declared before the first publish, as rmw_zenoh does.
        let mut live = Vec::with_capacity(tokens.len());
        for token in tokens {
            match session.liveliness().declare_token(token).await {
                Ok(token) => live.push(token),
                Err(_e) => report(ZenohEvent::Ros2LivelinessDeclarationFailed { error: &_e }),
            }
        }

        let mut subscribers = Vec::with_capacity(subscriptions.subscribers.len());
        for (key, topic) in subscriptions.subscribers {
            let inbound = inbound.clone();
            let declared = session
                .declare_subscriber(key)
                .allowed_origin(Locality::Remote)
                .callback(move |sample| {
                    // A delete has no value; the attachment is not needed.
                    if sample.kind() == SampleKind::Put {
                        dispatch_guarded(&inbound, &topic, &sample.payload().to_bytes());
                    }
                })
                .await;
            match declared {
                Ok(subscriber) => subscribers.push(subscriber),
                Err(_e) => report(ZenohEvent::Ros2SubscriberDeclarationFailed { error: &_e }),
            }
        }

        let mut senders = Vec::with_capacity(publishers.len());
        for publisher in &publishers {
            let declared = session
                .declare_publisher(publisher.link.key.clone())
                .congestion_control(CongestionControl::Drop)
                .allowed_destination(Locality::Remote)
                .await;
            match declared {
                Ok(sender) => senders.push(Some(sender)),
                Err(_e) => {
                    report(ZenohEvent::Ros2PublisherDeclarationFailed {
                        topic: &publisher.link.topic,
                        error: &_e,
                    });
                    senders.push(None);
                }
            }
        }

        let mut sequence = std::vec![0i64; publishers.len()];
        while let Some(msg) = outbound.next().await {
            let id = msg.route.id;
            let Some(sender) = &senders[id] else {
                outbound.reject(id);
                continue;
            };
            sequence[id] += 1;
            let attachment = Attachment {
                sequence: sequence[id],
                timestamp_ns: now_ns(),
                gid: gids[id],
            };
            let result = sender
                .put(msg.payload.into_vec())
                .attachment(attachment.encode())
                .await;
            if let Err(_e) = result {
                report(ZenohEvent::Ros2PublishFailed {
                    topic: &publishers[id].link.topic,
                    error: &_e,
                });
                outbound.reject(id);
            }
        }
        // The tokens keep the node in the ROS graph, and the subscribers deliver,
        // for the life of the database.
        let _alive = (live, subscribers);
        core::future::pending::<()>().await;
    }
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_domain_resolves_as_rcl_resolves_it() {
        assert_eq!(resolve_domain(Some(7), Some("3")), Ok(7), "explicit wins");
        assert_eq!(
            resolve_domain(None, Some("3")),
            Ok(3),
            "then the environment"
        );
        assert_eq!(resolve_domain(None, Some(" 12 ")), Ok(12));
        assert_eq!(resolve_domain(None, None), Ok(0), "then 0");
        assert_eq!(resolve_domain(None, Some("")), Ok(0), "empty is unset");
        assert_eq!(resolve_domain(None, Some("  ")), Ok(0), "blank is unset");
        // As `strtoul(.., 0)`: octal and hex.
        assert_eq!(resolve_domain(None, Some("010")), Ok(8));
        assert_eq!(resolve_domain(None, Some("0xA")), Ok(10));
        assert_eq!(resolve_domain(None, Some("0X1f")), Ok(31));
        assert_eq!(resolve_domain(None, Some("0")), Ok(0));
        assert!(resolve_domain(None, Some("08")).is_err(), "not octal");
        assert!(resolve_domain(None, Some("0x")).is_err());
        assert!(resolve_domain(None, Some("1a")).is_err());
        // Above 232 warns: rmw_zenoh accepts it.
        assert_eq!(resolve_domain(Some(233), None), Ok(233));
        assert_eq!(resolve_domain(None, Some("233")), Ok(233));
        let domains = Arc::new(std::sync::Mutex::new(Vec::new()));
        let observer = {
            let domains = domains.clone();
            Arc::new(move |event: &ZenohEvent<'_>| match event {
                ZenohEvent::Ros2DomainWarning { domain } => domains.lock().unwrap().push(*domain),
                other => panic!("unexpected {other:?}"),
            })
        };
        crate::events::capture::with(observer, || {
            report_domain_warning(232);
            report_domain_warning(233);
        });
        assert_eq!(*domains.lock().unwrap(), [233]);
        assert!(
            resolve_domain(None, Some("4294967296")).is_err(),
            "beyond u32"
        );
        let bad = resolve_domain(None, Some("seven")).unwrap_err();
        assert!(bad.contains("ROS_DOMAIN_ID='seven'"), "{bad}");
        assert!(resolve_domain(None, Some("-1")).is_err());
    }

    #[test]
    fn a_custom_serializer_warns_and_a_foreign_codec_fails() {
        use aimdb_core::connector::WIRE_FORMAT_KEY;
        let format = |f: &str| [(WIRE_FORMAT_KEY.to_string(), f.to_string())];
        assert_eq!(codec_is_unchecked("t", &format("cdr")), Ok(false));
        // `with_serializer` alone, or after a codec verb, which it clears.
        assert_eq!(codec_is_unchecked("t", &[]), Ok(true));
        let error = codec_is_unchecked("t", &format("json")).unwrap_err();
        assert!(error.contains("Json"), "{error}");
    }

    #[test]
    fn an_envelope_or_another_version_fails() {
        use aimdb_core::connector::{WIRE_ENVELOPE_KEY, WIRE_FORMAT_KEY, WIRE_VERSION_KEY};
        let opt = |k: &str, v: &str| (k.to_string(), v.to_string());
        let cdr = opt(WIRE_FORMAT_KEY, "cdr");
        assert_eq!(framing_is_plain("t", std::slice::from_ref(&cdr)), Ok(()));
        let inline = [cdr.clone(), opt(WIRE_ENVELOPE_KEY, "inline")];
        let error = framing_is_plain("t", &inline).unwrap_err();
        assert!(error.contains("inline envelope"), "{error}");
        let older = [cdr, opt(WIRE_VERSION_KEY, "1")];
        let error = framing_is_plain("t", &older).unwrap_err();
        assert!(error.contains("contract version 1"), "{error}");
        let stored = [opt(crate::native::STORED_KEY, "true")];
        let error = framing_is_plain("t", &stored).unwrap_err();
        assert!(error.contains("stored value"), "{error}");
    }

    #[test]
    fn link_options_override_the_default_qos() {
        let opt = |k: &str, v: &str| (k.to_string(), v.to_string());
        assert_eq!(qos(&[]).unwrap(), Qos::default());
        let q = qos(&[opt(DEPTH_KEY, "1"), opt(RELIABILITY_KEY, "best_effort")]).unwrap();
        assert_eq!((q.depth, q.reliability), (1, Reliability::BestEffort));
        assert!(qos(&[opt(DEPTH_KEY, "0")]).is_err());
        assert!(qos(&[opt(DEPTH_KEY, "ten")]).is_err());
        assert!(qos(&[opt(RELIABILITY_KEY, "maybe")]).is_err());
    }
}
