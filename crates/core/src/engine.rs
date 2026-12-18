//! Engine control: binary resolution, child processes, ports, log readers, reap.
//! Belongs: everything that starts, watches or stops an engine process.
//! Not here: store writes, dialogs, UI state.
#[cfg(any(test, feature = "test-support"))]
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
#[cfg(any(test, feature = "test-support"))]
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use crate::protocol::Protocol;
use crate::secret::Secret;
use crate::store::ProxyConfig;

/// The one engine binary the app ships and every row runs through.
pub const ENGINE_BINARY_BASE: &str = "mihomo";

/// Names of the sidecars earlier releases shipped. Kept only so an upgrade
/// still reaps a leftover process of theirs on startup; nothing resolves or
/// starts them.
pub const FORK_BINARY_BASE: &str = "sing-box-awg";
pub const XRAY_BINARY_BASE: &str = "xray";

pub const CLASH_PORT_START: u16 = 18501;
pub const CLASH_PORT_END: u16 = 18999;

pub fn clash_reserved_name() -> String {
    format!("clash-controller range {CLASH_PORT_START}-{CLASH_PORT_END}")
}

pub fn xray_reserved_name() -> String {
    format!("xray-bridge range {XRAY_BRIDGE_PORT_START}-{XRAY_BRIDGE_PORT_END}")
}

pub fn reserved_range_of(port: u16) -> Option<String> {
    if (CLASH_PORT_START..=CLASH_PORT_END).contains(&port) {
        Some(clash_reserved_name())
    } else if (XRAY_BRIDGE_PORT_START..=XRAY_BRIDGE_PORT_END).contains(&port) {
        Some(xray_reserved_name())
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClashTarget {
    pub core: String,
    pub port: u16,
    /// The clash controller's bearer token. It rides in the sidecar's config
    /// file and in the poll's `Authorization` header, never on a command line.
    pub secret: Secret,
}

fn served_listen_ports(json: &str) -> Vec<(String, u16)> {
    custom_config_listens(
        &serde_json::from_str::<serde_json::Value>(json).unwrap_or(serde_json::Value::Null),
    )
}

pub fn custom_config_listens(document: &serde_json::Value) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    let Some(inbounds) = document
        .get("inbounds")
        .and_then(serde_json::Value::as_array)
    else {
        return out;
    };
    for node in inbounds {
        let port = node
            .get("listen_port")
            .or_else(|| node.get("port"))
            .and_then(serde_json::Value::as_u64)
            .filter(|port| (1..=65_535).contains(port))
            .map(|port| port as u16);
        let bind = match node.get("listen").and_then(serde_json::Value::as_str) {
            Some(text) if !text.trim().is_empty() => text.to_string(),
            _ => WILDCARD_LISTEN.to_string(),
        };
        if let Some(port) = port {
            out.push((bind, port));
        }
    }
    out
}

fn clash_target_from_served(core: &str, json: &str) -> Option<ClashTarget> {
    let document: serde_json::Value = serde_json::from_str(json).ok()?;
    let api = document.get("experimental")?.get("clash_api")?;
    let controller = api.get("external_controller")?.as_str()?;
    let port: u16 = controller.rsplit(':').next()?.parse().ok()?;
    if !controller.starts_with("127.0.0.1:") && !controller.starts_with("localhost:") {
        return None;
    }
    let secret = Secret::new(api.get("secret")?.as_str()?);
    if secret.is_empty() {
        return None;
    }
    Some(ClashTarget {
        core: core.to_string(),
        port,
        secret,
    })
}

const WILDCARD_LISTEN: &str = "0.0.0.0";

pub const XRAY_BRIDGE_PORT_START: u16 = 11801;
pub const XRAY_BRIDGE_PORT_END: u16 = 11999;

/// The family prefix every `ChainViolation` carries; the detail names the
/// specific broken rule (an autoselector slot, an egress-only hop mid-chain,
/// or two extra-core hops).
pub const CHAIN_EGRESS_RULE: &str = "chain is not valid";

pub fn is_xray_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::Xray)
}

pub fn is_custom_outbound_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::CustomOutbound)
}

pub fn is_custom_config_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::CustomConfig)
}

pub fn is_extra_core_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::ExtraCore)
}

pub fn is_chain_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::Chain)
}

pub fn is_egress_only_protocol(protocol: &str) -> bool {
    is_extra_core_protocol(protocol)
        || is_custom_outbound_protocol(protocol)
        || is_custom_config_protocol(protocol)
        || is_xray_protocol(protocol)
}

pub fn is_direct_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::Direct)
}

/// A running sidecar. `Main` is the one mihomo process every ordinary row
/// serves through; `Extra` is the slot index among active extra-core rows,
/// the same index `extra_backends` and `served_extra` use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shard {
    Main,
    Extra(usize),
}

fn shard_label(shard: Shard, extra_ids: &[String]) -> String {
    match shard {
        Shard::Main => "mihomo".to_string(),
        Shard::Extra(index) => extra_ids
            .get(index)
            .map(|id| format!("extra-{id}"))
            .unwrap_or_else(|| format!("extra-{index}")),
    }
}

/// The custom rows' legacy `core` key. One engine serves everything now, so
/// every value is accepted; stored rows that still carry it keep importing.
fn owning_core_of(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), EngineError> {
    let raw = params
        .get("core")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|core| !core.is_empty());
    match raw.map(str::to_ascii_lowercase).as_deref() {
        None | Some("stock" | "sing-box" | "singbox" | "fork" | "awg" | "sing-box-awg"
        | "singbox-awg" | "xray" | "xray-core" | "xray_core" | "mihomo" | "clash" | "meta") => Ok(()),
        Some(other) => Err(EngineError::BadCustom {
            name: name.to_string(),
            field: "core".to_string(),
            detail: format!(
                "unknown owning core \"{other}\" (want \"mihomo\"; legacy \"stock\", \"fork\" and \"xray\" are accepted)"
            ),
        }),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn is_ssh_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::Ssh)
}

pub fn is_noise_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::Noise)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwgVersion {
    V2,
    V3,
}

impl AwgVersion {
    pub fn as_str(self) -> &'static str {
        match self {
            AwgVersion::V2 => "2.0",
            AwgVersion::V3 => "3.x",
        }
    }
}

fn awg_version_of(
    display_name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<AwgVersion, EngineError> {
    const FIELD: &str = "awg_version";
    let raw = params.get("awg_version").or_else(|| params.get("version"));
    let text = match raw {
        Some(serde_json::Value::String(text)) => text.trim().to_string(),
        Some(serde_json::Value::Number(number)) => number.to_string(),
        Some(_) => {
            return Err(EngineError::BadAwg {
                name: display_name.to_string(),
                field: FIELD.to_string(),
                detail: "version must be \"2.0\" or \"3.x\"".to_string(),
            });
        }
        None => {
            return Err(EngineError::BadAwg {
                name: display_name.to_string(),
                field: FIELD.to_string(),
                detail: "missing AmneziaWG version (want \"awg_version\": \"2.0\" or \"3.x\")"
                    .to_string(),
            });
        }
    };
    match text.to_ascii_lowercase().as_str() {
        "2" | "2.0" => Ok(AwgVersion::V2),
        "3" | "3.0" | "3.1" | "3.x" => Ok(AwgVersion::V3),
        _ => Err(EngineError::BadAwg {
            name: display_name.to_string(),
            field: FIELD.to_string(),
            detail: format!("unsupported AmneziaWG version \"{text}\" (want \"2.0\" or \"3.x\")"),
        }),
    }
}

fn params_object(
    config: &ProxyConfig,
) -> Result<serde_json::Map<String, serde_json::Value>, EngineError> {
    serde_json::from_str::<serde_json::Value>(&config.params)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .ok_or_else(|| EngineError::InvalidParamsJson {
            name: config.name.clone(),
        })
}

fn json_port_from_value(value: &serde_json::Value) -> Option<u16> {
    match value {
        serde_json::Value::Number(number) => number
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port > 0),
        serde_json::Value::String(text) => text.trim().parse::<u16>().ok().filter(|port| *port > 0),
        _ => None,
    }
}

fn json_port_valid(value: &serde_json::Value) -> bool {
    json_port_from_value(value).is_some()
}

fn str_field<'a>(
    params: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<&'a str> {
    params
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub fn inbound_tag(id: &str) -> String {
    tagged("in", id)
}

pub fn outbound_tag(id: &str) -> String {
    tagged("out", id)
}

fn tagged(prefix: &str, id: &str) -> String {
    format!("{prefix}-{}", sanitize_tag(id))
}

pub fn sanitize_tag(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    PortConflict {
        bind: String,
        port: u16,
        first: String,
        second: String,
    },

    UnsupportedProtocol {
        name: String,
        protocol: String,
    },

    InvalidParamsJson {
        name: String,
    },

    BadParams {
        name: String,
        field: &'static str,
    },

    NoActiveConfigs,

    InvalidGenerated {
        detail: String,
    },

    CheckFailed {
        detail: String,
    },

    MissingBinary {
        binary: String,
        searched: String,
    },

    BadAwg {
        name: String,
        field: String,
        detail: String,
    },

    WrongLayer {
        name: String,
        field: String,
        detail: String,
    },

    BadCustom {
        name: String,
        field: String,
        detail: String,
    },

    ChainViolation {
        name: String,
        detail: String,
    },

    MissingExtraBinary {
        rows: String,
        binary: String,
        searched: String,
    },

    BadExtra {
        name: String,
        field: String,
        detail: String,
    },

    BadPreset {
        name: String,
        detail: String,
    },

    SpawnFailed {
        detail: String,
    },

    /// T-05: the ROW's own listen port is held by something else. Only
    /// this one is row-local: that row cannot start there, the rest of the
    /// batch still can.
    RowPortUnavailable {
        bind: String,
        port: u16,
        name: String,
    },

    /// T-05: a SHARED port (the clash-controller range, the xray-bridge
    /// range) is held. It belongs to no row, so it is never row-local: the
    /// whole apply is refused and the port is named, not a row.
    SharedPortUnavailable {
        bind: String,
        port: u16,
        name: String,
    },

    LanConfirmRequired {
        names: String,
    },

    ReservedPort {
        name: String,
        port: u16,
        range: String,
    },

    BadBind {
        name: String,
        bind: String,
    },

    BadPort {
        name: String,
        detail: String,
    },

    DnsFailure {
        name: String,
        server: String,
    },
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::PortConflict {
                bind,
                port,
                first,
                second,
            } => write!(
                f,
                "port in use: {bind}:{port} already serves \"{first}\"; cannot start \"{second}\""
            ),
            EngineError::UnsupportedProtocol { name, protocol } => write!(
                f,
                "unsupported protocol for \"{name}\": {protocol} (standard set only)"
            ),
            EngineError::InvalidParamsJson { name } => {
                write!(f, "bad stored params for \"{name}\": params are not a JSON object")
            }
            EngineError::BadParams { name, field } => {
                write!(f, "bad stored params for \"{name}\": missing \"{field}\"")
            }
            EngineError::NoActiveConfigs => write!(f, "no active configurations"),
            EngineError::InvalidGenerated { detail } => {
                write!(f, "invalid generated engine config ({detail})")
            }
            EngineError::CheckFailed { detail } => {






                write!(
                    f,
                    "engine config check failed ({})",
                    crate::health::redact_secrets(&strip_ansi_codes(detail))
                )
            }
            EngineError::MissingBinary { binary, searched } => write!(
                f,
                "engine binary not found (looked for {binary} in {searched}); install mihomo — ManyProxy never downloads executables silently"
            ),
            EngineError::BadAwg { name, field, detail } => write!(
                f,
                "bad AmneziaWG params for \"{name}\": \"{field}\" ({detail})"
            ),
            EngineError::WrongLayer { name, field, detail } => write!(
                f,
                "wrong-layer config for \"{name}\": \"{field}\" ({detail})"
            ),
            EngineError::BadCustom { name, field, detail } => write!(
                f,
                "bad custom JSON for \"{name}\": \"{field}\" ({detail})"
            ),
            EngineError::ChainViolation { name, detail } => {
                write!(f, "{CHAIN_EGRESS_RULE} (chain \"{name}\": {detail})")
            }
            EngineError::MissingExtraBinary {
                rows,
                binary,
                searched,
            } => {
                let rows = if rows.trim().is_empty() {
                    "extra-core rows".to_string()
                } else {
                    rows.clone()
                };
                write!(
                    f,
                    "extra-core executable not found for {rows} (looked for {binary} in {searched}); place the user executable in the app directory — ManyProxy never downloads executables silently and never runs it privileged"
                )
            }
            EngineError::BadExtra { name, field, detail } => write!(
                f,
                "bad extra-core slot for \"{name}\": \"{field}\" ({detail})"
            ),
            EngineError::BadPreset { name, detail } => write!(
                f,
                "bad routing preset for \"{name}\": {detail}"
            ),
            EngineError::SpawnFailed { detail } => {
                write!(f, "engine failed to start ({detail})")
            }
            EngineError::RowPortUnavailable { bind, port, name } => write!(
                f,
                "port unavailable: {bind}:{port} is already in use (\"{name}\" cannot start there; another process may hold it)"
            ),
            EngineError::SharedPortUnavailable { bind, port, name } => write!(
                f,
                "shared port unavailable: {bind}:{port} is already in use ({name} needs it; another process may hold it)"
            ),
            EngineError::LanConfirmRequired { names } => write!(
                f,
                "LAN confirm required for {names} (confirm LAN exposure first)"
            ),
            EngineError::ReservedPort { name, port, range } => write!(
                f,
                "port {port} for \"{name}\" is inside the reserved {range} (pick a port outside it)"
            ),
            EngineError::BadBind { name, bind } => write!(
                f,
                "bad bind address for \"{name}\": \"{bind}\" (want an IP address or localhost)"
            ),
            EngineError::BadPort { name, detail } => {
                write!(f, "bad local port for \"{name}\" ({detail})")
            }
            EngineError::DnsFailure { name, server } => write!(
                f,
                "cannot resolve egress server for \"{name}\": \"{server}\" (DNS failure — the name does not resolve, the egress was never reached)"
            ),
        }
    }
}

pub fn is_awg_protocol(protocol: &str) -> bool {
    Protocol::parse(protocol) == Some(Protocol::Amneziawg)
}

fn validate_custom_outbound(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Map<String, serde_json::Value>, EngineError> {
    owning_core_of(name, params)?;
    let mut map = params.clone();
    map.remove("core");
    if str_field(&map, "type").is_none() {
        return Err(EngineError::BadCustom {
            name: name.to_string(),
            field: "type".to_string(),
            detail: "custom outbound needs a sing-box \"type\" (e.g. \"vless\")".to_string(),
        });
    }
    if let Some(port) = map.get("server_port") {
        if !json_port_valid(port) {
            return Err(EngineError::BadCustom {
                name: name.to_string(),
                field: "server_port".to_string(),
                detail: "custom server_port must be 1-65535".to_string(),
            });
        }
    }
    Ok(map)
}

fn custom_full_config(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Value, EngineError> {
    owning_core_of(name, params)?;
    let document = match params.get("config") {
        Some(serde_json::Value::Object(_)) => {
            params.get("config").expect("config object present").clone()
        }
        Some(_) => {
            return Err(EngineError::BadCustom {
                name: name.to_string(),
                field: "config".to_string(),
                detail: "custom full config \"config\" must be a JSON object".to_string(),
            });
        }
        None => serde_json::Value::Object(params.clone()),
    };
    let top = document.as_object().expect("config is an object");

    if let Some((key, path)) = find_system_mutation_key(&document) {
        return Err(EngineError::BadCustom {
            name: name.to_string(),
            field: key.clone(),
            detail: format!(
                "custom full config must not carry \"{key}\" at {path} (no system network mutation)"
            ),
        });
    }
    match top.get("outbounds") {
        Some(serde_json::Value::Array(_)) => {}
        _ => {
            return Err(EngineError::BadCustom {
                name: name.to_string(),
                field: "outbounds".to_string(),
                detail: "custom full config needs an \"outbounds\" array (or wrap it in {\"config\": {...}})".to_string(),
            });
        }
    }
    Ok(document)
}

fn is_bad_extra_exe_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return true;
    }
    if name.contains(['/', '\\', ':']) {
        return true;
    }
    if name.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return true;
    }

    if name.ends_with(['.', ' ']) {
        return true;
    }
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    if (upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.len() == 4
        && upper[3..].bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    false
}

fn validate_extra_row(config: &ProxyConfig) -> Result<(String, String), EngineError> {
    let params = params_object(config)?;
    let exe = params
        .get("exe")
        .or_else(|| params.get("binary"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|exe| !exe.is_empty())
        .ok_or_else(|| EngineError::BadExtra {
            name: config.name.clone(),
            field: "exe".to_string(),
            detail: "extra-core rows need an \"exe\" file name (resolved in the app directory)"
                .to_string(),
        })?;
    if is_bad_extra_exe_name(exe) {
        return Err(EngineError::BadExtra {
            name: config.name.clone(),
            field: "exe".to_string(),
            detail: "extra-core \"exe\" must be a plain file name in the app directory (no paths, streams, device names, or trailing dots/spaces)"
                .to_string(),
        });
    }
    let raw = params.get("config").ok_or_else(|| EngineError::BadExtra {
        name: config.name.clone(),
        field: "config".to_string(),
        detail: "extra-core rows need a \"config\" value passed through to the executable"
            .to_string(),
    })?;
    let config_json = match raw {
        serde_json::Value::String(text) => {
            serde_json::from_str::<serde_json::Value>(text).map_err(|_| EngineError::BadExtra {
                name: config.name.clone(),
                field: "config".to_string(),
                detail: "extra-core \"config\" string must be valid JSON".to_string(),
            })?;
            text.clone()
        }
        serde_json::Value::Object(_) | serde_json::Value::Array(_) => raw.to_string(),
        _ => {
            return Err(EngineError::BadExtra {
                name: config.name.clone(),
                field: "config".to_string(),
                detail: "extra-core \"config\" must be a JSON object or a JSON string".to_string(),
            });
        }
    };
    Ok((exe.to_string(), config_json))
}

pub fn extra_config_json(config: &ProxyConfig) -> Result<String, EngineError> {
    validate_extra_row(config).map(|(_, config_json)| config_json)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainHopKind {
    Standard,
    Custom,
    Extra,
}

#[derive(Debug, Clone)]
pub struct ChainHop {
    pub kind: ChainHopKind,
    pub ref_id: Option<String>,
    pub node: Option<serde_json::Map<String, serde_json::Value>>,

    pub label: String,
}

fn truthy(map: &serde_json::Map<String, serde_json::Value>, key: &str) -> bool {
    map.get(key).is_some_and(|value| match value {
        serde_json::Value::Bool(flag) => *flag,
        serde_json::Value::String(text) => {
            matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        }
        serde_json::Value::Number(number) => number.as_u64().is_some_and(|n| n != 0),
        _ => false,
    })
}

pub fn inline_hop_kind(
    name: &str,
    label: &str,
    map: &serde_json::Map<String, serde_json::Value>,
) -> Result<ChainHopKind, EngineError> {
    let marker = map
        .get("type")
        .or_else(|| map.get("protocol"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if is_chain_protocol(&marker) {
        return Err(EngineError::BadCustom {
            name: name.to_string(),
            field: "nodes".to_string(),
            detail: format!("{label} nests a chain (chains are flat)"),
        });
    }

    if is_extra_core_protocol(&marker) || truthy(map, "extra") || truthy(map, "extracore") {
        return Ok(ChainHopKind::Extra);
    }
    if is_custom_outbound_protocol(&marker)
        || is_custom_config_protocol(&marker)
        || truthy(map, "custom")
    {
        return Ok(ChainHopKind::Custom);
    }
    Ok(ChainHopKind::Standard)
}

pub fn validate_chain_nodes(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<ChainHop>, EngineError> {
    let nodes = match params.get("nodes") {
        Some(serde_json::Value::Array(nodes)) if !nodes.is_empty() => nodes,
        _ => {
            return Err(EngineError::BadCustom {
                name: name.to_string(),
                field: "nodes".to_string(),
                detail: "chain rows need a non-empty \"nodes\" array (id references or inline outbound objects)".to_string(),
            });
        }
    };
    let mut hops = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let label = format!("node {}", index + 1);
        match node {
            serde_json::Value::String(id) => {
                let id = id.trim();
                if id.is_empty() {
                    return Err(EngineError::BadCustom {
                        name: name.to_string(),
                        field: "nodes".to_string(),
                        detail: format!("{label} is an empty id reference"),
                    });
                }
                let protocol = lookup(id).ok_or_else(|| EngineError::BadCustom {
                    name: name.to_string(),
                    field: "nodes".to_string(),
                    detail: format!(
                        "{label} references unknown id \"{id}\" (chain hops reference rows in the same sidecar config or carry inline JSON)"
                    ),
                })?;
                if is_chain_protocol(&protocol) {
                    return Err(EngineError::BadCustom {
                        name: name.to_string(),
                        field: "nodes".to_string(),
                        detail: format!("{label} references chain \"{id}\" (v1 chains are flat)"),
                    });
                }
                let kind = if is_egress_only_protocol(&protocol) {
                    if is_extra_core_protocol(&protocol) {
                        ChainHopKind::Extra
                    } else {
                        ChainHopKind::Custom
                    }
                } else {
                    ChainHopKind::Standard
                };
                hops.push(ChainHop {
                    kind,
                    ref_id: Some(id.to_string()),
                    node: None,
                    label: format!("{label} (\"{id}\")"),
                });
            }
            serde_json::Value::Object(map) => {
                if !map.contains_key("type") && !map.contains_key("protocol") {
                    return Err(EngineError::BadCustom {
                        name: name.to_string(),
                        field: "nodes".to_string(),
                        detail: format!(
                            "{label} is missing \"type\" (inline hops need an outbound type)"
                        ),
                    });
                }
                let kind = inline_hop_kind(name, &label, map)?;
                // An extra core runs its own process: no mihomo proxy can
                // carry it, so an inline extra-core hop is refused at every
                // position rather than filed last-only and then dropped by the
                // generator.
                if kind == ChainHopKind::Extra {
                    return Err(EngineError::BadCustom {
                        name: name.to_string(),
                        field: "nodes".to_string(),
                        detail: format!(
                            "{label} is an extra-core hop: that runs outside the main engine and is never a chain hop"
                        ),
                    });
                }
                hops.push(ChainHop {
                    kind,
                    ref_id: None,
                    node: Some(map.clone()),
                    label,
                });
            }
            _ => {
                return Err(EngineError::BadCustom {
                    name: name.to_string(),
                    field: "nodes".to_string(),
                    detail: format!("{label} must be an id reference or an outbound object"),
                });
            }
        }
    }
    for (index, hop) in hops.iter().enumerate() {
        if index + 1 < hops.len() && hop.kind != ChainHopKind::Standard {
            return Err(EngineError::ChainViolation {
                name: name.to_string(),
                detail: format!(
                    "{} is an Extra/Custom hop mid-chain; egress-only nodes must be last",
                    hop.label
                ),
            });
        }
    }
    Ok(hops)
}

/// Transition-order validation for user-built chains: a non-standard hop
/// (extra-core or custom) is egress-only and must be last, at most one
/// extra-core hop exists per chain, and an autoselector slot never returns
/// (store.rs `chain_hop_rejection` refuses them at slot insert; this
/// re-checks what reaches this layer as defense-in-depth). Pure: touches no
/// config, sidecar, or OS state.
pub fn validate_chain_transition_order(chains: &[(&str, &[ChainHop])]) -> Result<(), EngineError> {
    for (name, hops) in chains {
        let extra_positions: Vec<&str> = hops
            .iter()
            .filter(|hop| hop.kind == ChainHopKind::Extra)
            .map(|hop| hop.label.as_str())
            .collect();
        if extra_positions.len() > 1 {
            return Err(EngineError::ChainViolation {
                name: (*name).to_string(),
                detail: format!(
                    "{} — at most one extracore hop per chain",
                    extra_positions.join(" + ")
                ),
            });
        }
        for hop in hops.iter() {
            if hop.kind != ChainHopKind::Standard {
                continue;
            }
            let Some(node) = hop.node.as_ref() else {
                continue;
            };
            let autoselector = node
                .get("type")
                .or_else(|| node.get("protocol"))
                .and_then(serde_json::Value::as_str)
                .is_some_and(|marker| marker.trim().eq_ignore_ascii_case("autoselector"));
            if autoselector {
                return Err(EngineError::ChainViolation {
                    name: (*name).to_string(),
                    detail: format!(
                        "{} is an autoselector hop — chain hops cannot take an autoselector (chains are flat — pick a concrete row)",
                        hop.label
                    ),
                });
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct ActivationPlan {
    /// Every row the one mihomo document serves: ordinary rows, chain rows,
    /// xray-tagged rows, custom outbounds.
    pub main_rows: Vec<ProxyConfig>,

    pub extras: Vec<ProxyConfig>,

    /// At most one: a custom full-config row replaces the whole document.
    pub replacements: Vec<String>,

    pub replacement_listens: Vec<(String, String, u16)>,

    pub warnings: Vec<String>,

    pub extra_names: String,
}

pub fn validate_activation(configs: &[ProxyConfig]) -> Result<ActivationPlan, EngineError> {
    if configs.is_empty() {
        return Err(EngineError::NoActiveConfigs);
    }

    let mut taken: HashMap<(String, u16), &str> = HashMap::new();
    let mut seen_ids: HashMap<&str, &str> = HashMap::new();
    for config in configs {
        if let Some(first) = seen_ids.get(config.id.as_str()) {
            return Err(EngineError::InvalidGenerated {
                detail: format!(
                    "duplicate id \"{}\" (\"{first}\" and \"{}\")",
                    config.id, config.name
                ),
            });
        }
        seen_ids.insert(config.id.as_str(), config.name.as_str());
        if is_custom_config_protocol(&config.protocol) {
            continue;
        }

        let key = (normalize_bind_key(&config.bind_ip), config.port);
        if let Some(first) = taken.get(&key) {
            return Err(EngineError::PortConflict {
                bind: config.bind_ip.clone(),
                port: config.port,
                first: (*first).to_string(),
                second: config.name.clone(),
            });
        }
        taken.insert(key, config.name.as_str());
    }

    let mut main_rows = Vec::new();
    let mut extras: Vec<ProxyConfig> = Vec::new();
    let mut replacements: Vec<String> = Vec::new();
    let mut replacement_owner: Vec<String> = Vec::new();
    for config in configs {
        let params = params_object(config)?;

        if !is_custom_config_protocol(&config.protocol) {
            validate_listen_for_start(&config.name, &config.bind_ip, config.port)?;
        }
        if is_extra_core_protocol(&config.protocol) {
            validate_extra_row(config)?;
            extras.push(config.clone());
        } else if is_custom_config_protocol(&config.protocol) {
            let document = custom_full_config(&config.name, &params)?;
            if !replacements.is_empty() {
                return Err(EngineError::BadCustom {
                    name: config.name.clone(),
                    field: "config".to_string(),
                    detail: format!(
                        "only one custom full-config per engine (\"{}\" already replaces the main config)",
                        replacement_owner.first().cloned().unwrap_or_default()
                    ),
                });
            }
            replacements.push(document.to_string());
            replacement_owner.push(config.name.clone());
        } else if is_custom_outbound_protocol(&config.protocol) {
            validate_custom_outbound(&config.name, &params)?;
            main_rows.push(config.clone());
        } else if is_chain_protocol(&config.protocol) {
            main_rows.push(config.clone());
        } else {
            let canonical = mihomo_serves_protocol(&config.protocol);
            if !canonical && !is_direct_protocol(&config.protocol) {
                return Err(EngineError::UnsupportedProtocol {
                    name: config.name.clone(),
                    protocol: config.protocol.clone(),
                });
            }
            if !canonical {
                // direct still serves: build_mihomo_config emits a
                // `type: direct` proxy for it, so chains may reference it.
                main_rows.push(config.clone());
                continue;
            }
            let proxy_name = mihomo_proxy_name(&config.id);
            mihomo_proxy_for_params(&proxy_name, &config.protocol, &params, None, &config.name)?;
            main_rows.push(config.clone());
        }
    }
    // A full-config row replaces the whole document; any sibling row would be
    // silently dropped from it, so the combination is refused.
    if !replacements.is_empty() && !main_rows.is_empty() {
        return Err(EngineError::BadCustom {
            name: replacement_owner.first().cloned().unwrap_or_default(),
            field: "config".to_string(),
            detail: format!(
                "custom full-config also claims {} row(s); stop or move them",
                main_rows.len()
            ),
        });
    }

    let main_ids: HashSet<&str> = main_rows.iter().map(|row| row.id.as_str()).collect();
    let by_id: HashMap<&str, &ProxyConfig> =
        configs.iter().map(|row| (row.id.as_str(), row)).collect();
    let mut chain_transitions: Vec<(&str, Vec<ChainHop>)> = Vec::new();
    for config in configs {
        if !is_chain_protocol(&config.protocol) {
            continue;
        }
        let params = params_object(config)?;
        let hops = validate_chain_nodes(&config.name, &params, &|id| {
            by_id.get(id).map(|row| row.protocol.clone())
        })?;
        chain_transitions.push((config.name.as_str(), hops.clone()));
        for hop in &hops {
            if let Some(id) = hop.ref_id.as_deref() {
                if !main_ids.contains(id) {
                    return Err(EngineError::BadCustom {
                        name: config.name.clone(),
                        field: "nodes".to_string(),
                        detail: format!(
                            "{} references \"{id}\" outside the main document (Extra and full-config rows are never chain hops)",
                            hop.label
                        ),
                    });
                }
            }
        }
    }

    let chain_views: Vec<(&str, &[ChainHop])> = chain_transitions
        .iter()
        .map(|(name, hops)| (*name, hops.as_slice()))
        .collect();
    validate_chain_transition_order(&chain_views)?;

    let mut replacement_listens: Vec<(String, String, u16)> = Vec::new();
    for config in configs {
        if !is_custom_config_protocol(&config.protocol) {
            continue;
        }
        let Ok(params) = params_object(config) else {
            continue;
        };
        let Ok(document) = custom_full_config(&config.name, &params) else {
            continue;
        };
        for (bind, port) in custom_config_listens(&document) {
            let key = (normalize_bind_key(&bind), port);
            if let Some(first) = taken.get(&key) {
                return Err(EngineError::PortConflict {
                    bind,
                    port,
                    first: (*first).to_string(),
                    second: config.name.clone(),
                });
            }
            taken.insert(key, config.name.as_str());
            replacement_listens.push((config.name.clone(), bind, port));
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    for config in configs {
        if let Ok(params) = params_object(config) {
            warnings.extend(typo_hints_for(&config.name, &config.protocol, &params));
        }
    }
    warnings.sort();
    warnings.dedup();
    let quoted = |rows: &[ProxyConfig]| {
        rows.iter()
            .map(|row| format!("\"{}\"", row.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let extra_names = quoted(&extras);
    Ok(ActivationPlan {
        main_rows,
        extras,
        replacements,
        replacement_listens,
        warnings,
        extra_names,
    })
}

/// True when the mihomo generator serves this protocol in the main document.
/// `validate_activation` reads `false` as "refuse to start", and
/// `store::chain_hop_rule` reads the same answer as "never a chain hop", so
/// the editor can never offer a row Start refuses. This stays narrower than
/// `Protocol`: the kinds that run their own process or have no mihomo
/// outbound type are refused here. Tailscale and MASQUE sit outside the
/// picker (the importer rejects their links) and are refused too: mihomo's
/// MASQUE type needs a local address no stored row carries, and Tailscale
/// joins a mesh rather than proxying. OpenVPN is served: the importer builds
/// its rows from `.ovpn` files with an inline `ca` PEM block.
pub(crate) fn mihomo_serves_protocol(protocol: &str) -> bool {
    let Some(parsed) = Protocol::parse(protocol) else {
        return false;
    };
    matches!(
        parsed,
        Protocol::Vless
            | Protocol::Vmess
            | Protocol::Trojan
            | Protocol::Shadowsocks
            | Protocol::Hysteria2
            | Protocol::Hysteria
            | Protocol::Tuic
            | Protocol::Wireguard
            | Protocol::Amneziawg
            | Protocol::Socks
            | Protocol::Snell
            | Protocol::AnyTls
            | Protocol::Ssh
            | Protocol::Http
            | Protocol::Https
            | Protocol::Naive
            | Protocol::Xray
            | Protocol::CustomOutbound
            | Protocol::Mieru
            | Protocol::TrustTunnel
            | Protocol::OpenVpn
    )
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationEntry {
    pub config_id: String,
    pub inbound_tag: String,
    pub outbound_tag: String,
}

#[derive(Debug, Clone)]
pub struct GeneratedConfig {
    pub json: String,
}

impl GeneratedConfig {
    #[cfg(any(test, feature = "test-support"))]
    pub fn value(&self) -> serde_json::Value {
        serde_json::from_str(&self.json).expect("generated config is valid JSON")
    }
}

pub const MIHOMO_BINARY_BASE: &str = "mihomo";

/// UI shims for the retired sidecars. The names stay listed so old installs'
/// engines are still reaped on startup; the resolvers always refuse because
/// the app no longer ships those binaries.
pub fn fork_binary_file_name() -> String {
    if cfg!(windows) {
        format!("{FORK_BINARY_BASE}.exe")
    } else {
        FORK_BINARY_BASE.to_string()
    }
}

pub fn resolve_fork_binary() -> Result<PathBuf, EngineError> {
    Err(EngineError::MissingBinary {
        binary: fork_binary_file_name(),
        searched: "not shipped (rows run in the mihomo engine)".to_string(),
    })
}

pub fn xray_binary_file_name() -> String {
    if cfg!(windows) {
        format!("{XRAY_BINARY_BASE}.exe")
    } else {
        XRAY_BINARY_BASE.to_string()
    }
}

pub fn resolve_xray_binary() -> Result<PathBuf, EngineError> {
    Err(EngineError::MissingBinary {
        binary: xray_binary_file_name(),
        searched: "not shipped (rows run in the mihomo engine)".to_string(),
    })
}

/// The mihomo proxy `name` for a row: `out-<sanitized id>`. Row ids are
/// rowid integers, so names are unique per row and can never collide with
/// mihomo's built-in names (`DIRECT`, `REJECT`, ...); a collision with
/// another row's tag would mean duplicate ids, which `validate_activation`
/// refuses first.
fn mihomo_proxy_name(id: &str) -> String {
    outbound_tag(id)
}

/// Top-level keys a generated mihomo document must never carry: each one is
/// system mutation, external control, or routing the product forbids. The
/// no-mutation test walks this list over the parsed document.
const MIHOMO_FORBIDDEN_KEYS: &[&str] = &[
    "tun",
    "dns",
    "system-proxy",
    "external-controller",
    "external-ui",
    "sniffer",
    "hosts",
    "sub-rules",
    "rule-providers",
    "geox-url",
    "tproxy-port",
    "redir-port",
    "mixed-port",
    "socks-port",
    "port",
    "iptables",
];

fn bad_option(name: &str, field: &str, detail: &str) -> EngineError {
    EngineError::BadCustom {
        name: name.to_string(),
        field: field.to_string(),
        detail: detail.to_string(),
    }
}

/// Every params key some protocol arm of `mihomo_proxy_for_params` reads. A
/// key outside this set has no mihomo mapping and generation fails loud on
/// it, so an imported setting can never silently vanish.
const MIHOMO_CONSUMED_KEYS: &[&str] = &[
    "server",
    "server_port",
    "server_ports",
    "address",
    "local_address",
    "uuid",
    "password",
    "username",
    "user",
    "token",
    "method",
    "type",
    "tag",
    "tls",
    "security",
    "encryption",
    "sni",
    "peer",
    "alpn",
    "fp",
    "fingerprint",
    "network",
    "transport",
    "path",
    "host",
    "headers",
    "header_type",
    "headerType",
    "headertype",
    "mode",
    "serviceName",
    "service_name",
    "flow",
    "packet_encoding",
    "packetEncoding",
    "public_key",
    "publickey",
    "peer_public_key",
    "private_key",
    "privatekey",
    "pre_shared_key",
    "preshared_key",
    "presharedkey",
    "allowed_ips",
    "allowedips",
    "persistent_keepalive",
    "persistent_keepalive_interval",
    "mtu",
    "reserved",
    "workers",
    "dns",
    "pbk",
    "sid",
    "auth",
    "auth_str",
    "up",
    "down",
    "up_mbps",
    "down_mbps",
    "upmbps",
    "downmbps",
    "obfs",
    "obfs_password",
    "obfs-password",
    "obfs_host",
    "obfs-host",
    "obfs_mode",
    "obfs-mode",
    "userkey",
    "reuse",
    "ports",
    "hop_interval",
    "congestion_control",
    "congestion-controller",
    "udp_relay_mode",
    "udp-relay-mode",
    "alter_id",
    "aid",
    "insecure",
    "allowInsecure",
    "allow_insecure",
    "allowinsecure",
    "skip-cert-verify",
    "skip_cert_verify",
    "disable_sni",
    "disable-sni",
    "support-x25519mlkem768",
    "cert_pinning",
    "ed",
    "eh",
    "udp_over_tcp",
    "udp-over-tcp",
    "uot",
    "udp_over_tcp_version",
    "udp-over-tcp-version",
    "mux",
    "ech",
    "auth_key",
    "auth-key",
    "authkey",
    "control_url",
    "control-url",
    "controlurl",
    "ca",
    "private_key_pass",
    "psk",
    "version",
    "awg_version",
    "jc",
    "jmin",
    "jmax",
    "s1",
    "s2",
    "s3",
    "s4",
    "h1",
    "h2",
    "h3",
    "h4",
    "i1",
    "i2",
    "i3",
    "i4",
    "i5",
    "headerprotectionkey",
    "contentpaddingaddition",
    "rekeyaftertime",
    "rekeytimeout",
    "rejectaftertime",
    "keepalivetimeout",
    "maxhandshakeattempts",
    "randomtrailers",
    "disablecookies",
    // openvpn outbound params (the importer builds these from .ovpn files)
    "proto",
    "cipher",
    "data_ciphers",
    "tls_crypt",
    "tls_auth",
    "key_direction",
    "core",
];

fn split_alpn(raw: Option<String>) -> Vec<serde_json::Value> {
    raw.map(|text| {
        text.split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| serde_json::Value::String(entry.to_string()))
            .collect()
    })
    .unwrap_or_default()
}

fn param_truthy(params: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> bool {
    keys.iter().any(|key| {
        params.get(*key).is_some_and(|value| match value {
            serde_json::Value::Bool(flag) => *flag,
            serde_json::Value::String(text) => matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on" | "enabled"
            ),
            serde_json::Value::Number(number) => number.as_u64().is_some_and(|n| n != 0),
            _ => false,
        })
    })
}

fn split_csv_strings(raw: &str) -> Vec<serde_json::Value> {
    raw.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| serde_json::Value::String(entry.to_string()))
        .collect()
}

/// TLS settings shared by every TLS-capable proxy type. `security=reality`
/// needs a `client-fingerprint` (mihomo refuses REALITY without uTLS), so it
/// defaults to chrome; mihomo keeps the server's `skip-cert-verify` spelling
/// for the importer's `insecure` family.
fn mihomo_tls_fields(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<(String, serde_json::Value)>, EngineError> {
    let bad = |field: &str, detail: String| bad_option(name, field, &detail);
    let security = str_field(params, "security")
        .or_else(|| str_field(params, "tls"))
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    match security.as_str() {
        "" | "none" => return Ok(Vec::new()),
        "tls" | "xtls" => {}
        "reality" => {}
        other => {
            return Err(bad(
                "security",
                format!("unknown security \"{other}\" (want \"tls\", \"reality\", or \"none\")"),
            ))
        }
    }
    let mut fields = vec![("tls".to_string(), serde_json::Value::Bool(true))];
    let disable_sni = param_truthy(params, &["disable_sni", "disable-sni"]);
    if !disable_sni {
        let server_name = str_field(params, "sni")
            .or_else(|| str_field(params, "peer"))
            .map(str::to_string);
        if let Some(server_name) = server_name {
            fields.push((
                "servername".to_string(),
                serde_json::Value::String(server_name),
            ));
        }
    }
    if param_truthy(
        params,
        &[
            "allowInsecure",
            "allow_insecure",
            "allowinsecure",
            "insecure",
            "skip-cert-verify",
            "skip_cert_verify",
        ],
    ) {
        fields.push((
            "skip-cert-verify".to_string(),
            serde_json::Value::Bool(true),
        ));
    }
    let alpn = split_alpn(str_field(params, "alpn").map(str::to_string));
    if !alpn.is_empty() {
        fields.push(("alpn".to_string(), serde_json::Value::Array(alpn)));
    }
    // ECH: only a native mihomo-shaped object passes through; the string
    // forms the sing-box translator accepted have no mihomo mapping.
    if let Some(ech) = params.get("ech") {
        match ech {
            serde_json::Value::Object(map) => {
                let mut ech_opts = serde_json::Map::new();
                ech_opts.insert("enable".to_string(), serde_json::Value::Bool(true));
                if let Some(config) = map.get("config").filter(|value| !value.is_null()) {
                    ech_opts.insert("config".to_string(), config.clone());
                }
                fields.push(("ech-opts".to_string(), serde_json::Value::Object(ech_opts)));
            }
            serde_json::Value::Null => {}
            _ => {
                return Err(bad(
                    "ech",
                    "ech must be a JSON object with \"enable\"/\"config\" (mihomo has no string-ech mapping)".to_string(),
                ))
            }
        }
    }
    if let Some(cert_pin) = str_field(params, "cert_pinning") {
        fields.push((
            "fingerprint".to_string(),
            serde_json::Value::String(cert_pin.to_string()),
        ));
    }
    if security == "reality" {
        let public_key = str_field(params, "pbk").ok_or_else(|| {
            bad(
                "pbk",
                "reality needs a \"pbk\" public key (mihomo reality-opts.public-key)".to_string(),
            )
        })?;
        let mut reality = serde_json::Map::new();
        reality.insert(
            "public-key".to_string(),
            serde_json::Value::String(public_key.to_string()),
        );
        if let Some(short_id) = str_field(params, "sid") {
            reality.insert(
                "short-id".to_string(),
                serde_json::Value::String(short_id.to_string()),
            );
        }
        if param_truthy(params, &["support-x25519mlkem768"]) {
            reality.insert(
                "support-x25519mlkem768".to_string(),
                serde_json::Value::Bool(true),
            );
        }
        fields.push((
            "reality-opts".to_string(),
            serde_json::Value::Object(reality),
        ));
        // REALITY is uTLS-based; mihomo refuses it without a fingerprint.
        let fingerprint = str_field(params, "fp")
            .or_else(|| str_field(params, "fingerprint"))
            .unwrap_or("chrome");
        fields.push((
            "client-fingerprint".to_string(),
            serde_json::Value::String(fingerprint.to_string()),
        ));
    } else if let Some(fingerprint) =
        str_field(params, "fp").or_else(|| str_field(params, "fingerprint"))
    {
        fields.push((
            "client-fingerprint".to_string(),
            serde_json::Value::String(fingerprint.to_string()),
        ));
    }
    Ok(fields)
}

fn strip_ws_early_data_from_path(raw: &str) -> (String, Option<u64>, Option<String>) {
    let Some((base, query)) = raw.split_once('?') else {
        return (raw.to_string(), None, None);
    };
    let mut ed_val = None;
    let mut eh_val = None;
    let mut kept = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if key.eq_ignore_ascii_case("ed") {
            if let Ok(parsed) = value.trim().parse::<u64>() {
                if parsed > 0 {
                    ed_val = Some(parsed);
                    continue;
                }
            }
        } else if key.eq_ignore_ascii_case("eh") && !value.trim().is_empty() {
            eh_val = Some(value.trim().to_string());
            continue;
        }
        kept.push(pair);
    }
    let clean_path = if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    };
    (clean_path, ed_val, eh_val)
}

/// One transport mapping: the ManyProxy `network` value to mihomo's `network`
/// plus its opts field. `Some(("network", "opts-field", opts))`.
fn mihomo_transport_fields(
    name: &str,
    network: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<(&'static str, &'static str, serde_json::Value)>, EngineError> {
    let bad = |field: &str, detail: String| bad_option(name, field, &detail);
    let path = str_field(params, "path").map(str::to_string);
    let host = str_field(params, "host").map(str::to_string);
    let service_name = str_field(params, "serviceName")
        .or_else(|| str_field(params, "service_name"))
        .map(str::to_string);
    if params.contains_key("headers") {
        let trivial = match params.get("headers") {
            None | Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::String(text)) => text.trim().is_empty(),
            Some(serde_json::Value::Object(map)) => map.is_empty(),
            Some(serde_json::Value::Array(items)) => items.is_empty(),
            Some(_) => false,
        };
        if !trivial {
            return Err(bad(
                "headers",
                "custom transport headers have no mihomo mapping (only `host` maps to the Host header)".to_string(),
            ));
        }
    }
    let opts = match network.to_ascii_lowercase().as_str() {
        "" | "tcp" | "raw" | "none" => return Ok(None),
        "ws" | "websocket" => {
            let mut ws = serde_json::Map::new();
            let mut early_data = None;
            let mut early_header = str_field(params, "eh")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            if let Some(raw_ed) = str_field(params, "ed") {
                let parsed = raw_ed.trim().parse::<u64>().map_err(|_| {
                    bad(
                        "ed",
                        format!("WebSocket early data \"ed\" must be a non-negative integer (got \"{raw_ed}\")"),
                    )
                })?;
                if parsed > 0 {
                    early_data = Some(parsed);
                }
            }
            if let Some(raw_path) = path {
                let (clean_path, embedded_ed, embedded_eh) = strip_ws_early_data_from_path(&raw_path);
                if early_data.is_none() {
                    early_data = embedded_ed;
                }
                if early_header.is_none() {
                    early_header = embedded_eh;
                }
                if !clean_path.is_empty() {
                    ws.insert("path".to_string(), serde_json::Value::String(clean_path));
                }
            }
            if let Some(med) = early_data {
                ws.insert("max-early-data".to_string(), serde_json::Value::Number(med.into()));
                let header_name =
                    early_header.unwrap_or_else(|| "Sec-WebSocket-Protocol".to_string());
                ws.insert(
                    "early-data-header-name".to_string(),
                    serde_json::Value::String(header_name),
                );
            }
            if let Some(host) = host {
                let mut headers = serde_json::Map::new();
                headers.insert("Host".to_string(), serde_json::Value::String(host));
                ws.insert("headers".to_string(), serde_json::Value::Object(headers));
            }
            ("ws", "ws-opts", serde_json::Value::Object(ws))
        }
        "grpc" | "gun" => {
            let mut grpc = serde_json::Map::new();
            if let Some(service) = service_name.or(path).or(host) {
                grpc.insert(
                    "grpc-service-name".to_string(),
                    serde_json::Value::String(service),
                );
            }
            ("grpc", "grpc-opts", serde_json::Value::Object(grpc))
        }
        "httpupgrade" => {
            let mut upgrade = serde_json::Map::new();
            if let Some(host) = host {
                upgrade.insert("host".to_string(), serde_json::Value::String(host));
            }
            if let Some(path) = path {
                upgrade.insert("path".to_string(), serde_json::Value::String(path));
            }
            ("httpupgrade", "http-upgrade-opts", serde_json::Value::Object(upgrade))
        }
        "http" => {
            let mut http = serde_json::Map::new();
            if let Some(method) = str_field(params, "method") {
                http.insert(
                    "method".to_string(),
                    serde_json::Value::String(method.to_string()),
                );
            }
            if let Some(path) = path {
                let paths = split_csv_strings(&path);
                if !paths.is_empty() {
                    http.insert("path".to_string(), serde_json::Value::Array(paths));
                }
            }
            if let Some(host) = host {
                let hosts = split_csv_strings(&host);
                if !hosts.is_empty() {
                    let mut headers = serde_json::Map::new();
                    headers.insert("Host".to_string(), serde_json::Value::Array(hosts));
                    http.insert("headers".to_string(), serde_json::Value::Object(headers));
                }
            }
            ("http", "http-opts", serde_json::Value::Object(http))
        }
        "h2" => {
            let mut h2 = serde_json::Map::new();
            if let Some(path) = path {
                h2.insert("path".to_string(), serde_json::Value::String(path));
            }
            if let Some(host) = host {
                let hosts = split_csv_strings(&host);
                if !hosts.is_empty() {
                    h2.insert("host".to_string(), serde_json::Value::Array(hosts));
                }
            }
            ("h2", "h2-opts", serde_json::Value::Object(h2))
        }
        "xhttp" | "splithttp" => {
            let mut xhttp = serde_json::Map::new();
            if let Some(path) = path {
                xhttp.insert("path".to_string(), serde_json::Value::String(path));
            }
            if let Some(host) = host {
                xhttp.insert("host".to_string(), serde_json::Value::String(host));
            }
            if let Some(mode) = str_field(params, "mode") {
                xhttp.insert("mode".to_string(), serde_json::Value::String(mode.to_string()));
            }
            ("xhttp", "xhttp-opts", serde_json::Value::Object(xhttp))
        }
        other => {
            return Err(bad(
                "network",
                format!(
                    "transport \"{other}\" has no mihomo mapping (want tcp, ws, grpc, http, h2, httpupgrade, or xhttp)"
                ),
            ))
        }
    };
    Ok(Some(opts))
}

/// `mux: on` becomes mihomo's `smux` block. The sing-box `multiplex` shapes
/// have no direct mapping; only the on/off switch the fold stores maps.
fn mihomo_smux_field(
    name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<Option<(String, serde_json::Value)>, EngineError> {
    let Some(mode) = str_field(params, "mux") else {
        return Ok(None);
    };
    let mode = mode.to_ascii_lowercase();
    match mode.as_str() {
        "on" => {
            let mut smux = serde_json::Map::new();
            smux.insert("enabled".to_string(), serde_json::Value::Bool(true));
            Ok(Some(("smux".to_string(), serde_json::Value::Object(smux))))
        }
        "off" | "" => Ok(None),
        other => Err(bad_option(
            name,
            "mux",
            &format!("\"mux\" must be \"on\" or \"off\" for mihomo (got \"{other}\")"),
        )),
    }
}

/// AmneziaWG obfuscation: the v2 jc/jmin/jmax/s1-s4/h1-h4 keys map by name,
/// the v3-only keys use mihomo's kebab-case spellings inside
/// `amnezia-wg-option` with `version: 3`.
fn mihomo_amnezia_option(
    display_name: &str,
    params: &serde_json::Map<String, serde_json::Value>,
    version: AwgVersion,
) -> Result<serde_json::Map<String, serde_json::Value>, EngineError> {
    let mut option = serde_json::Map::new();
    option.insert(
        "version".to_string(),
        serde_json::Value::Number(
            match version {
                AwgVersion::V2 => 2,
                AwgVersion::V3 => 3,
            }
            .into(),
        ),
    );
    // mihomo's AmneziaWGOption types jc/jmin/jmax/s1-s4 as ints and h1-h4 /
    // the i-keys as strings; the stored params are all strings, so the
    // numeric fields coerce.
    for key in ["jc", "jmin", "jmax", "s1", "s2", "s3", "s4"] {
        let raw = params.get(key).filter(|value| !value.is_null());
        if let Some(value) = raw {
            let coerced = match value {
                serde_json::Value::String(text) => match text.trim().parse::<u64>() {
                    Ok(number) => serde_json::Value::Number(number.into()),
                    Err(_) => value.clone(),
                },
                other => other.clone(),
            };
            option.insert(key.to_string(), coerced);
        }
    }
    for key in ["h1", "h2", "h3", "h4"] {
        if let Some(value) = params.get(key).filter(|value| !value.is_null()) {
            option.insert(key.to_string(), value.clone());
        }
    }
    // AmneziaWG 1.5+/3.x extended keys, spelled mihomo's way.
    for (param_key, option_key) in [
        ("i1", "i1"),
        ("i2", "i2"),
        ("i3", "i3"),
        ("i4", "i4"),
        ("i5", "i5"),
        ("headerprotectionkey", "header-protection-key"),
        ("contentpaddingaddition", "content-padding-addition"),
        ("rekeyaftertime", "rekey-after-time"),
        ("rekeytimeout", "rekey-timeout"),
        ("rejectaftertime", "reject-after-time"),
        ("keepalivetimeout", "keepalive-timeout"),
        ("maxhandshakeattempts", "max-handshake-attempts"),
        ("randomtrailers", "random-trailers"),
        ("disablecookies", "disable-cookies"),
    ] {
        if let Some((actual_key, value)) = params
            .iter()
            .find(|(k, v)| k.eq_ignore_ascii_case(param_key) && !v.is_null())
        {
            if version == AwgVersion::V2 {
                return Err(EngineError::BadAwg {
                    name: display_name.to_string(),
                    field: actual_key.clone(),
                    detail: format!(
                        "\"{actual_key}\" is an AmneziaWG 3.x field but this row is version \"2.0\""
                    ),
                });
            }
            option.insert(option_key.to_string(), value.clone());
        }
    }
    Ok(option)
}

/// One `proxies:` entry per row or chain hop. `dialer` names the next hop for
/// chains (`dialer-proxy`), `None` for ordinary rows.
fn mihomo_proxy_for_params(
    name: &str,
    protocol: &str,
    params: &serde_json::Map<String, serde_json::Value>,
    dialer: Option<&str>,
    display_name: &str,
) -> Result<serde_json::Map<String, serde_json::Value>, EngineError> {
    let bad_param = |field: &'static str| EngineError::BadParams {
        name: display_name.to_string(),
        field,
    };
    let parsed = Protocol::parse(protocol).ok_or_else(|| EngineError::UnsupportedProtocol {
        name: display_name.to_string(),
        protocol: protocol.to_string(),
    })?;
    let server = str_field(params, "server")
        .ok_or_else(|| bad_param("server"))?
        .to_string();
    let server_port = params
        .get("server_port")
        .and_then(json_port_from_value)
        .ok_or_else(|| bad_param("server_port"))?;
    let tls_sni_key = match parsed {
        Protocol::Trojan
        | Protocol::Hysteria2
        | Protocol::Hysteria
        | Protocol::Tuic
        | Protocol::Socks
        | Protocol::Http
        | Protocol::Https
        | Protocol::Naive
        | Protocol::AnyTls
        | Protocol::TrustTunnel => "sni",
        _ => "servername",
    };
    let normalize_tls = |fields: Vec<(String, serde_json::Value)>| {
        fields
            .into_iter()
            .map(|(k, v)| {
                let key = if k == "servername" {
                    tls_sni_key.to_string()
                } else {
                    k
                };
                (key, v)
            })
            .collect::<Vec<_>>()
    };
    let bad_opt = |field: &str, detail: &str| bad_option(display_name, field, detail);

    let mut node = serde_json::Map::new();
    node.insert(
        "name".to_string(),
        serde_json::Value::String(name.to_string()),
    );
    if let Some(dialer) = dialer {
        node.insert(
            "dialer-proxy".to_string(),
            serde_json::Value::String(dialer.to_string()),
        );
    }

    match parsed {
        Protocol::Vless | Protocol::Trojan | Protocol::Vmess => {
            let clash_type = match parsed {
                Protocol::Vless => "vless",
                Protocol::Trojan => "trojan",
                _ => "vmess",
            };
            node.insert(
                "type".to_string(),
                serde_json::Value::String(clash_type.to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            match parsed {
                Protocol::Trojan => {
                    node.insert(
                        "password".to_string(),
                        serde_json::Value::String(
                            str_field(params, "password")
                                .ok_or_else(|| bad_param("password"))?
                                .to_string(),
                        ),
                    );
                }
                _ => {
                    node.insert(
                        "uuid".to_string(),
                        serde_json::Value::String(
                            str_field(params, "uuid")
                                .ok_or_else(|| bad_param("uuid"))?
                                .to_string(),
                        ),
                    );
                }
            }
            if parsed == Protocol::Vmess {
                // mihomo spells the vmess cipher `cipher` and the alter id
                // `alterId`; the stored params use the sing-box spellings.
                let cipher = str_field(params, "encryption")
                    .or_else(|| str_field(params, "security"))
                    .unwrap_or("auto");
                node.insert(
                    "cipher".to_string(),
                    serde_json::Value::String(cipher.to_string()),
                );
                if let Some(aid) = params
                    .get("alter_id")
                    .or_else(|| params.get("aid"))
                    .and_then(|value| match value {
                        serde_json::Value::Number(number) => number.as_u64(),
                        serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
                        _ => None,
                    })
                {
                    node.insert("alterId".to_string(), serde_json::Value::Number(aid.into()));
                }
            }
            if parsed == Protocol::Vless {
                // VLESS `encryption` passes through (post-quantum values are
                // one string, mihomo validates them); `none` is the default
                // mihomo expects and is omitted. A non-string value is a
                // stored-shape bug, refused loudly.
                match params.get("encryption") {
                    None | Some(serde_json::Value::Null) => {}
                    Some(serde_json::Value::String(value))
                        if value.trim().is_empty()
                            || value.trim().eq_ignore_ascii_case("none") => {}
                    Some(serde_json::Value::String(value)) => {
                        node.insert(
                            "encryption".to_string(),
                            serde_json::Value::String(value.trim().to_string()),
                        );
                    }
                    Some(_) => {
                        return Err(bad_option(
                            display_name,
                            "encryption",
                            "vless \"encryption\" must be a string (\"none\" or a mihomo encryption value)",
                        ))
                    }
                }
                if let Some(flow) = str_field(params, "flow") {
                    node.insert(
                        "flow".to_string(),
                        serde_json::Value::String(flow.to_string()),
                    );
                }
            }
            if let Some(packet_encoding) =
                str_field(params, "packet_encoding").or_else(|| str_field(params, "packetEncoding"))
            {
                node.insert(
                    "packet-encoding".to_string(),
                    serde_json::Value::String(packet_encoding.to_string()),
                );
            }
            if parsed == Protocol::Vmess {
                // In vmess params `security` names the cipher, never TLS, and
                // `tls` may arrive as a bool; the mapper reads strings, so
                // fold the bool into `security` before mapping.
                let mut tls_params = params.clone();
                tls_params.remove("security");
                if tls_params
                    .get("tls")
                    .is_some_and(serde_json::Value::is_boolean)
                {
                    let on = tls_params
                        .get("tls")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    tls_params.insert(
                        "tls".to_string(),
                        serde_json::Value::String(if on { "tls" } else { "none" }.to_string()),
                    );
                }
                for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &tls_params)?) {
                    node.insert(key, value);
                }
            } else if parsed == Protocol::Trojan {
                // Trojan is TLS-only in mihomo: default the block on so sni,
                // alpn and insecure still map when no `security` was stored.
                let mut tls_params = params.clone();
                if !tls_params.contains_key("security") {
                    tls_params.insert(
                        "security".to_string(),
                        serde_json::Value::String("tls".to_string()),
                    );
                }
                for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &tls_params)?) {
                    node.insert(key, value);
                }
            } else {
                for (key, value) in normalize_tls(mihomo_tls_fields(display_name, params)?) {
                    node.insert(key, value);
                }
            }
            let mut network = str_field(params, "network").unwrap_or("").to_string();
            if let Some(header_raw) = str_field(params, "header_type")
                .or_else(|| str_field(params, "headerType"))
                .or_else(|| str_field(params, "headertype"))
            {
                match header_raw.trim().to_ascii_lowercase().as_str() {
                    "" | "none" => {}
                    "http" => match network.to_ascii_lowercase().as_str() {
                        "" | "tcp" | "raw" | "none" => {
                            network = "http".to_string();
                        }
                        other => {
                            return Err(bad_opt(
                                    "header_type",
                                    &format!(
                                        "header_type \"http\" is only compatible with tcp transport (got network \"{other}\")"
                                    ),
                                ));
                        }
                    },
                    other => {
                        return Err(bad_opt(
                            "header_type",
                            &format!("unknown header_type \"{other}\" (want \"none\" or \"http\")"),
                        ));
                    }
                }
            }
            if matches!(
                network.to_ascii_lowercase().as_str(),
                "" | "tcp" | "raw" | "none"
            ) {
                // no transport
            } else if let Some((network_name, opts_field, opts_value)) =
                mihomo_transport_fields(display_name, &network, params)?
            {
                node.insert(
                    "network".to_string(),
                    serde_json::Value::String(network_name.to_string()),
                );
                node.insert(opts_field.to_string(), opts_value);
            }
            if let Some((field, value)) = mihomo_smux_field(display_name, params)? {
                node.insert(field, value);
            }
        }
        Protocol::Shadowsocks => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("ss".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            node.insert(
                "cipher".to_string(),
                serde_json::Value::String(
                    str_field(params, "method")
                        .ok_or_else(|| bad_param("method"))?
                        .to_string(),
                ),
            );
            node.insert(
                "password".to_string(),
                serde_json::Value::String(
                    str_field(params, "password")
                        .ok_or_else(|| bad_param("password"))?
                        .to_string(),
                ),
            );
            if str_field(params, "plugin").is_some() {
                return Err(bad_opt(
                        "plugin",
                        "shadowsocks plugins need their executable beside the engine (mihomo check fails without it)",
                    ));
            }
            if param_truthy(params, &["udp_over_tcp", "udp-over-tcp", "uot"]) {
                node.insert("udp-over-tcp".to_string(), serde_json::Value::Bool(true));
            }
            if let Some(version) = params
                .get("udp_over_tcp_version")
                .or_else(|| params.get("udp-over-tcp-version"))
                .and_then(|value| match value {
                    serde_json::Value::Number(number) => number.as_u64(),
                    serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
                    _ => None,
                })
            {
                node.insert(
                    "udp-over-tcp-version".to_string(),
                    serde_json::Value::Number(version.into()),
                );
            }
            if let Some((field, value)) = mihomo_smux_field(display_name, params)? {
                node.insert(field, value);
            }
        }
        Protocol::Hysteria2 => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("hysteria2".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            let password = str_field(params, "password")
                .or_else(|| str_field(params, "auth"))
                .ok_or_else(|| bad_param("password"))?;
            node.insert(
                "password".to_string(),
                serde_json::Value::String(password.to_string()),
            );
            if let Some(up) = params
                .get("up_mbps")
                .or_else(|| params.get("upmbps"))
                .or_else(|| params.get("up"))
                .and_then(|value| match value {
                    serde_json::Value::Number(number) => number.as_u64(),
                    serde_json::Value::String(text) => text
                        .trim()
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse::<u64>()
                        .ok(),
                    _ => None,
                })
            {
                node.insert("up".to_string(), serde_json::Value::Number(up.into()));
            }
            if let Some(down) = params
                .get("down_mbps")
                .or_else(|| params.get("downmbps"))
                .or_else(|| params.get("down"))
                .and_then(|value| match value {
                    serde_json::Value::Number(number) => number.as_u64(),
                    serde_json::Value::String(text) => text
                        .trim()
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<String>()
                        .parse::<u64>()
                        .ok(),
                    _ => None,
                })
            {
                node.insert("down".to_string(), serde_json::Value::Number(down.into()));
            }
            let obfs_kind = str_field(params, "obfs").map(|value| value.to_ascii_lowercase());
            let obfs_password =
                str_field(params, "obfs_password").or_else(|| str_field(params, "obfs-password"));
            match (obfs_kind, obfs_password) {
                (None, None) => {}
                (Some(kind), password) if matches!(kind.as_str(), "salamander" | "gecko") => {
                    node.insert("obfs".to_string(), serde_json::Value::String(kind));
                    if let Some(password) = password {
                        node.insert(
                            "obfs-password".to_string(),
                            serde_json::Value::String(password.to_string()),
                        );
                    }
                }
                (Some(kind), _) if matches!(kind.as_str(), "none" | "off" | "") => {}
                (Some(kind), _) => {
                    return Err(bad_opt(
                        "obfs",
                        &format!("unknown hysteria2 obfs \"{kind}\" (want \"salamander\" or \"gecko\")"),
                    ))
                }
                (None, Some(_)) => {
                    return Err(bad_opt(
                        "obfs",
                        "hysteria2 obfs password without an obfs type (want \"salamander\" or \"gecko\")",
                    ))
                }
            }
            if let Some(ports) =
                str_field(params, "server_ports").or_else(|| str_field(params, "ports"))
            {
                node.insert(
                    "ports".to_string(),
                    serde_json::Value::String(ports.to_string()),
                );
            }
            if let Some(interval) = str_field(params, "hop_interval") {
                node.insert(
                    "hop-interval".to_string(),
                    serde_json::Value::String(interval.to_string()),
                );
            }
            for (key, value) in normalize_tls(mihomo_tls_fields(display_name, params)?) {
                node.insert(key, value);
            }
        }
        Protocol::Hysteria => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("hysteria".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            let auth = str_field(params, "auth_str")
                .or_else(|| str_field(params, "auth"))
                .or_else(|| str_field(params, "password"))
                .ok_or_else(|| bad_param("auth_str"))?;
            node.insert(
                "auth-str".to_string(),
                serde_json::Value::String(auth.to_string()),
            );
            // mihomo requires `up` and `down` on hysteria (v1); the stored
            // params carry the same strings the importer folds.
            for (field, keys) in [
                ("up", &["up", "up_mbps", "upmbps"][..]),
                ("down", &["down", "down_mbps", "downmbps"][..]),
            ] {
                let raw = keys
                    .iter()
                    .find_map(|key| params.get(*key))
                    .ok_or_else(|| bad_param(if field == "up" { "up" } else { "down" }))?;
                let coerced = match raw {
                    serde_json::Value::Number(number) => serde_json::Value::Number(number.clone()),
                    serde_json::Value::String(text) if !text.trim().is_empty() => {
                        serde_json::Value::String(text.trim().to_string())
                    }
                    _ => return Err(bad_param(if field == "up" { "up" } else { "down" })),
                };
                node.insert(field.to_string(), coerced);
            }
            // Hysteria v1 rides QUIC: TLS settings always apply, so default
            // the block on for sni/alpn/insecure when no `security` was
            // stored.
            let mut tls_params = params.clone();
            if !tls_params.contains_key("security") {
                tls_params.insert(
                    "security".to_string(),
                    serde_json::Value::String("tls".to_string()),
                );
            }
            for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &tls_params)?) {
                node.insert(key, value);
            }
        }
        Protocol::Tuic => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("tuic".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            node.insert(
                "uuid".to_string(),
                serde_json::Value::String(
                    str_field(params, "uuid")
                        .ok_or_else(|| bad_param("uuid"))?
                        .to_string(),
                ),
            );
            node.insert(
                "password".to_string(),
                serde_json::Value::String(
                    str_field(params, "password")
                        .ok_or_else(|| bad_param("password"))?
                        .to_string(),
                ),
            );
            if let Some(congestion) = str_field(params, "congestion_control")
                .or_else(|| str_field(params, "congestion-controller"))
            {
                node.insert(
                    "congestion-controller".to_string(),
                    serde_json::Value::String(congestion.to_string()),
                );
            }
            if let Some(mode) =
                str_field(params, "udp_relay_mode").or_else(|| str_field(params, "udp-relay-mode"))
            {
                node.insert(
                    "udp-relay-mode".to_string(),
                    serde_json::Value::String(mode.to_string()),
                );
            }
            if param_truthy(params, &["disable_sni", "disable-sni"]) {
                node.insert("disable-sni".to_string(), serde_json::Value::Bool(true));
            }
            if let Some((field, value)) = mihomo_smux_field(display_name, params)? {
                node.insert(field, value);
            }
            // TUIC is TLS-only in mihomo: default the block on so sni, alpn
            // and insecure still map when no `security` was stored.
            let mut tls_params = params.clone();
            if !tls_params.contains_key("security") {
                tls_params.insert(
                    "security".to_string(),
                    serde_json::Value::String("tls".to_string()),
                );
            }
            for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &tls_params)?) {
                node.insert(key, value);
            }
        }
        Protocol::Wireguard | Protocol::Amneziawg => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("wireguard".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            node.insert(
                "private-key".to_string(),
                serde_json::Value::String(
                    str_field(params, "private_key")
                        .or_else(|| str_field(params, "privatekey"))
                        .ok_or_else(|| bad_param("private_key"))?
                        .to_string(),
                ),
            );
            node.insert(
                "public-key".to_string(),
                serde_json::Value::String(
                    str_field(params, "public_key")
                        .or_else(|| str_field(params, "publickey"))
                        .or_else(|| str_field(params, "peer_public_key"))
                        .ok_or_else(|| bad_param("public_key"))?
                        .to_string(),
                ),
            );
            if let Some(address) =
                str_field(params, "address").or_else(|| str_field(params, "local_address"))
            {
                // mihomo wants the local interface address in `ip`/`ipv6`;
                // the stored value is a CIDR list, take the first entry.
                let first = address.split(',').next().unwrap_or(address);
                let address = first.trim();
                match address.parse::<std::net::IpAddr>() {
                    Ok(ip) => {
                        let key = if ip.is_ipv6() { "ipv6" } else { "ip" };
                        node.insert(key.to_string(), serde_json::Value::String(ip.to_string()));
                    }
                    Err(_) => {
                        let (ip, _) = address
                            .split_once('/')
                            .ok_or_else(|| bad_param("address"))?;
                        let ip = ip.trim().parse::<std::net::IpAddr>().map_err(|_| {
                            bad_opt("address", "wireguard address must be an IP or CIDR list")
                        })?;
                        let key = if ip.is_ipv6() { "ipv6" } else { "ip" };
                        node.insert(key.to_string(), serde_json::Value::String(ip.to_string()));
                    }
                }
            } else {
                return Err(EngineError::BadParams {
                    name: display_name.to_string(),
                    field: "address",
                });
            }
            if let Some(preshared) = str_field(params, "pre_shared_key")
                .or_else(|| str_field(params, "preshared_key"))
                .or_else(|| str_field(params, "presharedkey"))
            {
                node.insert(
                    "pre-shared-key".to_string(),
                    serde_json::Value::String(preshared.to_string()),
                );
            }
            if let Some(allowed) = params
                .get("allowed_ips")
                .or_else(|| params.get("allowedips"))
                .filter(|value| !value.is_null())
            {
                let list = match allowed {
                    serde_json::Value::Array(items) => items.clone(),
                    serde_json::Value::String(text) => text
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|entry| !entry.is_empty())
                        .map(|entry| serde_json::Value::String(entry.to_string()))
                        .collect(),
                    other => vec![other.clone()],
                };
                node.insert("allowed-ips".to_string(), serde_json::Value::Array(list));
            } else {
                node.insert(
                    "allowed-ips".to_string(),
                    serde_json::Value::Array(vec![serde_json::Value::String(
                        "0.0.0.0/0".to_string(),
                    )]),
                );
            }
            if let Some(keepalive) = params
                .get("persistent_keepalive")
                .or_else(|| params.get("persistent_keepalive_interval"))
                .and_then(|value| match value {
                    serde_json::Value::Number(number) => number.as_u64(),
                    serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
                    _ => None,
                })
            {
                node.insert(
                    "persistent-keepalive".to_string(),
                    serde_json::Value::Number(keepalive.into()),
                );
            }
            if let Some(mtu) = params.get("mtu").and_then(|value| match value {
                serde_json::Value::Number(number) => number.as_u64(),
                serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
                _ => None,
            }) {
                node.insert("mtu".to_string(), serde_json::Value::Number(mtu.into()));
            }
            if let Some(reserved) = params.get("reserved").filter(|value| !value.is_null()) {
                let list = match reserved {
                    serde_json::Value::Array(items) => items.clone(),
                    serde_json::Value::String(text) => text
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|entry| !entry.is_empty())
                        .filter_map(|entry| entry.parse::<u64>().ok())
                        .map(|byte| serde_json::Value::Number(byte.into()))
                        .collect(),
                    other => vec![other.clone()],
                };
                node.insert("reserved".to_string(), serde_json::Value::Array(list));
            }
            if let Some(workers) = params.get("workers").and_then(|value| match value {
                serde_json::Value::Number(number) => number.as_u64(),
                serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
                _ => None,
            }) {
                node.insert(
                    "workers".to_string(),
                    serde_json::Value::Number(workers.into()),
                );
            }
            // The sing-box wireguard block's DNS list maps to mihomo's
            // remote-dns-resolve pair; an empty list keeps it off.
            if let Some(dns) = params.get("dns").filter(|value| !value.is_null()) {
                let list = match dns {
                    serde_json::Value::Array(items) => items.clone(),
                    serde_json::Value::String(text) => text
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|entry| !entry.is_empty())
                        .map(|entry| serde_json::Value::String(entry.to_string()))
                        .collect(),
                    other => vec![other.clone()],
                };
                if !list.is_empty() {
                    node.insert(
                        "remote-dns-resolve".to_string(),
                        serde_json::Value::Bool(true),
                    );
                    node.insert("dns".to_string(), serde_json::Value::Array(list));
                }
            }
            if parsed == Protocol::Amneziawg {
                let version = awg_version_of(display_name, params)?;
                let option = mihomo_amnezia_option(display_name, params, version)?;
                node.insert(
                    "amnezia-wg-option".to_string(),
                    serde_json::Value::Object(option),
                );
            }
        }
        Protocol::Socks => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("socks5".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            if let Some(username) =
                str_field(params, "username").or_else(|| str_field(params, "user"))
            {
                node.insert(
                    "username".to_string(),
                    serde_json::Value::String(username.to_string()),
                );
            }
            if let Some(password) = str_field(params, "password") {
                node.insert(
                    "password".to_string(),
                    serde_json::Value::String(password.to_string()),
                );
            }
            if let Some(tls_flag) = params.get("tls").or_else(|| params.get("security")) {
                let on = match tls_flag {
                    serde_json::Value::Bool(flag) => *flag,
                    serde_json::Value::String(text) => matches!(
                        text.trim().to_ascii_lowercase().as_str(),
                        "tls" | "xtls" | "1" | "true" | "yes" | "on"
                    ),
                    _ => false,
                };
                if on {
                    node.insert("tls".to_string(), serde_json::Value::Bool(true));
                    if !param_truthy(params, &["disable_sni", "disable-sni"]) {
                        if let Some(sni) =
                            str_field(params, "sni").or_else(|| str_field(params, "peer"))
                        {
                            node.insert(
                                "sni".to_string(),
                                serde_json::Value::String(sni.to_string()),
                            );
                        }
                    }
                    if param_truthy(
                        params,
                        &[
                            "allowInsecure",
                            "allow_insecure",
                            "allowinsecure",
                            "insecure",
                            "skip-cert-verify",
                            "skip_cert_verify",
                        ],
                    ) {
                        node.insert(
                            "skip-cert-verify".to_string(),
                            serde_json::Value::Bool(true),
                        );
                    }
                    if let Some(cert_pin) = str_field(params, "cert_pinning") {
                        node.insert(
                            "fingerprint".to_string(),
                            serde_json::Value::String(cert_pin.to_string()),
                        );
                    }
                }
            }
        }
        Protocol::Http | Protocol::Https | Protocol::Naive => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("http".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            if let Some(username) =
                str_field(params, "username").or_else(|| str_field(params, "user"))
            {
                node.insert(
                    "username".to_string(),
                    serde_json::Value::String(username.to_string()),
                );
            }
            if let Some(password) = str_field(params, "password") {
                node.insert(
                    "password".to_string(),
                    serde_json::Value::String(password.to_string()),
                );
            }
            let tls_on = parsed == Protocol::Https
                || parsed == Protocol::Naive
                || params.get("security").is_some_and(|value| {
                    value.as_str().is_some_and(|s| {
                        s.eq_ignore_ascii_case("tls") || s.eq_ignore_ascii_case("xtls")
                    })
                })
                || params.get("tls").is_some_and(|value| match value {
                    serde_json::Value::Bool(flag) => *flag,
                    serde_json::Value::String(text) => matches!(
                        text.trim().to_ascii_lowercase().as_str(),
                        "tls" | "1" | "true" | "yes" | "on"
                    ),
                    _ => false,
                });
            if tls_on {
                for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &{
                    let mut tls_params = params.clone();
                    if !tls_params.contains_key("security") {
                        tls_params.insert(
                            "security".to_string(),
                            serde_json::Value::String("tls".to_string()),
                        );
                    }
                    tls_params
                })?) {
                    node.insert(key, value);
                }
            }
        }
        Protocol::Snell => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("snell".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            node.insert(
                "psk".to_string(),
                serde_json::Value::String(
                    str_field(params, "psk")
                        .ok_or_else(|| bad_param("psk"))?
                        .to_string(),
                ),
            );
            let version = match params.get("version") {
                None => 4,
                Some(serde_json::Value::Number(number)) => number
                    .as_u64()
                    .filter(|version| *version == 4 || *version == 6)
                    .ok_or_else(|| bad_opt("version", "snell version must be 4 or 6"))?,
                Some(serde_json::Value::String(text)) => match text.trim() {
                    "4" => 4,
                    "6" => 6,
                    "" => 4,
                    _ => return Err(bad_opt("version", "snell version must be 4 or 6")),
                },
                Some(_) => return Err(bad_opt("version", "snell version must be 4 or 6")),
            };
            node.insert(
                "version".to_string(),
                serde_json::Value::Number(version.into()),
            );
            if let Some(obfs_mode) = str_field(params, "obfs_mode")
                .or_else(|| str_field(params, "obfs-mode"))
                .or_else(|| str_field(params, "obfs"))
                .map(str::trim)
                .filter(|mode| !mode.is_empty() && !mode.eq_ignore_ascii_case("none"))
            {
                let mut obfs_opts = serde_json::Map::new();
                obfs_opts.insert(
                    "mode".to_string(),
                    serde_json::Value::String(obfs_mode.to_string()),
                );
                if let Some(obfs_host) = str_field(params, "obfs_host")
                    .or_else(|| str_field(params, "obfs-host"))
                    .or_else(|| str_field(params, "host"))
                {
                    obfs_opts.insert(
                        "host".to_string(),
                        serde_json::Value::String(obfs_host.to_string()),
                    );
                }
                node.insert(
                    "obfs-opts".to_string(),
                    serde_json::Value::Object(obfs_opts),
                );
            }
            if let Some(userkey) = str_field(params, "userkey") {
                node.insert(
                    "userkey".to_string(),
                    serde_json::Value::String(userkey.to_string()),
                );
            }
            if param_truthy(params, &["reuse"]) {
                node.insert("reuse".to_string(), serde_json::Value::Bool(true));
            }
            if let Some(mode) = str_field(params, "mode") {
                node.insert(
                    "mode".to_string(),
                    serde_json::Value::String(mode.to_string()),
                );
            }
        }
        Protocol::AnyTls => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("anytls".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            node.insert(
                "password".to_string(),
                serde_json::Value::String(
                    str_field(params, "password")
                        .ok_or_else(|| bad_param("password"))?
                        .to_string(),
                ),
            );
            // AnyTLS is TLS-only in mihomo: default the block on so sni,
            // alpn and insecure still map when no `security` was stored.
            let mut tls_params = params.clone();
            if !tls_params.contains_key("security") {
                tls_params.insert(
                    "security".to_string(),
                    serde_json::Value::String("tls".to_string()),
                );
            }
            for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &tls_params)?) {
                node.insert(key, value);
            }
        }
        Protocol::Ssh => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("ssh".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            let user = str_field(params, "user")
                .or_else(|| str_field(params, "username"))
                .ok_or_else(|| bad_param("user"))?;
            node.insert(
                "username".to_string(),
                serde_json::Value::String(user.to_string()),
            );
            if let Some(password) = str_field(params, "password") {
                node.insert(
                    "password".to_string(),
                    serde_json::Value::String(password.to_string()),
                );
            }
            if let Some(private_key) =
                str_field(params, "private_key").or_else(|| str_field(params, "privatekey"))
            {
                node.insert(
                    "private-key".to_string(),
                    serde_json::Value::String(private_key.to_string()),
                );
            }
            if let Some(passphrase) = str_field(params, "private_key_pass") {
                node.insert(
                    "private-key-passphrase".to_string(),
                    serde_json::Value::String(passphrase.to_string()),
                );
            }
        }
        Protocol::Mieru => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("mieru".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            let transport = str_field(params, "transport")
                .map(|value| value.trim().to_ascii_uppercase())
                .filter(|value| value == "TCP" || value == "UDP")
                .unwrap_or_else(|| "TCP".to_string());
            node.insert(
                "transport".to_string(),
                serde_json::Value::String(transport),
            );
            node.insert(
                "username".to_string(),
                serde_json::Value::String(
                    str_field(params, "username")
                        .or_else(|| str_field(params, "user"))
                        .ok_or_else(|| bad_param("username"))?
                        .to_string(),
                ),
            );
            node.insert(
                "password".to_string(),
                serde_json::Value::String(
                    str_field(params, "password")
                        .ok_or_else(|| bad_param("password"))?
                        .to_string(),
                ),
            );
        }
        Protocol::TrustTunnel => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("trusttunnel".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            node.insert(
                "username".to_string(),
                serde_json::Value::String(
                    str_field(params, "username")
                        .or_else(|| str_field(params, "user"))
                        .ok_or_else(|| bad_param("username"))?
                        .to_string(),
                ),
            );
            node.insert(
                "password".to_string(),
                serde_json::Value::String(
                    str_field(params, "password")
                        .ok_or_else(|| bad_param("password"))?
                        .to_string(),
                ),
            );
            if let Some(sni) = str_field(params, "sni").or_else(|| str_field(params, "peer")) {
                node.insert(
                    "sni".to_string(),
                    serde_json::Value::String(sni.to_string()),
                );
            }
            let mut tls_params = params.clone();
            if !tls_params.contains_key("security") {
                tls_params.insert(
                    "security".to_string(),
                    serde_json::Value::String("tls".to_string()),
                );
            }
            for (key, value) in normalize_tls(mihomo_tls_fields(display_name, &tls_params)?) {
                node.insert(key, value);
            }
        }
        Protocol::Xray => {
            // A row tagged xray stores vless-shaped params (validate_xray_row
            // pins server/server_port/uuid); under mihomo it is an ordinary
            // vless proxy. The wrapper emits the xray arm's mapping here.
            return mihomo_proxy_for_params(name, "vless", params, dialer, display_name);
        }
        Protocol::CustomOutbound => {
            // A custom-outbound row stores a sing-box-shaped outbound; its
            // `type` selects the mapping and the wrapper re-dispatches.
            let outbound_type = str_field(params, "type").ok_or_else(|| bad_param("type"))?;
            return mihomo_proxy_for_params(name, outbound_type, params, dialer, display_name);
        }
        Protocol::OpenVpn => {
            node.insert(
                "type".to_string(),
                serde_json::Value::String("openvpn".to_string()),
            );
            node.insert("server".to_string(), serde_json::Value::String(server));
            node.insert(
                "port".to_string(),
                serde_json::Value::Number(server_port.into()),
            );
            // mihomo requires an inline PEM CA; the importer refuses a ca file
            // reference at intake, and a row missing `ca` cannot start.
            node.insert(
                "ca".to_string(),
                serde_json::Value::String(
                    str_field(params, "ca")
                        .ok_or_else(|| bad_param("ca"))?
                        .to_string(),
                ),
            );
            if let Some(proto) = str_field(params, "proto") {
                let proto = proto.to_ascii_lowercase();
                match proto.as_str() {
                    "udp" | "tcp" => {
                        node.insert("proto".to_string(), serde_json::Value::String(proto));
                    }
                    _ => {
                        return Err(bad_opt("proto", "openvpn proto must be tcp or udp"));
                    }
                }
            }
            if let Some(username) = str_field(params, "username") {
                node.insert(
                    "username".to_string(),
                    serde_json::Value::String(username.to_string()),
                );
            }
            if let Some(password) = str_field(params, "password") {
                node.insert(
                    "password".to_string(),
                    serde_json::Value::String(password.to_string()),
                );
            }
            if let Some(cipher) = str_field(params, "cipher") {
                node.insert(
                    "cipher".to_string(),
                    serde_json::Value::String(cipher.to_string()),
                );
            }
            if let Some(data_ciphers) = str_field(params, "data_ciphers") {
                let list = data_ciphers
                    .split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .map(|entry| serde_json::Value::String(entry.to_string()))
                    .collect();
                node.insert("data-ciphers".to_string(), serde_json::Value::Array(list));
            }
            if let Some(tls_crypt) = str_field(params, "tls_crypt") {
                node.insert(
                    "tls-crypt".to_string(),
                    serde_json::Value::String(tls_crypt.to_string()),
                );
            }
            if let Some(tls_auth) = str_field(params, "tls_auth") {
                node.insert(
                    "tls-auth".to_string(),
                    serde_json::Value::String(tls_auth.to_string()),
                );
                if let Some(key_direction) = str_field(params, "key_direction") {
                    node.insert(
                        "key-direction".to_string(),
                        serde_json::Value::String(key_direction.to_string()),
                    );
                }
            }
            if let Some(mtu) = params.get("mtu").and_then(|value| match value {
                serde_json::Value::Number(number) => number.as_u64(),
                serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
                _ => None,
            }) {
                node.insert("mtu".to_string(), serde_json::Value::Number(mtu.into()));
            }
        }
        Protocol::CustomConfig
        | Protocol::ExtraCore
        | Protocol::Chain
        | Protocol::Juicity
        | Protocol::Noise
        | Protocol::Shadowtls
        | Protocol::Tailscale
        | Protocol::Masque
        | Protocol::Direct => {
            // direct is emitted by the caller; the rest are refused with
            // their own errors before this function runs (custom-config and
            // extra-core run their own process; the others have no mihomo
            // outbound type a stored row can fill).
            return Err(EngineError::UnsupportedProtocol {
                name: display_name.to_string(),
                protocol: protocol.to_string(),
            });
        }
    }
    // Any param the mapping never consumed would silently drop a setting the
    // row was imported with; name the key instead. A near-miss of a known key
    // (a typo the importer tolerates) stays a warning surfaced by
    // `validate_activation`, never a hard failure.
    for key in params.keys() {
        if !MIHOMO_CONSUMED_KEYS.contains(&key.as_str()) && suggest_param_key(key).is_none() {
            return Err(bad_opt(
                key,
                &format!("\"{key}\" has no mihomo mapping on {protocol}"),
            ));
        }
    }
    Ok(node)
}

/// One listener per row: the row's own endpoint, hard-wired to its proxy.
/// `users: []` keeps mihomo's global auth store (and its LAN IP filter) off
/// this listener; `allow-lan` does NOT constrain `listeners:` entries, so the
/// loopback guarantee is the explicit `listen` address here, carried from the
/// row's validated bind.
fn mihomo_listener_for(row: &ProxyConfig, proxy_name: Option<&str>) -> serde_json::Value {
    let mut listener = serde_json::json!({
        "name": inbound_tag(&row.id),
        "type": "mixed",
        "listen": row.bind_ip.trim(),
        "port": row.port,
        "users": [],
        "udp": true,
    });
    if let Some(proxy_name) = proxy_name {
        listener["proxy"] = serde_json::Value::String(proxy_name.to_string());
    }
    listener
}

fn mihomo_rule_target(rule: &str) -> Option<&str> {
    let trimmed = rule.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut depth = 0usize;
    let mut last_comma = None;
    for (index, ch) in trimmed.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => last_comma = Some(index),
            _ => {}
        }
    }
    last_comma.map(|index| trimmed[index + 1..].trim())
}

/// Fail loud when a listener's `proxy:`, a hop's `dialer-proxy`, or a compiled
/// port rule names a proxy the document does not carry. mihomo's `-t` misses
/// missing proxy references (a connection there is dropped at runtime), so the
/// generator is the only gate.
fn validate_mihomo_references(document: &serde_json::Value) -> Result<(), EngineError> {
    let invalid = |detail: String| EngineError::InvalidGenerated { detail };
    let names: HashSet<&str> = document
        .get("proxies")
        .and_then(serde_json::Value::as_array)
        .map(|proxies| {
            proxies
                .iter()
                .filter_map(|proxy| proxy.get("name").and_then(serde_json::Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    let mut routed_ports: HashSet<u16> = HashSet::new();
    for rule in document
        .get("rules")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
    {
        let trimmed = rule.trim();
        if let Some(rest) = trimmed.strip_prefix("IN-PORT,") {
            if let Some((port_str, _)) = rest.split_once(',') {
                if let Ok(port) = port_str.trim().parse::<u16>() {
                    routed_ports.insert(port);
                }
            }
        }
        if let Some(target) = mihomo_rule_target(trimmed) {
            if !matches!(target, "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS")
                && !names.contains(target)
            {
                return Err(invalid(format!(
                    "rule \"{trimmed}\" names proxy \"{target}\" that the document does not carry"
                )));
            }
        }
    }
    for listener in document
        .get("listeners")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        let listener_name = listener
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let proxy = listener.get("proxy").and_then(serde_json::Value::as_str);
        match proxy {
            Some(proxy) if names.contains(proxy) => {}
            Some(proxy) => {
                return Err(invalid(format!(
                    "listener \"{listener_name}\" names proxy \"{proxy}\" that the document does not carry"
                )))
            }
            None => {
                let port = listener.get("port").and_then(serde_json::Value::as_u64);
                let routed = port
                    .and_then(|p| u16::try_from(p).ok())
                    .is_some_and(|p| routed_ports.contains(&p));
                if !routed {
                    return Err(invalid(format!(
                        "listener \"{listener_name}\" names no proxy and has no IN-PORT routing rule"
                    )));
                }
            }
        }
    }
    for proxy in document
        .get("proxies")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(dialer) = proxy
            .get("dialer-proxy")
            .and_then(serde_json::Value::as_str)
        {
            if !names.contains(dialer) {
                let name = proxy
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("?");
                return Err(invalid(format!(
                    "proxy \"{name}\" names dialer-proxy \"{dialer}\" that the document does not carry"
                )));
            }
        }
    }
    Ok(())
}

enum ResolvedPreset<'a> {
    ProxyAll,
    Rules(&'a [serde_json::Value]),
}

fn resolve_preset_rules_for_config<'a>(
    config: &ProxyConfig,
    custom_presets: &'a HashMap<String, Vec<serde_json::Value>>,
    global_preset_id: &str,
) -> Result<ResolvedPreset<'a>, EngineError> {
    let preset_id = config
        .preset_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| global_preset_id.trim());

    if preset_id == crate::preset::GLOBAL_PRESET_PROXY_ALL_ID {
        return Ok(ResolvedPreset::ProxyAll);
    }
    if preset_id == crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID {
        return Ok(ResolvedPreset::Rules(
            custom_presets
                .get(crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID)
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        ));
    }
    if let Some(rules) = custom_presets.get(preset_id) {
        return Ok(ResolvedPreset::Rules(rules.as_slice()));
    }
    Err(EngineError::BadPreset {
        name: config.name.clone(),
        detail: format!("preset \"{preset_id}\" is missing from the engine"),
    })
}

/// The one mihomo document a start serves: the fixed loopback-only preamble,
/// one listener per row (pinned to its proxy when ProxyAll, or routed via
/// port-scoped rules when a preset applies), one `proxies:` entry per row
/// (plus chain hops), and the `MATCH,REJECT` backstop so no unmatched traffic
/// can ever leak to DIRECT.
fn build_mihomo_config(configs: &[ProxyConfig]) -> Result<serde_json::Value, EngineError> {
    let empty = HashMap::new();
    build_mihomo_config_with_presets(configs, &empty, crate::preset::GLOBAL_PRESET_PROXY_ALL_ID)
}

pub fn build_mihomo_config_with_presets(
    configs: &[ProxyConfig],
    custom_presets: &HashMap<String, Vec<serde_json::Value>>,
    global_preset_id: &str,
) -> Result<serde_json::Value, EngineError> {
    let invalid = |detail: &str| EngineError::InvalidGenerated {
        detail: detail.to_string(),
    };
    if configs.is_empty() {
        return Err(EngineError::NoActiveConfigs);
    }
    let bypass_lan_default = crate::preset::DefaultPreset::BypassLan.rules();
    let mut listeners = Vec::with_capacity(configs.len());
    let mut proxies: Vec<serde_json::Value> = Vec::with_capacity(configs.len());
    let mut rules: Vec<serde_json::Value> = Vec::new();
    let mut proxy_names: HashSet<String> = HashSet::new();
    for config in configs {
        let params = params_object(config)?;
        let proxy_name = mihomo_proxy_name(&config.id);
        if !proxy_names.insert(proxy_name.clone()) {
            return Err(invalid(&format!(
                "duplicate mihomo proxy name \"{proxy_name}\" (two rows sanitize to one id)"
            )));
        }
        if is_custom_config_protocol(&config.protocol) {
            return Err(EngineError::BadCustom {
                name: config.name.clone(),
                field: "config".to_string(),
                detail:
                    "custom full-config rows replace their core's config instead of joining the main config"
                        .to_string(),
            });
        }
        if is_extra_core_protocol(&config.protocol) {
            return Err(EngineError::BadExtra {
                name: config.name.clone(),
                field: "exe".to_string(),
                detail: "extra-core rows run in their own process, not the main config".to_string(),
            });
        }
        if is_chain_protocol(&config.protocol) {
            let hops = validate_chain_nodes(&config.name, &params, &|id| {
                configs
                    .iter()
                    .find(|row| row.id == id)
                    .map(|row| row.protocol.clone())
            })?;
            let mut hop_names = Vec::with_capacity(hops.len());
            for (index, _) in hops.iter().enumerate() {
                hop_names.push(format!("{proxy_name}-hop-{index}"));
            }
            for (index, hop) in hops.iter().enumerate() {
                let hop_name = &hop_names[index];
                if !proxy_names.insert(hop_name.clone()) {
                    return Err(invalid(&format!(
                        "duplicate mihomo proxy name \"{hop_name}\""
                    )));
                }
                let dialer = hop_names.get(index + 1);
                let node = match (&hop.ref_id, &hop.node) {
                    (Some(id), None) => {
                        let target = configs.iter().find(|row| row.id == *id).ok_or_else(|| {
                            EngineError::BadCustom {
                                name: config.name.clone(),
                                field: "nodes".to_string(),
                                detail: format!(
                                    "{} references unknown id \"{id}\" in this document",
                                    hop.label
                                ),
                            }
                        })?;
                        if is_extra_core_protocol(&target.protocol)
                            || is_custom_config_protocol(&target.protocol)
                            || is_chain_protocol(&target.protocol)
                        {
                            return Err(EngineError::BadCustom {
                                name: config.name.clone(),
                                field: "nodes".to_string(),
                                detail: format!(
                                    "{} references \"{id}\", which runs outside the main document (never a chain hop)",
                                    hop.label
                                ),
                            });
                        }
                        let hop_params = params_object(target)?;
                        mihomo_proxy_for_params(
                            hop_name,
                            &target.protocol,
                            &hop_params,
                            dialer.map(String::as_str),
                            &target.name,
                        )?
                    }
                    (None, Some(map)) => {
                        let marker = map
                            .get("type")
                            .or_else(|| map.get("protocol"))
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        mihomo_proxy_for_params(
                            hop_name,
                            marker,
                            map,
                            dialer.map(String::as_str),
                            &config.name,
                        )?
                    }
                    _ => {
                        return Err(invalid(&format!(
                            "chain hop without a body (\"{}\")",
                            config.name
                        )))
                    }
                };
                proxies.push(serde_json::Value::Object(node));
            }
            let entry_proxy = &hop_names[0];
            match resolve_preset_rules_for_config(config, custom_presets, global_preset_id)? {
                ResolvedPreset::ProxyAll => {
                    listeners.push(mihomo_listener_for(config, Some(entry_proxy)));
                }
                ResolvedPreset::Rules(preset_rules) => {
                    let compiled = crate::preset::compile_preset_rules_for_port(
                        preset_rules,
                        config.port,
                        entry_proxy,
                        true,
                    )
                    .map_err(|error| EngineError::BadPreset {
                        name: config.name.clone(),
                        detail: error.message,
                    })?;
                    listeners.push(mihomo_listener_for(config, None));
                    rules.extend(compiled.into_iter().map(serde_json::Value::String));
                }
            }
            continue;
        }

        let mut node = match parsed_protocol(&config.protocol) {
            Protocol::Direct => {
                let mut node = serde_json::Map::new();
                node.insert(
                    "name".to_string(),
                    serde_json::Value::String(proxy_name.clone()),
                );
                node.insert(
                    "type".to_string(),
                    serde_json::Value::String("direct".to_string()),
                );
                node
            }
            _ => {
                mihomo_proxy_for_params(&proxy_name, &config.protocol, &params, None, &config.name)?
            }
        };
        // The name/dialer keys are set inside mihomo_proxy_for_params; keep
        // them authoritative here in case a re-dispatch dropped them.
        node.insert(
            "name".to_string(),
            serde_json::Value::String(proxy_name.clone()),
        );
        proxies.push(serde_json::Value::Object(node));
        match resolve_preset_rules_for_config(config, custom_presets, global_preset_id)? {
            ResolvedPreset::ProxyAll => {
                listeners.push(mihomo_listener_for(config, Some(&proxy_name)));
            }
            ResolvedPreset::Rules(preset_rules) => {
                let effective_rules = if preset_rules.is_empty()
                    && config
                        .preset_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .unwrap_or_else(|| global_preset_id.trim())
                        == crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID
                {
                    bypass_lan_default.as_slice()
                } else {
                    preset_rules
                };
                let compiled = crate::preset::compile_preset_rules_for_port(
                    effective_rules,
                    config.port,
                    &proxy_name,
                    false,
                )
                .map_err(|error| EngineError::BadPreset {
                    name: config.name.clone(),
                    detail: error.message,
                })?;
                listeners.push(mihomo_listener_for(config, None));
                rules.extend(compiled.into_iter().map(serde_json::Value::String));
            }
        }
    }

    rules.push(serde_json::Value::String("MATCH,REJECT".to_string()));

    let mut document = serde_json::Map::new();
    document.insert("allow-lan".to_string(), serde_json::Value::Bool(false));
    document.insert(
        "bind-address".to_string(),
        serde_json::Value::String("127.0.0.1".to_string()),
    );
    document.insert(
        "mode".to_string(),
        serde_json::Value::String("rule".to_string()),
    );
    document.insert(
        "log-level".to_string(),
        serde_json::Value::String("warning".to_string()),
    );
    document.insert("ipv6".to_string(), serde_json::Value::Bool(false));
    let mut profile = serde_json::Map::new();
    profile.insert("store-selected".to_string(), serde_json::Value::Bool(false));
    document.insert("profile".to_string(), serde_json::Value::Object(profile));
    document.insert("listeners".to_string(), serde_json::Value::Array(listeners));
    document.insert("proxies".to_string(), serde_json::Value::Array(proxies));
    document.insert("rules".to_string(), serde_json::Value::Array(rules));
    let document = serde_json::Value::Object(document);
    if let Some((key, _)) = document.as_object().and_then(|top| {
        MIHOMO_FORBIDDEN_KEYS
            .iter()
            .find_map(|forbidden| top.contains_key(*forbidden).then_some((*forbidden, ())))
    }) {
        return Err(invalid(&format!("forbidden section \"{key}\"")));
    }
    validate_mihomo_references(&document)?;
    Ok(document)
}

fn parsed_protocol(protocol: &str) -> Protocol {
    Protocol::parse(protocol).unwrap_or(Protocol::Direct)
}

/// The text a start writes to disk and a check passes to `mihomo -t`.
pub fn generate_mihomo_config(configs: &[ProxyConfig]) -> Result<GeneratedConfig, EngineError> {
    let document = build_mihomo_config(configs)?;
    Ok(GeneratedConfig {
        json: serde_json::to_string(&document).expect("mihomo config serializes"),
    })
}

pub fn generate_mihomo_config_with_presets(
    configs: &[ProxyConfig],
    custom_presets: &HashMap<String, Vec<serde_json::Value>>,
    global_preset_id: &str,
) -> Result<GeneratedConfig, EngineError> {
    let document = build_mihomo_config_with_presets(configs, custom_presets, global_preset_id)?;
    Ok(GeneratedConfig {
        json: serde_json::to_string(&document).expect("mihomo config serializes"),
    })
}

pub trait EngineBackend {
    fn check_config(&mut self, config_json: &str) -> Result<(), String>;

    fn start(&mut self, config_json: &str) -> Result<(), String>;

    fn stop(&mut self);

    fn is_running(&self) -> bool;

    /// OS pid of the spawned sidecar, when this backend owns one. `None` = not
    /// running, or a backend that never spawns a child.
    fn process_id(&self) -> Option<u32> {
        None
    }

    fn poll_exit(&mut self) -> Option<String>;

    fn drain_log_lines(&mut self) -> Vec<String> {
        Vec::new()
    }

    fn set_extra_exe(&mut self, _exe: PathBuf) {}

    fn clear_extra_exe(&mut self) {}

    fn pin_binary(&mut self, _path: PathBuf) {}

    fn remove_config_file(&self) {}
}

pub fn engine_binary_file_name() -> String {
    if cfg!(windows) {
        format!("{ENGINE_BINARY_BASE}.exe")
    } else {
        ENGINE_BINARY_BASE.to_string()
    }
}

pub fn current_app_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

fn resolve_bundled_in(app_dir: Option<&Path>, file: &str) -> Result<PathBuf, String> {
    match app_dir {
        Some(dir) => {
            let candidate = dir.join(file);
            if is_executable(&candidate) {
                Ok(candidate)
            } else {
                Err(dir.display().to_string())
            }
        }
        None => Err("no app directory".to_string()),
    }
}

pub fn resolve_engine_binary() -> Result<PathBuf, EngineError> {
    let app_dir = current_app_dir();
    let path_env = std::env::var("PATH").unwrap_or_default();
    resolve_engine_binary_in(app_dir.as_deref(), &path_env)
}

pub fn resolve_engine_binary_in(
    app_dir: Option<&Path>,
    _path_env: &str,
) -> Result<PathBuf, EngineError> {
    resolve_bundled_in(app_dir, &engine_binary_file_name()).map_err(|searched| {
        EngineError::MissingBinary {
            binary: engine_binary_file_name(),
            searched,
        }
    })
}

pub fn resolve_extra_binary_in(app_dir: Option<&Path>, exe: &str) -> Result<PathBuf, EngineError> {
    let name = exe.trim();
    let missing = |searched: String| EngineError::MissingExtraBinary {
        rows: String::new(),
        binary: name.to_string(),
        searched,
    };
    if is_bad_extra_exe_name(name) {
        return Err(missing(format!(
            "bad extra-core exe \"{name}\" (want a plain file name in the app directory)"
        )));
    }
    if std::path::Path::new(name).is_absolute() {
        return Err(missing(format!(
            "bad extra-core exe \"{name}\" (want a plain file name in the app directory)"
        )));
    }
    let Some(dir) = app_dir else {
        return Err(missing(
            "no app directory to resolve the extra-core executable".to_string(),
        ));
    };
    let candidate = dir.join(name);
    if is_executable(&candidate) {
        Ok(candidate)
    } else {
        Err(missing(dir.display().to_string()))
    }
}

pub fn resolve_extra_binary(exe: &str) -> Result<PathBuf, EngineError> {
    let app_dir = current_app_dir();
    resolve_extra_binary_in(app_dir.as_deref(), exe)
}

fn truncate_detail(detail: &str) -> String {
    crate::health::truncate(detail, 1000)
}

pub fn strip_ansi_codes(text: &str) -> String {
    const CSI_FINAL: std::ops::RangeInclusive<char> = '@'..='~';
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        if next != 27 as char {
            out.push(next);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for code in chars.by_ref() {
                    if CSI_FINAL.contains(&code) {
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

pub const STALE_TEMP_PREFIX: &str = "manyproxy-";

pub fn sidecar_binary_names() -> Vec<String> {
    let exe = |base: &str| {
        if cfg!(windows) {
            format!("{base}.exe")
        } else {
            base.to_string()
        }
    };
    // Every binary this app has ever shipped as a sidecar: mihomo today, and
    // the sing-box spellings older installs may still run, so the reaper
    // keeps reaping engines started before an upgrade.
    vec![
        exe(ENGINE_BINARY_BASE),
        exe("sing-box"),
        exe(FORK_BINARY_BASE),
        exe(XRAY_BINARY_BASE),
    ]
}

fn is_ours_binary_name(image: &str) -> bool {
    let base = image.rsplit(['/', '\\']).next().unwrap_or(image);
    sidecar_binary_names()
        .iter()
        .any(|ours| base.eq_ignore_ascii_case(ours))
}

pub fn should_reap_process(image: &str, port: u16, our_ports: &[u16]) -> bool {
    our_ports.contains(&port) && is_ours_binary_name(image)
}

pub fn stale_temp_files(dir: &Path) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!(
                "manyproxy: stale-temp listing failed for {} ({error})",
                dir.display()
            );
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!(
                    "manyproxy: stale-temp entry unreadable in {} ({error})",
                    dir.display()
                );
                continue;
            }
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(STALE_TEMP_PREFIX) && name.ends_with(".json") {
            out.push(path);
        }
    }
    out.sort();
    out
}

pub fn sweep_stale_temp_files(dir: &Path) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    for path in stale_temp_files(dir) {
        if std::fs::remove_file(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

pub fn parse_netstat_tcp_owners(output: &str) -> Vec<(u16, u32)> {
    let mut out = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [proto, local, _remote, _state, pid_raw] = fields.as_slice() else {
            continue;
        };
        if !proto.eq_ignore_ascii_case("TCP") {
            continue;
        }
        let Some(port) = local
            .rsplit(':')
            .next()
            .and_then(|port| port.parse::<u16>().ok())
        else {
            continue;
        };
        let Ok(pid) = pid_raw.parse::<u32>() else {
            continue;
        };
        if pid == 0 {
            continue;
        }
        out.push((port, pid));
    }
    out
}

pub fn parse_tasklist_table(output: &str) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [image, pid_raw, ..] = fields.as_slice() else {
            continue;
        };
        if !image.contains('.') {
            continue;
        }
        let Ok(pid) = pid_raw.replace(',', "").parse::<u32>() else {
            continue;
        };
        out.push((image.to_string(), pid));
    }
    out
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_net_tcp_listeners(text: &str) -> Vec<(u16, u64)> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [_, local, _, state, ..] = fields.as_slice() else {
            continue;
        };
        if *state != "0A" {
            continue;
        }
        let Some(port) = local
            .rsplit(':')
            .next()
            .and_then(|port| u16::from_str_radix(port, 16).ok())
        else {
            continue;
        };
        let Some(inode) = fields.get(9).and_then(|inode| inode.parse::<u64>().ok()) else {
            continue;
        };
        if inode != 0 {
            out.push((port, inode));
        }
    }
    out
}

/// `/proc/net/tcp` names a socket by inode, not pid; the caller supplies the
/// inode→pid lookup so the line parser stays testable off Linux.
#[cfg(any(target_os = "linux", test))]
fn proc_tcp_owners(text: &str, owner_of: &dyn Fn(u64) -> Option<u32>) -> Vec<(u16, u32)> {
    parse_proc_net_tcp_listeners(text)
        .into_iter()
        .filter_map(|(port, inode)| owner_of(inode).map(|pid| (port, pid)))
        .collect()
}

#[cfg(any(target_os = "macos", test))]
fn parse_lsof_pids(output: &str) -> Vec<u32> {
    output
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .collect()
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReapReport {
    pub reaped_pids: Vec<u32>,

    pub swept_files: Vec<PathBuf>,

    pub errors: Vec<String>,
}

pub fn startup_reap_and_sweep(
    our_ports: &[u16],
    temp_dir: &Path,
    owners: &[(u16, u32)],
    image_of: &dyn Fn(u32) -> Option<String>,
    kill: &dyn Fn(u32) -> bool,
) -> ReapReport {
    let mut report = ReapReport::default();
    if !our_ports.is_empty() {
        let mut seen: HashSet<u32> = HashSet::new();
        for &(port, pid) in owners {
            if !our_ports.contains(&port) || !seen.insert(pid) {
                continue;
            }
            match image_of(pid) {
                Some(image) if should_reap_process(&image, port, our_ports) => {
                    if kill(pid) {
                        report.reaped_pids.push(pid);
                    } else {
                        report
                            .errors
                            .push(format!("could not reap stale {image} (pid {pid})"));
                    }
                }
                _ => {}
            }
        }
    }
    report.swept_files = sweep_stale_temp_files(temp_dir);
    report.reaped_pids.sort_unstable();
    report
}

// Production-only: the sweep is exercised by `startup_reap_and_sweep` with
// injected probes, so test builds never need these OS-tool wrappers.
#[cfg(all(not(test), windows))]
fn system_tool(name: &str) -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    Path::new(&root).join("System32").join(name)
}

#[cfg(all(not(test), windows))]
fn listening_owners() -> Vec<(u16, u32)> {
    let mut cmd = std::process::Command::new(system_tool("netstat.exe"));
    cmd.args(["-ano", "-p", "TCP"]);
    crate::spawn_hidden(&mut cmd);
    let output = cmd
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    parse_netstat_tcp_owners(&output)
}

#[cfg(all(not(test), windows))]
fn image_of(pid: u32) -> Option<String> {
    let mut cmd = std::process::Command::new(system_tool("tasklist.exe"));
    cmd.args(["/FI", &format!("PID eq {pid}"), "/FO", "TABLE", "/NH"]);
    crate::spawn_hidden(&mut cmd);
    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    parse_tasklist_table(&text)
        .into_iter()
        .find(|(_, found)| *found == pid)
        .map(|(image, _)| image)
}

#[cfg(all(not(test), windows))]
fn kill_process(pid: u32) -> bool {
    let mut cmd = std::process::Command::new(system_tool("taskkill.exe"));
    cmd.args(["/PID", &pid.to_string(), "/F"]);
    crate::spawn_hidden(&mut cmd);
    cmd.output().is_ok_and(|output| output.status.success())
}

#[cfg(all(not(test), target_os = "linux"))]
fn listening_owners() -> Vec<(u16, u32)> {
    let owners = socket_owner_pids();
    let mut out = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(table) else {
            continue;
        };
        out.extend(proc_tcp_owners(&text, &|inode| owners.get(&inode).copied()));
    }
    out
}

#[cfg(all(not(test), target_os = "linux"))]
fn socket_owner_pids() -> HashMap<u64, u32> {
    let mut owners = HashMap::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return owners;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let Some(inode) = target
                .to_str()
                .and_then(|target| target.strip_prefix("socket:["))
                .and_then(|target| target.strip_suffix(']'))
                .and_then(|inode| inode.parse::<u64>().ok())
            else {
                continue;
            };
            owners.insert(inode, pid);
        }
    }
    owners
}

#[cfg(all(not(test), target_os = "linux"))]
fn image_of(pid: u32) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let image = comm.trim();
    if image.is_empty() {
        None
    } else {
        Some(image.to_string())
    }
}

#[cfg(all(not(test), target_os = "macos"))]
fn listening_owners(our_ports: &[u16]) -> Vec<(u16, u32)> {
    let mut out = Vec::new();
    for &port in our_ports {
        let mut cmd = std::process::Command::new("/usr/sbin/lsof");
        cmd.args(["-t", "-n", "-P"])
            .arg(format!("-iTCP:{port}"))
            .arg("-sTCP:LISTEN")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let Ok(output) = cmd.output() else {
            continue;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        out.extend(parse_lsof_pids(&text).into_iter().map(|pid| (port, pid)));
    }
    out
}

#[cfg(all(not(test), target_os = "macos"))]
fn image_of(pid: u32) -> Option<String> {
    let mut cmd = std::process::Command::new("ps");
    cmd.args(["-o", "comm=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let output = cmd.output().ok()?;
    let image = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!image.is_empty()).then_some(image)
}

#[cfg(all(not(test), any(target_os = "linux", target_os = "macos")))]
fn kill_process(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    // SAFETY: kill(2) reads only the pid and a signal number; the pid was
    // resolved from a listening socket and its image matched ours.
    unsafe { libc::kill(pid, libc::SIGKILL) == 0 }
}

#[cfg(all(not(test), not(any(windows, target_os = "linux", target_os = "macos"))))]
fn listening_owners(_our_ports: &[u16]) -> Vec<(u16, u32)> {
    Vec::new()
}

#[cfg(all(not(test), not(any(windows, target_os = "linux", target_os = "macos"))))]
fn image_of(_pid: u32) -> Option<String> {
    None
}

#[cfg(all(not(test), not(any(windows, target_os = "linux", target_os = "macos"))))]
fn kill_process(_pid: u32) -> bool {
    false
}

#[cfg(not(test))]
pub fn production_startup_reap(our_ports: &[u16]) -> ReapReport {
    #[cfg(any(windows, target_os = "linux"))]
    let owners = listening_owners();
    #[cfg(not(any(windows, target_os = "linux")))]
    let owners = listening_owners(our_ports);

    startup_reap_and_sweep(
        our_ports,
        &std::env::temp_dir(),
        &owners,
        &image_of,
        &kill_process,
    )
}

fn validate_listen(
    name: &str,
    bind_ip: &str,
    port: u16,
    allow_zero: bool,
) -> Result<(), EngineError> {
    let bind = bind_ip.trim();
    if !bind.is_empty()
        && bind.parse::<std::net::IpAddr>().is_err()
        && !bind.eq_ignore_ascii_case("localhost")
    {
        return Err(EngineError::BadBind {
            name: name.to_string(),
            bind: bind_ip.to_string(),
        });
    }
    if port == 0 {
        if allow_zero {
            return Ok(());
        }
        return Err(EngineError::BadPort {
            name: name.to_string(),
            detail: "port 0 serves nothing (pick a concrete port or auto-assign before start)"
                .to_string(),
        });
    }
    if port < 1024 {
        return Err(EngineError::BadPort {
            name: name.to_string(),
            detail: format!(
                "port {port} is privileged (needs elevation); prefer the 10801-10999 auto range"
            ),
        });
    }
    if let Some(range) = reserved_range_of(port) {
        return Err(EngineError::ReservedPort {
            name: name.to_string(),
            port,
            range,
        });
    }
    Ok(())
}

pub fn validate_listen_for_save(name: &str, bind_ip: &str, port: u16) -> Result<(), EngineError> {
    validate_listen(name, bind_ip, port, true)
}

pub fn validate_listen_for_start(name: &str, bind_ip: &str, port: u16) -> Result<(), EngineError> {
    validate_listen(name, bind_ip, port, false)
}

pub fn resolve_egress_host(
    server: &str,
    resolver: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    let trimmed = server.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.parse::<std::net::IpAddr>().is_ok() {
        return Ok(());
    }

    if let Some((head, _)) = trimmed.split_once('/') {
        if head.trim().parse::<std::net::IpAddr>().is_ok() {
            return Ok(());
        }
    }
    resolver(trimmed)
}

pub fn default_egress_resolver(server: &str) -> Result<(), String> {
    use std::net::ToSocketAddrs as _;
    (server, 443)
        .to_socket_addrs()
        .map_err(|error| error.to_string())
        .and_then(|mut addrs| {
            addrs
                .next()
                .map(|_| ())
                .ok_or_else(|| "no addresses".to_string())
        })
}

fn egress_servers_of(params: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    ["server", "address"]
        .into_iter()
        .filter_map(|key| params.get(key).and_then(serde_json::Value::as_str))
        .map(|server| server.trim().to_string())
        .filter(|server| !server.is_empty() && !server.contains('/'))
        .collect()
}

pub fn validate_egress_resolution_with(
    configs: &[ProxyConfig],
    resolver: &dyn Fn(&str) -> Result<(), String>,
) -> Result<(), EngineError> {
    for config in configs {
        if is_custom_config_protocol(&config.protocol)
            || is_extra_core_protocol(&config.protocol)
            || is_chain_protocol(&config.protocol)
        {
            continue;
        }

        let params = params_object(config)?;
        for server in egress_servers_of(&params) {
            if resolve_egress_host(&server, resolver).is_err() {
                return Err(EngineError::DnsFailure {
                    name: config.name.clone(),
                    server,
                });
            }
        }
    }
    Ok(())
}

pub fn validate_egress_resolution(configs: &[ProxyConfig]) -> Result<(), EngineError> {
    validate_egress_resolution_with(configs, &default_egress_resolver)
}

const KNOWN_PARAM_KEYS: &[&str] = &[
    "server",
    "server_port",
    "server_ports",
    "address",
    "port",
    "uuid",
    "password",
    "method",
    "type",
    "tag",
    "tls",
    "security",
    "encryption",
    "sni",
    "alpn",
    "fp",
    "fingerprint",
    "network",
    "transport",
    "path",
    "host",
    "headers",
    "header_type",
    "headertype",
    "service_name",
    "servicename",
    "flow",
    "packet_encoding",
    "packetencoding",
    "public_key",
    "short_id",
    "reality",
    "ech",
    "utls",
    "cert_pinning",
    "disable_sni",
    "support-x25519mlkem768",
    "ed",
    "eh",
    "udp_over_tcp",
    "udp_over_tcp_version",
    "obfs",
    "obfs_host",
    "obfs_mode",
    "auth",
    "auth_str",
    "up",
    "down",
    "up_mbps",
    "down_mbps",
    "user",
    "username",
    "private_key",
    "publickey",
    "peer_public_key",
    "reserved",
    "keepalive",
    "keep_alive",
    "mtu",
    "dns",
    "version",
    "psk",
    "userkey",
    "reuse",
    "mode",
    "alter_id",
    "congestion",
    "hop_interval",
    "insecure",
    "allow_insecure",
    "allowinsecure",
    "socks",
    "http",
    "core",
    "config",
    "exe",
    "binary",
    "nodes",
    "name",
    "protocol",
    "local_address",
    "privatekey",
    "preshared_key",
    "pre_shared_key",
    "endpoint",
    "persistent_keepalive",
    "allowed_ips",
    "allowedips",
    "noise",
    "pattern",
    "payload",
];

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, &cb) in b.iter().enumerate() {
            current.push(
                (prev[j] + usize::from(ca != cb))
                    .min(prev[j + 1] + 1)
                    .min(current[j] + 1),
            );
        }
        prev = current;
    }
    prev[b.len()]
}

pub fn suggest_param_key(key: &str) -> Option<&'static str> {
    let lowered = key.to_ascii_lowercase();
    if lowered.len() < 4 {
        return None;
    }
    if KNOWN_PARAM_KEYS.contains(&lowered.as_str()) {
        return None;
    }
    KNOWN_PARAM_KEYS
        .iter()
        .filter(|known| known.len() >= 4)
        .map(|known| (*known, edit_distance(&lowered, known)))
        .filter(|(_, distance)| *distance <= 2)
        .min_by_key(|(known, distance)| (*distance, known.len()))
        .map(|(known, _)| known)
}

pub fn typo_hints_for(
    name: &str,
    protocol: &str,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Vec<String> {
    if is_custom_config_protocol(protocol)
        || is_custom_outbound_protocol(protocol)
        || is_extra_core_protocol(protocol)
        || is_chain_protocol(protocol)
    {
        return Vec::new();
    }
    let mut hints = Vec::new();
    let mut keys: Vec<&String> = params.keys().collect();
    keys.sort();
    for key in keys {
        if let Some(suggestion) = suggest_param_key(key) {
            hints.push(format!(
                "unknown param \"{key}\" for \"{name}\" (did you mean \"{suggestion}\"?)"
            ));
        }
    }
    hints
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRestartConfig {
    pub enabled: bool,
    pub max_retries: u32,
    pub base_backoff_secs: u64,
}

impl Default for AutoRestartConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_retries: 3,
            base_backoff_secs: 5,
        }
    }
}

pub fn auto_restart_backoff_secs(base_secs: u64, attempt: u32) -> u64 {
    base_secs.saturating_mul(1u64 << attempt.min(6)).min(300)
}

pub fn is_row_local_error(error: &EngineError) -> bool {
    matches!(
        error,
        EngineError::InvalidParamsJson { .. }
            | EngineError::BadParams { .. }
            | EngineError::UnsupportedProtocol { .. }
            | EngineError::BadAwg { .. }
            | EngineError::WrongLayer { .. }
            | EngineError::BadCustom { .. }
            | EngineError::BadExtra { .. }
            | EngineError::BadPreset { .. }
            | EngineError::ChainViolation { .. }
            | EngineError::BadBind { .. }
            | EngineError::BadPort { .. }
            | EngineError::ReservedPort { .. }
            | EngineError::DnsFailure { .. }
            | EngineError::RowPortUnavailable { .. }
    )
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartAllOutcome {
    pub applied: Vec<String>,

    pub failed: Vec<(String, EngineError)>,

    pub warnings: Vec<String>,

    pub error: Option<EngineError>,
}

/// T-05: the outcome of the ADDITIVE batch start (`Start checked`).
///
/// `applied` carries the requested ids that are serving after the call,
/// `failed` the rows that were refused on their own, and `error` the
/// engine-level refusal (the union or the single apply failed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartManyOutcome {
    pub applied: Vec<String>,

    pub failed: Vec<(String, EngineError)>,

    pub error: Option<EngineError>,
}

static CONFIG_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_config_path(stem: &str) -> PathBuf {
    let n = CONFIG_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut rand = [0u8; 8];
    if getrandom::fill(&mut rand).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let mixed = nanos.wrapping_add((n as u128).wrapping_mul(0x9e3779b97f4a7c15));
        rand.copy_from_slice(&mixed.to_ne_bytes()[..8]);
    }
    let r = u64::from_ne_bytes(rand);
    std::env::temp_dir().join(format!(
        "manyproxy-{stem}-{}-{n}-{r:016x}.json",
        std::process::id()
    ))
}

const LOG_POISON_NOTICE: &str = "log pipe unreadable (log reader failed)";

fn write_config_restricted(path: &Path, config_json: &str) -> Result<(), String> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            std::fs::remove_file(path)
                .map_err(|error| format!("cannot write engine config ({error})"))?;
            options
                .open(path)
                .map_err(|error| format!("cannot write engine config ({error})"))?
        }
        Err(error) => return Err(format!("cannot write engine config ({error})")),
    };
    file.write_all(config_json.as_bytes())
        .map_err(|error| format!("cannot write engine config ({error})"))?;
    drop(file);

    crate::store::harden_file_permissions(path);
    Ok(())
}

fn is_executable(path: &Path) -> bool {
    // The engine sidecars are plain files; a directory that opens is not a
    // runnable binary, and a missing one was already refused by the open.
    std::fs::File::open(path).is_ok_and(|file| {
        file.metadata().is_ok_and(|meta| {
            meta.is_file() && {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    meta.permissions().mode() & 0o111 != 0
                }
                #[cfg(not(unix))]
                {
                    true
                }
            }
        })
    })
}

pub fn normalize_bind_key(bind: &str) -> String {
    let trimmed = bind.trim();
    let lower = trimmed.to_ascii_lowercase();
    // Match is_loopback_bind's spellings exactly: a trailing dot on
    // `localhost.` and the mapped form of any IPv4 address are the same
    // socket as their plain spellings. 127/8 addresses other than .1
    // stay distinct - they are different sockets, not aliases.
    let parsed = trimmed.parse::<std::net::IpAddr>().ok().map(|ip| match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(|v4| v4.to_string())
            .unwrap_or_else(|| ip.to_string()),
        _ => ip.to_string(),
    });
    let host = parsed
        .map(|literal| literal.to_ascii_lowercase())
        .unwrap_or_else(|| {
            let bare = lower.strip_suffix('.').unwrap_or(&lower);
            bare.to_string()
        });
    let no_dot = host.strip_suffix('.').unwrap_or(&host);
    if matches!(no_dot, "" | "localhost" | "127.0.0.1" | "::1") {
        "loopback".to_string()
    } else {
        no_dot.to_string()
    }
}

pub fn is_loopback_bind(bind: &str) -> bool {
    let trimmed = bind.trim();
    if trimmed.eq_ignore_ascii_case("localhost")
        || trimmed
            .strip_suffix('.')
            .is_some_and(|bare| bare.eq_ignore_ascii_case("localhost"))
    {
        return true;
    }
    trimmed
        .parse::<std::net::IpAddr>()
        .map(is_loopback_ip)
        .unwrap_or(false)
}

/// The socket the ROW binds, as a `ToSocketAddrs` string. `[::1]:port` and
/// `127.0.0.1:port` are different sockets; probing one while the row binds
/// the other reports a free port that the bind then refuses.
fn probe_socket_addr(bind: &str, port: u16) -> String {
    let trimmed = bind.trim();
    match trimmed.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => format!("{v4}:{port}"),
        Ok(std::net::IpAddr::V6(v6)) => format!("[{v6}]:{port}"),
        // An empty bind is the default loopback; `localhost` keeps its
        // historical v4 spelling so resolution order cannot pick a v6 socket.
        Err(_) => format!("127.0.0.1:{port}"),
    }
}

/// T-05: the bind probe with an explicit attempt cap.
///
/// The engine's apply path can afford ten tries with a short sleep
/// between them (a port that was just released may still be settling).
/// The store's auto-assignment cannot: it asks for ONE try and moves on,
/// because a slow add is its own defect.
pub fn probe_bind_available_with(
    bind: &str,
    port: u16,
    attempts: u32,
) -> Result<std::net::TcpListener, String> {
    static PROBE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let _guard = PROBE_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let socket = probe_socket_addr(bind, port);
    let attempts = attempts.max(1);
    let mut last = format!("probe failed for {socket}");
    for attempt in 0..attempts {
        match std::net::TcpListener::bind(&socket) {
            Ok(listener) => return Ok(listener),
            Err(error) => {
                last = format!("{socket} is already in use ({error})");
                if attempt + 1 < attempts {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
    Err(last)
}

fn probe_bind_available(bind: &str, port: u16) -> Result<std::net::TcpListener, String> {
    probe_bind_available_with(bind, port, 10)
}

fn find_system_mutation_key(document: &serde_json::Value) -> Option<(String, String)> {
    fn walk(node: &serde_json::Value, path: &str) -> Option<(String, String)> {
        match node {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    let lowered = key.to_ascii_lowercase();
                    if lowered == "tun" || lowered == "dns" || lowered == "set_system_proxy" {
                        return Some((key.clone(), path.to_string()));
                    }

                    if lowered == "type" || lowered == "protocol" {
                        if let Some(kind) = value.as_str() {
                            let kind = kind.to_ascii_lowercase();
                            if kind == "tun" || kind == "dns" {
                                return Some((key.clone(), path.to_string()));
                            }
                        }
                    }
                    let child = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    if let Some(hit) = walk(value, &child) {
                        return Some(hit);
                    }
                }
                None
            }
            serde_json::Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    if let Some(hit) = walk(item, &format!("{path}[{index}]")) {
                        return Some(hit);
                    }
                }
                None
            }
            _ => None,
        }
    }
    walk(document, "$")
}

fn unconfirmed_lan(
    configs: &[ProxyConfig],
    confirmed: &HashSet<(String, String)>,
) -> Vec<(String, String, String)> {
    configs
        .iter()
        .filter(|row| requires_lan_confirm(&row.bind_ip))
        .filter(|row| !confirmed.contains(&(row.id.clone(), row.bind_ip.clone())))
        .map(|row| (row.id.clone(), row.name.clone(), row.bind_ip.clone()))
        .collect()
}

trait WaitTarget {
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>>;
    fn kill(&mut self) -> std::io::Result<()>;
}

impl WaitTarget for std::process::Child {
    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        std::process::Child::try_wait(self)
    }

    fn kill(&mut self) -> std::io::Result<()> {
        std::process::Child::kill(self)
    }
}

fn wait_child_bounded(target: &mut impl WaitTarget, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        match target.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = target.kill();
    for _ in 0..20 {
        match target.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = target.kill();
    matches!(target.try_wait(), Ok(Some(_)))
}

pub struct RealEngineBackend {
    child: Option<std::process::Child>,
    config_path: PathBuf,

    extra_exe: Option<PathBuf>,

    pinned_binary: Option<PathBuf>,

    log_buffer: Arc<Mutex<(u64, VecDeque<String>)>>,

    reader_gen: u64,

    /// One handle per log-reader thread this backend has spawned. A reader
    /// blocked on a pipe a grandchild inherited never sees EOF; the handle
    /// stays here so a later stop can join it instead of losing the thread
    /// and the buffer it clones.
    reader_handles: Vec<std::thread::JoinHandle<()>>,
}

pub const LOG_PIPE_BUFFER: usize = 2000;

fn push_pipe_line(buffer: &Arc<Mutex<(u64, VecDeque<String>)>>, expected_gen: u64, line: String) {
    match buffer.lock() {
        Ok(mut slot) => {
            if slot.0 != expected_gen {
                return;
            }
            if slot.1.len() >= LOG_PIPE_BUFFER {
                slot.1.pop_front();
            }
            slot.1.push_back(line);
        }
        Err(poison) => {
            let mut slot = poison.into_inner();
            if slot.0 != expected_gen {
                return;
            }
            if !slot.1.back().is_some_and(|last| last == LOG_POISON_NOTICE) {
                if slot.1.len() >= LOG_PIPE_BUFFER {
                    slot.1.pop_front();
                }
                slot.1.push_back(LOG_POISON_NOTICE.to_string());
            }
            if slot.1.len() >= LOG_PIPE_BUFFER {
                slot.1.pop_front();
            }
            slot.1.push_back(line);
        }
    }
}

impl RealEngineBackend {
    pub fn extra_slot() -> Self {
        Self {
            child: None,
            config_path: unique_config_path("extra"),
            extra_exe: None,
            pinned_binary: None,
            log_buffer: Arc::new(Mutex::new((0, VecDeque::new()))),
            reader_gen: 0,
            reader_handles: Vec::new(),
        }
    }

    fn resolve_binary(&self) -> Result<PathBuf, String> {
        if let Some(exe) = &self.extra_exe {
            if !is_executable(exe) {
                return Err(format!(
                    "extra-core executable is not executable: {}",
                    exe.display()
                ));
            }
            return Ok(exe.clone());
        }

        if let Some(pinned) = &self.pinned_binary {
            if is_executable(pinned) {
                return Ok(pinned.clone());
            }
        }
        Err("extra-core executable is missing (no exe set)".to_string())
    }

    fn start_args(&self) -> Vec<String> {
        vec!["-c".to_string()]
    }

    fn write_config(&self, config_json: &str) -> Result<PathBuf, String> {
        write_config_restricted(&self.config_path, config_json)?;
        Ok(self.config_path.clone())
    }

    fn stop_child(&mut self) {
        self.reader_gen = self.reader_gen.wrapping_add(1);
        let gen = self.reader_gen;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let reaped = wait_child_bounded(&mut child, Duration::from_secs(3));
            if !reaped {
                let _ = child.kill();
            }
        }

        match self.log_buffer.lock() {
            Ok(mut slot) => {
                slot.1.clear();
                slot.0 = gen;
            }
            Err(poison) => {
                let mut slot = poison.into_inner();
                slot.1.clear();
                slot.0 = gen;
            }
        }

        self.join_reader_handles(Duration::from_millis(500));
    }

    /// Joins every finished reader and keeps the ones that are still blocked,
    /// retrying them on the next stop or drop. Never blocks longer than
    /// `budget` in total: a reader stuck on an inherited pipe must not hang the
    /// caller that is stopping the engine.
    fn join_reader_handles(&mut self, budget: Duration) {
        let deadline = Instant::now() + budget;
        let mut outstanding: Vec<std::thread::JoinHandle<()>> = Vec::new();
        for handle in std::mem::take(&mut self.reader_handles) {
            while !handle.is_finished() {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(20)));
            }
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                outstanding.push(handle);
            }
        }
        self.reader_handles = outstanding;
    }
}

impl Default for RealEngineBackend {
    fn default() -> Self {
        Self::extra_slot()
    }
}

impl EngineBackend for RealEngineBackend {
    fn check_config(&mut self, config_json: &str) -> Result<(), String> {
        // Extra-core rows hand off to the user's executable; there is no
        // generic way to check its config, so writing and removing the file
        // is the whole contract (the spawn is the real check).
        let _ = self.resolve_binary()?;
        self.write_config(config_json)?;

        self.remove_config_file();
        Ok(())
    }

    fn start(&mut self, config_json: &str) -> Result<(), String> {
        let binary = self.resolve_binary()?;

        self.stop_child();
        let path = self.write_config(config_json)?;

        let mut cmd = std::process::Command::new(&binary);
        cmd.args(self.start_args())
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        crate::spawn_hidden(&mut cmd);
        let spawn = crate::spawn_tied(&mut cmd);
        let mut child = match spawn {
            Ok(child) => child,

            Err(error) => {
                self.remove_config_file();
                return Err(format!("engine failed to start ({error})"));
            }
        };
        let gen = self.reader_gen;
        match child.stderr.take() {
            Some(pipe) => {
                let buffer = self.log_buffer.clone();
                let handle = std::thread::spawn(move || {
                    use std::io::BufRead as _;
                    let reader = std::io::BufReader::new(pipe);
                    for line in reader.lines() {
                        match line {
                            Ok(text) => push_pipe_line(&buffer, gen, text),
                            Err(error) => {
                                push_pipe_line(
                                    &buffer,
                                    gen,
                                    format!("log pipe unreadable ({error})"),
                                );
                                break;
                            }
                        }
                    }
                });
                self.reader_handles.push(handle);
            }
            None => {
                push_pipe_line(
                    &self.log_buffer,
                    gen,
                    "log pipe unavailable (sidecar stderr was not piped)".to_string(),
                );
            }
        }
        self.child = Some(child);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop_child();
        self.remove_config_file();
    }

    fn is_running(&self) -> bool {
        self.child.is_some()
    }

    fn process_id(&self) -> Option<u32> {
        self.child.as_ref().map(|child| child.id())
    }

    fn poll_exit(&mut self) -> Option<String> {
        let status = match self.child.as_mut()?.try_wait() {
            Ok(Some(status)) => status,
            Ok(None) => return None,
            Err(error) => {
                self.child = None;
                self.remove_config_file();
                return Some(format!("engine exited (unknown: {error})"));
            }
        };
        self.child = None;

        self.remove_config_file();
        Some(format!("engine exited ({status})"))
    }

    fn drain_log_lines(&mut self) -> Vec<String> {
        match self.log_buffer.lock() {
            Ok(mut slot) => std::mem::take(&mut slot.1).into_iter().collect(),
            Err(poison) => {
                let mut slot = poison.into_inner();
                let mut lines: Vec<String> = std::mem::take(&mut slot.1).into_iter().collect();
                lines.push(LOG_POISON_NOTICE.to_string());
                lines
            }
        }
    }

    fn set_extra_exe(&mut self, exe: PathBuf) {
        self.extra_exe = Some(exe);
    }

    fn clear_extra_exe(&mut self) {
        self.extra_exe = None;
    }

    fn pin_binary(&mut self, path: PathBuf) {
        self.pinned_binary = Some(path);
    }

    fn remove_config_file(&self) {
        self.shred_and_remove_config_file();
    }
}

impl RealEngineBackend {
    /// The config carries the row secrets in plaintext. Overwrite it before
    /// unlinking so a removal that fails (another handle still open) cannot
    /// leave the credentials readable, then retry the unlink briefly. A
    /// failure the backend cannot escalate goes to the log buffer the user is
    /// already watching.
    fn shred_and_remove_config_file(&self) {
        const ATTEMPTS: u32 = 5;
        let mut last: Option<std::io::Error> = None;
        for attempt in 0..ATTEMPTS {
            match self.shred_config_file() {
                Err(error) => last = Some(error),
                Ok(false) => return,
                Ok(true) => match std::fs::remove_file(&self.config_path) {
                    Ok(()) => return,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                    Err(error) => last = Some(error),
                },
            }
            if attempt + 1 < ATTEMPTS {
                std::thread::sleep(Duration::from_millis(10 * u64::from(attempt + 1)));
            }
        }
        if let Some(error) = last {
            push_pipe_line(
                &self.log_buffer,
                self.reader_gen,
                format!(
                    "engine config file left on disk ({}): {error}",
                    self.config_path.display()
                ),
            );
        }
    }

    /// `Ok(false)` means the file is already gone.
    fn shred_config_file(&self) -> Result<bool, std::io::Error> {
        use std::io::Write as _;
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .open(&self.config_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        let len = file.metadata()?.len();
        let zeros = [0u8; 4096];
        let mut left = len;
        while left > 0 {
            let take = left.min(zeros.len() as u64) as usize;
            file.write_all(&zeros[..take])?;
            left -= take as u64;
        }
        file.sync_all()?;
        Ok(true)
    }
}

impl Drop for RealEngineBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The mihomo sidecar. One `-d` directory per process: several mihomo
/// processes sharing one home fight over `cache.db` and traffic silently
/// fails, so each backend owns a directory under the temp dir and removes it
/// with the config file.
pub struct MihomoBackend {
    child: Option<std::process::Child>,
    config_path: PathBuf,
    home_dir: PathBuf,
    pinned_binary: Option<PathBuf>,

    log_buffer: Arc<Mutex<(u64, VecDeque<String>)>>,

    reader_gen: u64,

    reader_handles: Vec<std::thread::JoinHandle<()>>,
}

impl MihomoBackend {
    pub fn new() -> Self {
        let config_path = unique_config_path("mihomo");
        let home_dir = config_path
            .parent()
            .map(|parent| parent.join("mihomo-home"))
            .unwrap_or_else(|| std::env::temp_dir().join("mihomo-home"));
        Self {
            child: None,
            config_path,
            home_dir,
            pinned_binary: None,
            log_buffer: Arc::new(Mutex::new((0, VecDeque::new()))),
            reader_gen: 0,
            reader_handles: Vec::new(),
        }
    }

    fn resolve_binary(&self) -> Result<PathBuf, String> {
        if let Some(pinned) = &self.pinned_binary {
            if is_executable(pinned) {
                return Ok(pinned.clone());
            }
        }
        resolve_engine_binary().map_err(|error| error.to_string())
    }

    fn ensure_home_dir(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.home_dir)
            .map_err(|error| format!("cannot create mihomo home dir ({error})"))
    }

    fn write_config(&self, config_json: &str) -> Result<PathBuf, String> {
        write_config_restricted(&self.config_path, config_json)?;
        Ok(self.config_path.clone())
    }

    fn stop_child(&mut self) {
        self.reader_gen = self.reader_gen.wrapping_add(1);
        let gen = self.reader_gen;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let reaped = wait_child_bounded(&mut child, Duration::from_secs(3));
            if !reaped {
                let _ = child.kill();
            }
        }

        match self.log_buffer.lock() {
            Ok(mut slot) => {
                slot.1.clear();
                slot.0 = gen;
            }
            Err(poison) => {
                let mut slot = poison.into_inner();
                slot.1.clear();
                slot.0 = gen;
            }
        }

        self.join_reader_handles(Duration::from_millis(500));
    }

    fn join_reader_handles(&mut self, budget: Duration) {
        let deadline = Instant::now() + budget;
        let mut outstanding: Vec<std::thread::JoinHandle<()>> = Vec::new();
        for handle in std::mem::take(&mut self.reader_handles) {
            while !handle.is_finished() {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(20)));
            }
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                outstanding.push(handle);
            }
        }
        self.reader_handles = outstanding;
    }

    /// The `-d` directory carries no secrets beyond `cache.db`'s selection
    /// state (store-selected is off), so an unlink is enough; leftover files
    /// are swept with the rest of the temp dir on the next start.
    fn remove_home_dir(&self) {
        let _ = std::fs::remove_dir_all(&self.home_dir);
    }
}

impl Default for MihomoBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineBackend for MihomoBackend {
    fn check_config(&mut self, config_json: &str) -> Result<(), String> {
        let binary = self.resolve_binary()?;
        self.ensure_home_dir()?;
        let path = self.write_config(config_json)?;
        let mut cmd = std::process::Command::new(&binary);
        cmd.arg("-t")
            .arg("-d")
            .arg(&self.home_dir)
            .arg("-f")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        crate::spawn_hidden(&mut cmd);
        let output = crate::spawn_tied(&mut cmd).and_then(|child| child.wait_with_output());
        self.remove_config_file();
        let output = output.map_err(|error| format!("mihomo check could not run ({error})"))?;

        if output.status.success() {
            Ok(())
        } else {
            // mihomo logs to stdout and leaves stderr empty, on a refused
            // config as much as at runtime.
            let mut report = String::from_utf8_lossy(&output.stdout).into_owned();
            report.push_str(&String::from_utf8_lossy(&output.stderr));
            Err(truncate_detail(&strip_ansi_codes(&report)))
        }
    }

    fn start(&mut self, config_json: &str) -> Result<(), String> {
        let binary = self.resolve_binary()?;
        self.ensure_home_dir()?;

        self.stop_child();
        let path = self.write_config(config_json)?;

        let mut cmd = std::process::Command::new(&binary);
        cmd.arg("-d")
            .arg(&self.home_dir)
            .arg("-f")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            // mihomo writes every log line, startup to runtime, to stdout and
            // leaves stderr empty; pipe both so nothing it says is lost.
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        crate::spawn_hidden(&mut cmd);
        let spawn = crate::spawn_tied(&mut cmd);
        let mut child = match spawn {
            Ok(child) => child,
            Err(error) => {
                self.remove_config_file();
                return Err(format!("mihomo failed to start ({error})"));
            }
        };
        let gen = self.reader_gen;
        let mut spawn_reader = |pipe: Box<dyn std::io::Read + Send>| {
            let buffer = self.log_buffer.clone();
            self.reader_handles.push(std::thread::spawn(move || {
                use std::io::BufRead as _;
                let reader = std::io::BufReader::new(pipe);
                for line in reader.lines() {
                    match line {
                        Ok(text) => push_pipe_line(&buffer, gen, text),
                        Err(error) => {
                            push_pipe_line(&buffer, gen, format!("log pipe unreadable ({error})"));
                            break;
                        }
                    }
                }
            }));
        };
        match (child.stdout.take(), child.stderr.take()) {
            (Some(stdout), stderr) => {
                spawn_reader(Box::new(stdout));
                if let Some(stderr) = stderr {
                    spawn_reader(Box::new(stderr));
                }
            }
            (None, _) => {
                push_pipe_line(
                    &self.log_buffer,
                    gen,
                    "log pipe unavailable (mihomo stdout was not piped)".to_string(),
                );
            }
        }
        self.child = Some(child);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop_child();
        self.remove_config_file();
        self.remove_home_dir();
    }

    fn is_running(&self) -> bool {
        self.child.is_some()
    }

    fn process_id(&self) -> Option<u32> {
        self.child.as_ref().map(|child| child.id())
    }

    fn poll_exit(&mut self) -> Option<String> {
        let status = match self.child.as_mut()?.try_wait() {
            Ok(Some(status)) => status,
            Ok(None) => return None,
            Err(error) => {
                self.child = None;
                self.remove_config_file();
                return Some(format!("mihomo exited (unknown: {error})"));
            }
        };
        self.child = None;

        self.remove_config_file();
        Some(format!("mihomo exited ({status})"))
    }

    fn drain_log_lines(&mut self) -> Vec<String> {
        match self.log_buffer.lock() {
            Ok(mut slot) => std::mem::take(&mut slot.1).into_iter().collect(),
            Err(poison) => {
                let mut slot = poison.into_inner();
                let mut lines: Vec<String> = std::mem::take(&mut slot.1).into_iter().collect();
                lines.push(LOG_POISON_NOTICE.to_string());
                lines
            }
        }
    }

    fn pin_binary(&mut self, path: PathBuf) {
        self.pinned_binary = Some(path);
    }

    fn remove_config_file(&self) {
        self.shred_and_remove_config_file();
    }
}

impl MihomoBackend {
    /// Same contract as the stock backend's: overwrite before unlink so a
    /// removal that fails cannot leave the credentials readable.
    fn shred_and_remove_config_file(&self) {
        const ATTEMPTS: u32 = 5;
        let mut last: Option<std::io::Error> = None;
        for attempt in 0..ATTEMPTS {
            match self.shred_config_file() {
                Err(error) => last = Some(error),
                Ok(false) => return,
                Ok(true) => match std::fs::remove_file(&self.config_path) {
                    Ok(()) => return,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                    Err(error) => last = Some(error),
                },
            }
            if attempt + 1 < ATTEMPTS {
                std::thread::sleep(Duration::from_millis(10 * u64::from(attempt + 1)));
            }
        }
        if let Some(error) = last {
            push_pipe_line(
                &self.log_buffer,
                self.reader_gen,
                format!(
                    "mihomo config file left on disk ({}): {error}",
                    self.config_path.display()
                ),
            );
        }
    }

    /// `Ok(false)` means the file is already gone.
    fn shred_config_file(&self) -> Result<bool, std::io::Error> {
        use std::io::Write as _;
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .open(&self.config_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        let len = file.metadata()?.len();
        let zeros = [0u8; 4096];
        let mut left = len;
        while left > 0 {
            let take = left.min(zeros.len() as u64) as usize;
            file.write_all(&zeros[..take])?;
            left -= take as u64;
        }
        file.sync_all()?;
        Ok(true)
    }
}

impl Drop for MihomoBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
struct FakeState {
    running: bool,
    last_config: Option<String>,
    check_calls: usize,
    fail_check: Option<String>,

    fail_start: Option<String>,

    /// Every `start` fails, including the rollback restart a failed apply
    /// attempts — the shard ends up dead with no way back.
    fail_start_always: Option<String>,
    exited: Option<String>,
    pending_logs: Vec<String>,

    /// T-30: the pid the fake shard pretends to have spawned.
    pid: Option<u32>,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub struct FakeHandle {
    state: Rc<RefCell<FakeState>>,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeHandle {
    pub fn last_config(&self) -> Option<String> {
        self.state.borrow().last_config.clone()
    }

    pub fn is_running(&self) -> bool {
        self.state.borrow().running
    }

    pub fn check_calls(&self) -> usize {
        self.state.borrow().check_calls
    }

    pub fn fail_check(&self, detail: &str) {
        self.state.borrow_mut().fail_check = Some(detail.to_string());
    }

    pub fn fail_start(&self, detail: &str) {
        self.state.borrow_mut().fail_start = Some(detail.to_string());
    }

    /// Every `start` fails from now on — the batch start and the rollback
    /// restart both, so the shard cannot recover.
    pub fn fail_start_always(&self, detail: &str) {
        self.state.borrow_mut().fail_start_always = Some(detail.to_string());
    }

    pub fn clear_failures(&self) {
        let mut state = self.state.borrow_mut();
        state.fail_check = None;
        state.fail_start = None;
        state.fail_start_always = None;
    }

    pub fn inject_crash(&self, cause: &str) {
        let mut state = self.state.borrow_mut();
        state.running = false;
        state.pid = None;
        state.exited = Some(cause.to_string());
    }

    pub fn emit_log(&self, line: &str) {
        self.state.borrow_mut().pending_logs.push(line.to_string());
    }

    /// T-30: PRETEND this shard's child runs with `pid` (`None` = no child).
    pub fn set_pid(&self, pid: Option<u32>) {
        self.state.borrow_mut().pid = pid;
    }
}

#[cfg(any(test, feature = "test-support"))]
pub struct FakeEngineBackend {
    state: Rc<RefCell<FakeState>>,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeEngineBackend {
    pub fn shared() -> (Self, FakeHandle) {
        let state = Rc::new(RefCell::new(FakeState::default()));
        (
            Self {
                state: state.clone(),
            },
            FakeHandle { state },
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Default for FakeEngineBackend {
    fn default() -> Self {
        Self::shared().0
    }
}

#[cfg(any(test, feature = "test-support"))]
impl EngineBackend for FakeEngineBackend {
    fn check_config(&mut self, _config_json: &str) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        state.check_calls += 1;
        state.fail_check.clone().map_or(Ok(()), Err)
    }

    fn start(&mut self, config_json: &str) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        let refusal = state
            .fail_start
            .take()
            .or_else(|| state.fail_start_always.clone());
        if let Some(detail) = refusal {
            state.running = false;
            return Err(detail);
        }
        state.running = true;
        state.exited = None;
        state.last_config = Some(config_json.to_string());
        Ok(())
    }

    fn stop(&mut self) {
        let mut state = self.state.borrow_mut();
        state.running = false;
        state.pid = None;
    }

    fn is_running(&self) -> bool {
        self.state.borrow().running
    }

    fn process_id(&self) -> Option<u32> {
        self.state.borrow().pid
    }

    fn poll_exit(&mut self) -> Option<String> {
        self.state.borrow_mut().exited.take()
    }

    fn drain_log_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.state.borrow_mut().pending_logs)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    Stopped,
    Running,
    Crashed { cause: String },
}

pub struct EngineController {
    backend: Box<dyn EngineBackend>,

    extra_backends: Vec<Box<dyn EngineBackend>>,

    #[allow(clippy::type_complexity)]
    extra_probe: Box<dyn Fn(&str) -> Result<PathBuf, EngineError>>,

    engine_probe: Box<dyn Fn() -> Result<PathBuf, EngineError>>,

    lan_confirmed: HashSet<(String, String)>,

    served: Option<String>,

    served_extra: Vec<Option<String>>,

    active: Vec<ProxyConfig>,
    status: EngineStatus,
    last_error: Option<String>,
    last_config_json: Option<String>,

    clash: Vec<ClashTarget>,

    generation: u64,

    crashed: HashSet<Shard>,

    pending_crash: Option<String>,

    totals_stale: bool,

    auto_restart: AutoRestartConfig,

    restart_attempts: u32,

    last_restart_attempt: Option<Instant>,

    preset_rules: HashMap<String, Vec<serde_json::Value>>,

    global_preset_id: String,
}

fn missing_extra_for(error: EngineError, rows: &str) -> EngineError {
    match error {
        EngineError::MissingExtraBinary {
            binary, searched, ..
        } => EngineError::MissingExtraBinary {
            rows: rows.to_string(),
            binary,
            searched,
        },
        other => other,
    }
}

impl EngineController {
    pub fn new(backend: Box<dyn EngineBackend>) -> Self {
        Self {
            backend,
            extra_backends: vec![Box::new(RealEngineBackend::extra_slot())],
            extra_probe: Box::new(resolve_extra_binary),
            engine_probe: Box::new(resolve_engine_binary),
            lan_confirmed: HashSet::new(),
            served: None,
            served_extra: vec![None],
            active: Vec::new(),
            status: EngineStatus::Stopped,
            last_error: None,
            last_config_json: None,
            clash: Vec::new(),
            generation: 0,
            crashed: HashSet::new(),
            pending_crash: None,
            totals_stale: false,
            auto_restart: AutoRestartConfig::default(),
            restart_attempts: 0,
            last_restart_attempt: None,
            preset_rules: HashMap::new(),
            global_preset_id: crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID.to_string(),
        }
    }

    pub fn production() -> Self {
        Self::new(Box::new(MihomoBackend::new()))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fake() -> (Self, FakeHandle) {
        let (backend, handle) = FakeEngineBackend::shared();
        (
            Self {
                backend: Box::new(backend),
                extra_backends: vec![Box::new(FakeEngineBackend::default())],
                extra_probe: Box::new(|exe| {
                    Err(EngineError::MissingExtraBinary {
                        rows: String::new(),
                        binary: exe.to_string(),
                        searched: "test-seam (no app dir)".to_string(),
                    })
                }),
                engine_probe: Box::new(|| Ok(PathBuf::from("test-mihomo-bin"))),
                lan_confirmed: HashSet::new(),
                served: None,
                served_extra: vec![None],
                active: Vec::new(),
                status: EngineStatus::Stopped,
                last_error: None,
                last_config_json: None,
                clash: Vec::new(),
                generation: 0,
                crashed: HashSet::new(),
                pending_crash: None,
                totals_stale: false,
                auto_restart: AutoRestartConfig::default(),
                restart_attempts: 0,
                last_restart_attempt: None,
                preset_rules: HashMap::new(),
                global_preset_id: crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID.to_string(),
            },
            handle,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn push_test_extra_backend(&mut self) -> FakeHandle {
        let (backend, handle) = FakeEngineBackend::shared();
        self.extra_backends.push(Box::new(backend));
        self.served_extra.push(None);
        handle
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_extra_probe(
        &mut self,
        probe: impl Fn(&str) -> Result<PathBuf, EngineError> + 'static,
    ) {
        self.extra_probe = Box::new(probe);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn set_preset_rules(&mut self, presets: HashMap<String, Vec<serde_json::Value>>) {
        self.preset_rules = presets;
    }

    pub fn set_global_preset(&mut self, id: String, rules: Vec<serde_json::Value>) {
        let trimmed = id.trim().to_string();
        self.global_preset_id = if trimmed.is_empty() {
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID.to_string()
        } else {
            trimmed
        };
        if self.global_preset_id != crate::preset::GLOBAL_PRESET_PROXY_ALL_ID {
            self.preset_rules
                .insert(self.global_preset_id.clone(), rules);
        }
    }

    pub fn global_preset_id(&self) -> &str {
        &self.global_preset_id
    }

    /// Same: staged rule sets never reach the mihomo document.
    pub fn set_rule_set_files(&mut self, _files: HashMap<String, PathBuf>) {}

    pub fn crashed_shards(&self) -> Vec<String> {
        let extra_ids = self.extra_ids();
        let mut shards: Vec<String> = self
            .crashed
            .iter()
            .map(|shard| shard_label(*shard, &extra_ids))
            .collect();
        shards.sort();
        shards
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_shard_crashed(&self, shard: Shard) -> bool {
        self.crashed.contains(&shard)
    }

    fn extra_ids(&self) -> Vec<String> {
        self.active
            .iter()
            .filter(|row| is_extra_core_protocol(&row.protocol))
            .map(|row| row.id.clone())
            .collect()
    }

    fn shard_of_row(&self, row: &ProxyConfig) -> Option<Shard> {
        if is_extra_core_protocol(&row.protocol) {
            return self.extra_slot_index(&row.id).map(Shard::Extra);
        }
        Some(Shard::Main)
    }

    pub fn ids_on_crashed_shards(&self) -> Vec<String> {
        if self.crashed.is_empty() {
            return Vec::new();
        }
        self.active
            .iter()
            .filter(|row| {
                self.shard_of_row(row)
                    .is_some_and(|shard| self.crashed.contains(&shard))
            })
            .map(|row| row.id.clone())
            .collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn totals_stale(&self) -> bool {
        self.totals_stale
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_totals_stale(&mut self) {
        self.totals_stale = false;
    }

    pub fn live_clash_targets(&self) -> Vec<ClashTarget> {
        self.clash
            .iter()
            .filter(|target| target.core != "mihomo" || !self.crashed.contains(&Shard::Main))
            .cloned()
            .collect()
    }

    pub fn set_auto_restart(&mut self, config: AutoRestartConfig) {
        if !config.enabled {
            self.restart_attempts = 0;
            self.last_restart_attempt = None;
        }
        self.auto_restart = config;
    }

    pub fn auto_restart(&self) -> &AutoRestartConfig {
        &self.auto_restart
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn restart_attempts(&self) -> u32 {
        self.restart_attempts
    }

    /// The most recent crash cause, retained until a notification or restart
    /// handles it so a later `reload` can still surface it after the tick drained
    /// the backend's one-shot exit event.
    pub fn pending_crash(&self) -> Option<String> {
        if self.active.is_empty() {
            return None;
        }
        self.pending_crash.clone()
    }

    pub fn clear_pending_crash(&mut self) {
        self.pending_crash = None;
    }

    pub fn auto_restart_due(&self, now: Instant) -> bool {
        if !self.auto_restart.enabled || self.crashed.is_empty() {
            return false;
        }
        if self.restart_attempts >= self.auto_restart.max_retries {
            return false;
        }
        match self.last_restart_attempt {
            None => true,
            Some(last) => {
                now.duration_since(last)
                    >= Duration::from_secs(auto_restart_backoff_secs(
                        self.auto_restart.base_backoff_secs,
                        self.restart_attempts,
                    ))
            }
        }
    }

    pub fn note_auto_restart_attempt(&mut self, now: Instant) {
        self.restart_attempts = self.restart_attempts.saturating_add(1);
        self.last_restart_attempt = Some(now);
    }

    pub fn note_restart_success(&mut self) {
        self.crashed.clear();
        self.pending_crash = None;
        self.totals_stale = false;
    }

    /// Resets the retry budget only once a shard has stayed continuously up for
    /// at least `base_backoff_secs` after its last restart attempt. A successful
    /// `apply()` only proves a spawn, so a core that crashes again immediately
    /// keeps its attempts and the backoff escalates until `max_retries`.
    pub fn settle_restart_budget(&mut self, now: Instant) {
        if self.restart_attempts == 0 || !self.crashed.is_empty() {
            return;
        }
        let steady = Duration::from_secs(self.auto_restart.base_backoff_secs.max(1));
        if self
            .last_restart_attempt
            .is_some_and(|last| now.saturating_duration_since(last) >= steady)
        {
            self.restart_attempts = 0;
            self.last_restart_attempt = None;
        }
    }

    pub fn restart_crashed(&mut self) -> Result<(), EngineError> {
        self.generation = self.generation.wrapping_add(1);
        if self.crashed.is_empty() {
            return Ok(());
        }
        match self.apply() {
            Ok(()) => {
                self.note_restart_success();
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// `Secret` wipes the plaintext when the target is dropped, so clearing
    /// the list is the whole job.
    fn clear_clash_secrets(&mut self) {
        self.clash.clear();
    }

    fn drop_crashed_served(&mut self, shard: Shard) {
        match shard {
            Shard::Main => self.served = None,
            Shard::Extra(index) => {
                if index < self.served_extra.len() {
                    self.served_extra[index] = None;
                }
            }
        }
    }

    fn shard_of_row_exists(&self, shard: Shard) -> bool {
        self.active
            .iter()
            .any(|row| self.shard_of_row(row) == Some(shard))
    }

    fn shard_backend_running(&self, shard: Shard) -> bool {
        match shard {
            Shard::Main => self.backend.is_running(),
            Shard::Extra(index) => self
                .extra_backends
                .get(index)
                .is_some_and(|slot| slot.is_running()),
        }
    }

    /// Drops crash state for shards that a successful `apply()` has resolved:
    /// either the core is serving again, or no active row targets it anymore.
    fn reap_recovered_crashes(&mut self) {
        if self.crashed.is_empty() {
            return;
        }
        let recovered: Vec<Shard> = self
            .crashed
            .iter()
            .filter(|shard| {
                !self.shard_of_row_exists(**shard) || self.shard_backend_running(**shard)
            })
            .copied()
            .collect();
        for shard in recovered {
            self.crashed.remove(&shard);
        }
        if self.crashed.is_empty() {
            self.pending_crash = None;
        }
    }

    pub fn stop_one_result(&mut self, id: &str) -> (bool, Option<EngineError>) {
        self.generation = self.generation.wrapping_add(1);
        let before = self.active.len();
        let prev = self.active.clone();
        self.active.retain(|row| row.id != id);
        if self.active.len() == before {
            return (false, None);
        }
        if let Err(error) = self.apply() {
            self.active = prev;
            self.prune_lan_confirmed();
            return (true, Some(error));
        }
        self.prune_lan_confirmed();
        (true, None)
    }

    pub fn stop_all_result(&mut self) -> Option<EngineError> {
        self.generation = self.generation.wrapping_add(1);
        let prev = self.active.clone();
        self.active.clear();
        if let Err(error) = self.apply() {
            self.active = prev;
            self.prune_lan_confirmed();
            return Some(error);
        }
        self.prune_lan_confirmed();
        None
    }

    pub fn start_all_subset(
        &mut self,
        configs: &[ProxyConfig],
        confirmed: bool,
    ) -> StartAllOutcome {
        let mut outcome = StartAllOutcome::default();
        if configs.is_empty() {
            self.active.clear();
            let result = self.apply();
            self.prune_lan_confirmed();
            if let Err(error) = result {
                outcome.error = Some(error);
            }
            return outcome;
        }

        let mut candidate: Vec<ProxyConfig> = Vec::with_capacity(configs.len());
        for row in configs {
            match validate_activation(std::slice::from_ref(row)) {
                Ok(_) => candidate.push(row.clone()),
                Err(error) => {
                    outcome.failed.push((row.name.clone(), error));
                }
            }
        }

        let mut plan_warnings = Vec::new();
        let mut union_error: Option<EngineError> = None;
        match validate_activation(&candidate) {
            Ok(plan) => {
                plan_warnings = plan.warnings.clone();
            }
            Err(error) => {
                union_error = Some(error);
            }
        }
        if let Some(error) = union_error {
            for row in &candidate {
                outcome.failed.push((row.name.clone(), error.clone()));
            }
            outcome.error = Some(error);
            return outcome;
        }
        if candidate.is_empty() {
            return outcome;
        }
        outcome.warnings = plan_warnings;

        let prev = self.active.clone();
        self.generation = self.generation.wrapping_add(1);
        self.active = candidate.clone();
        if let Err(error) = self.enforce_lan_confirm(&candidate, confirmed) {
            self.active = prev;
            self.prune_lan_confirmed();
            outcome.error = Some(error.clone());
            for row in &candidate {
                outcome.failed.push((row.name.clone(), error.clone()));
            }
            return outcome;
        }
        match self.apply() {
            Ok(()) => {
                self.prune_lan_confirmed();
                outcome.applied = candidate.iter().map(|row| row.id.clone()).collect();
            }
            Err(error) => {
                self.active = prev;
                self.prune_lan_confirmed();
                outcome.error = Some(error.clone());
                for row in &candidate {
                    outcome.failed.push((row.name.clone(), error.clone()));
                }
            }
        }
        outcome
    }

    /// T-05: the batch path for `Start checked`.
    ///
    /// ADDITIVE: the union of what already serves and what the caller asked
    /// for is validated once and applied once. A twenty-row batch does not
    /// flap the engine twenty times, and the rows that were already serving
    /// keep serving — the union replaces an active row BY ID, it never
    /// substitutes the serving set for the requested one.
    ///
    /// A row that cannot start on its own (bad params, a reserved port, a
    /// port another row already serves) is named in `failed` and left out of
    /// the union, so one bad row does not sink the batch. The union itself
    /// is validated once; if the union or the single apply fails, the
    /// previous `active` is restored and the batch is refused. The status is
    /// NOT restored: `apply` has already rolled back and set the honest
    /// value, and a stale `Running` would claim a serving engine while the
    /// failed rollback left no shard alive.
    pub fn start_many_additive(
        &mut self,
        configs: &[ProxyConfig],
        confirmed: bool,
    ) -> StartManyOutcome {
        let mut outcome = StartManyOutcome::default();
        if configs.is_empty() {
            return outcome;
        }

        // Per-row validation first. The rows that stay in `self.active` and
        // are NOT being re-checked keep their port, so only the rows the
        // caller replaces can be taken.
        let requested: HashSet<&str> = configs.iter().map(|row| row.id.as_str()).collect();
        let mut taken: HashMap<(String, u16), String> = HashMap::new();
        for row in &self.active {
            if requested.contains(row.id.as_str()) {
                continue;
            }
            taken.insert(
                (normalize_bind_key(&row.bind_ip), row.port),
                row.name.clone(),
            );
        }

        let mut candidates: Vec<ProxyConfig> = Vec::with_capacity(configs.len());
        // Requested rows that are in `active` but no longer serve: their shard
        // is dead, so they hold nothing and must not stay in the union — that
        // would make `apply` refuse the batch for a port they no longer serve.
        // A dead row that passes the preflight is re-added from `candidates`.
        let dropped_dead: HashSet<String> = self
            .active
            .iter()
            .filter(|active| requested.contains(active.id.as_str()) && !self.is_running(&active.id))
            .map(|active| active.id.clone())
            .collect();
        for row in configs {
            // 1. the row on its own.
            if let Err(error) = validate_activation(std::slice::from_ref(row)) {
                outcome.failed.push((row.name.clone(), error));
                continue;
            }
            // 2. the socket: the DB knows which ports are ASSIGNED, the
            // socket knows which are HELD. A row whose port another process
            // holds is named and left out of the union, so the batch
            // survives one occupied port and the ONE apply only carries
            // the free rows. A row that is in `active` but whose shard is
            // dead holds nothing, so it is probed like any other row and,
            // when the probe fails, named and left out of the union.
            if !is_custom_config_protocol(&row.protocol)
                && !self.serves_this_endpoint(row)
                && probe_bind_available(&row.bind_ip, row.port).is_err()
            {
                let error = match self.own_port_holder(row.port) {
                    // Our own sidecar holds it under another bind: that
                    // is a conflict with a serving row, not a stranger.
                    Some(first) => EngineError::PortConflict {
                        bind: row.bind_ip.clone(),
                        port: row.port,
                        first: first.to_string(),
                        second: row.name.clone(),
                    },
                    None => EngineError::RowPortUnavailable {
                        bind: row.bind_ip.clone(),
                        port: row.port,
                        name: row.name.clone(),
                    },
                };
                outcome.failed.push((row.name.clone(), error));
                continue;
            }
            // 3. the port another row already serves.
            let key = (normalize_bind_key(&row.bind_ip), row.port);
            if let Some(first) = taken.get(&key) {
                let error = EngineError::PortConflict {
                    bind: row.bind_ip.clone(),
                    port: row.port,
                    first: first.clone(),
                    second: row.name.clone(),
                };
                outcome.failed.push((row.name.clone(), error));
                continue;
            }
            taken.insert(key, row.name.clone());
            candidates.push(row.clone());
        }
        if candidates.is_empty() {
            return outcome;
        }

        // The union: what serves now, plus the checked rows (by id). A dead
        // row is not serving, so it is not part of the union.
        let mut union = self.active.clone();
        union.retain(|row| !dropped_dead.contains(&row.id));
        for row in &candidates {
            if let Some(slot) = union.iter_mut().find(|active| active.id == row.id) {
                *slot = row.clone();
            } else {
                union.push(row.clone());
            }
        }

        // The union is validated once, and the LAN confirm is asked once.
        if let Err(error) = validate_activation(&union) {
            let error = self.record_error(error);
            outcome.error = Some(error);
            return outcome;
        }
        if let Err(error) = self.enforce_lan_confirm(&union, confirmed) {
            outcome.error = Some(error);
            return outcome;
        }

        // One apply for the whole batch.
        let prev = self.active.clone();
        self.generation = self.generation.wrapping_add(1);
        self.active = union;
        match self.apply() {
            Ok(()) => {
                self.prune_lan_confirmed();
                outcome.applied = candidates.iter().map(|row| row.id.clone()).collect();
            }
            Err(error) => {
                self.active = prev;
                self.prune_lan_confirmed();
                let error = self.record_error(error);
                outcome.error = Some(error);
            }
        }
        outcome
    }

    /// T-05: is this row already serving on exactly this endpoint? Our own
    /// listener holds that port, so there is nothing to probe — and probing
    /// would report our own row as "another process holds it". An active row
    /// whose shard is dead is NOT serving: it does not hold its port, so a
    /// stranger there must be caught by the preflight (and named) instead of
    /// by `apply`, which would refuse the whole batch.
    fn serves_this_endpoint(&self, row: &ProxyConfig) -> bool {
        if !self.is_running(&row.id) {
            return false;
        }
        let key = normalize_bind_key(&row.bind_ip);
        self.active.iter().any(|active| {
            active.id == row.id
                && active.port == row.port
                && normalize_bind_key(&active.bind_ip) == key
        })
    }

    /// T-05: the name of an active row that is actually alive and serves
    /// `port` (under any bind). It tells "our own sidecar holds it" from "a
    /// stranger holds it" — the first is a conflict, the second is a
    /// row-local refusal. A dead shard holds nothing.
    fn own_port_holder(&self, port: u16) -> Option<&str> {
        self.active
            .iter()
            .find(|active| active.port == port && self.is_running(&active.id))
            .map(|active| active.name.as_str())
    }

    fn prune_lan_confirmed(&mut self) {
        let live: HashSet<(String, String)> = self
            .active
            .iter()
            .map(|row| (row.id.clone(), row.bind_ip.clone()))
            .collect();
        self.lan_confirmed.retain(|entry| live.contains(entry));
    }

    fn any_backend_running(&self) -> bool {
        self.backend.is_running() || self.extra_backends.iter().any(|slot| slot.is_running())
    }

    fn extra_slot_index(&self, id: &str) -> Option<usize> {
        self.active
            .iter()
            .filter(|row| is_extra_core_protocol(&row.protocol))
            .position(|row| row.id == id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_one(&mut self, config: &ProxyConfig) -> Result<(), EngineError> {
        self.start_one_inner(config, false)
    }

    pub fn start_one_confirmed(&mut self, config: &ProxyConfig) -> Result<(), EngineError> {
        self.start_one_inner(config, true)
    }

    fn start_one_inner(
        &mut self,
        config: &ProxyConfig,
        confirmed: bool,
    ) -> Result<(), EngineError> {
        let mut candidate = self.active.clone();
        if let Some(slot) = candidate.iter_mut().find(|row| row.id == config.id) {
            *slot = config.clone();
        } else {
            candidate.push(config.clone());
        }

        validate_activation(&candidate).map_err(|error| self.record_error(error))?;
        self.enforce_lan_confirm(&candidate, confirmed)?;

        let prev = self.active.clone();
        self.generation = self.generation.wrapping_add(1);
        self.active = candidate;
        match self.apply() {
            Ok(()) => {
                self.prune_lan_confirmed();
                Ok(())
            }
            Err(error) => {
                self.active = prev;
                self.prune_lan_confirmed();
                Err(error)
            }
        }
    }

    fn enforce_lan_confirm(
        &mut self,
        candidate: &[ProxyConfig],
        confirmed: bool,
    ) -> Result<(), EngineError> {
        if confirmed {
            for row in candidate {
                if requires_lan_confirm(&row.bind_ip) {
                    self.lan_confirmed
                        .insert((row.id.clone(), row.bind_ip.clone()));
                }
            }
            return Ok(());
        }
        let missing = unconfirmed_lan(candidate, &self.lan_confirmed);
        if missing.is_empty() {
            return Ok(());
        }
        let mut names: Vec<String> = missing
            .iter()
            .map(|(_, name, bind)| format!("\"{name}\" on {bind}"))
            .collect();
        names.sort();
        let error = EngineError::LanConfirmRequired {
            names: names.join(", "),
        };
        Err(self.record_error(error))
    }

    pub fn stop_one(&mut self, id: &str) -> bool {
        let (removed, error) = self.stop_one_result(id);
        if let Some(error) = error {
            self.record_error(error);
        }
        removed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_all(&mut self, configs: &[ProxyConfig]) -> Result<(), EngineError> {
        self.start_all_inner(configs, false)
    }

    pub fn start_all_confirmed(&mut self, configs: &[ProxyConfig]) -> Result<(), EngineError> {
        self.start_all_inner(configs, true)
    }

    fn start_all_inner(
        &mut self,
        configs: &[ProxyConfig],
        confirmed: bool,
    ) -> Result<(), EngineError> {
        let candidate = configs.to_vec();
        if candidate.is_empty() {
            self.active.clear();
            let result = self.apply();
            self.prune_lan_confirmed();
            return result;
        }
        validate_activation(&candidate).map_err(|error| self.record_error(error))?;
        self.enforce_lan_confirm(&candidate, confirmed)?;

        let prev = self.active.clone();
        self.generation = self.generation.wrapping_add(1);
        self.active = candidate;
        match self.apply() {
            Ok(()) => {
                self.prune_lan_confirmed();
                Ok(())
            }
            Err(error) => {
                self.active = prev;
                self.prune_lan_confirmed();
                Err(error)
            }
        }
    }

    pub fn stop_all(&mut self) {
        if let Some(error) = self.stop_all_result() {
            self.record_error(error);
        }
    }

    fn apply(&mut self) -> Result<(), EngineError> {
        if self.active.is_empty() {
            self.backend.stop();
            for slot in self.extra_backends.iter_mut() {
                slot.stop();

                slot.clear_extra_exe();
            }

            self.served = None;
            for served in self.served_extra.iter_mut() {
                *served = None;
            }

            self.clear_clash_secrets();
            self.status = EngineStatus::Stopped;
            self.last_config_json = None;
            self.crashed.clear();
            self.pending_crash = None;
            self.restart_attempts = 0;
            self.last_restart_attempt = None;
            return Ok(());
        }

        let plan = validate_activation(&self.active).map_err(|error| self.record_error(error))?;

        if let Err(error) = validate_egress_resolution(&self.active) {
            return Err(self.record_error(error));
        }

        let needs_main = !plan.main_rows.is_empty() || !plan.replacements.is_empty();
        if needs_main {
            match (self.engine_probe)() {
                Ok(path) => self.backend.pin_binary(path),
                Err(error) => {
                    return Err(self.record_error(error));
                }
            }
        }

        while self.extra_backends.len() < plan.extras.len() {
            self.extra_backends
                .push(Box::new(RealEngineBackend::extra_slot()));
            self.served_extra.push(None);
        }
        let mut extra_paths: Vec<Option<PathBuf>> = Vec::with_capacity(plan.extras.len());
        for row in &plan.extras {
            let (exe, _) = validate_extra_row(row).map_err(|error| self.record_error(error))?;
            match (self.extra_probe)(&exe) {
                Ok(path) => extra_paths.push(Some(path)),
                Err(error) => {
                    let error = missing_extra_for(error, &plan.extra_names);
                    return Err(self.record_error(error));
                }
            }
        }

        // At most one custom full-config row reaches here (validate_activation
        // refuses a second); it replaces the generated document.
        let main_gen: Option<String> = match plan.replacements.first() {
            Some(json) => Some(json.clone()),
            None if plan.main_rows.is_empty() => None,
            None => Some(
                generate_mihomo_config_with_presets(
                    &plan.main_rows,
                    &self.preset_rules,
                    &self.global_preset_id,
                )
                .map_err(|error| self.record_error(error))?
                .json,
            ),
        };

        let mut extra_gens: Vec<Option<String>> = Vec::with_capacity(plan.extras.len());
        for row in &plan.extras {
            extra_gens.push(Some(
                extra_config_json(row).map_err(|error| self.record_error(error))?,
            ));
        }

        if let Some(json) = &main_gen {
            let document: serde_json::Value =
                serde_json::from_str(json).map_err(|_| EngineError::BadCustom {
                    name: "custom full-config".to_string(),
                    field: "config".to_string(),
                    detail: "custom full config is not JSON".to_string(),
                })?;
            if let Some((key, path)) = find_system_mutation_key(&document) {
                let error = EngineError::BadCustom {
                    name: "custom full-config".to_string(),
                    field: key.clone(),
                    detail: format!(
                        "custom full config must not carry \"{key}\" at {path} (no system network mutation)"
                    ),
                };
                return Err(self.record_error(error));
            }
        }

        let mut probe_holds: Vec<std::net::TcpListener> = Vec::new();
        {
            let own: std::collections::HashSet<(String, u16)> = self
                .served
                .iter()
                .chain(self.served_extra.iter().flatten())
                .flat_map(|served| served_listen_ports(served))
                .map(|(bind, port)| (normalize_bind_key(&bind), port))
                .collect();
            let mut endpoints: Vec<(String, String, u16)> = Vec::new();
            for row in &plan.main_rows {
                endpoints.push((row.name.clone(), row.bind_ip.clone(), row.port));
            }
            for row in &plan.extras {
                endpoints.push((row.name.clone(), row.bind_ip.clone(), row.port));
            }
            for (owner, bind, port) in &plan.replacement_listens {
                endpoints.push((
                    format!("custom full-config (\"{owner}\")"),
                    bind.clone(),
                    *port,
                ));
            }
            for (name, bind, port) in &endpoints {
                if own.contains(&(normalize_bind_key(bind), *port)) {
                    continue;
                }
                match probe_bind_available(bind, *port) {
                    Ok(listener) => probe_holds.push(listener),
                    Err(_) => {
                        let error = EngineError::RowPortUnavailable {
                            bind: bind.clone(),
                            port: *port,
                            name: name.clone(),
                        };
                        return Err(self.record_error(error));
                    }
                }
            }
        }
        let check_failure = (|| -> Result<(), EngineError> {
            if let Some(json) = &main_gen {
                if let Err(detail) = self.backend.check_config(json) {
                    return Err(EngineError::CheckFailed {
                        detail: strip_ansi_codes(&detail),
                    });
                }
            }
            Ok(())
        })();
        check_failure.map_err(|error| self.record_error(error))?;

        for (slot, gen) in self.extra_backends.iter_mut().zip(extra_gens.iter()) {
            if let Some(json) = gen {
                if let Err(detail) = slot.check_config(json) {
                    let error = EngineError::CheckFailed {
                        detail: strip_ansi_codes(&detail),
                    };
                    return Err(self.record_error(error));
                }
            } else {
                continue;
            }
        }

        for (index, slot) in self.extra_backends.iter_mut().enumerate() {
            if let Some(path) = extra_paths.get(index).and_then(|path| path.as_ref()) {
                slot.set_extra_exe(path.clone());
            } else {
                slot.clear_extra_exe();
            }
        }

        drop(probe_holds);

        let prev_served = self.served.clone();
        let prev_served_extra = self.served_extra.clone();
        let extra_ids: Vec<String> = plan.extras.iter().map(|row| row.id.clone()).collect();
        let mut failures: Vec<(String, EngineError)> = Vec::new();
        match &main_gen {
            Some(json) => {
                let backend = self.backend.as_mut();
                backend.stop();
                match backend.start(json) {
                    Ok(()) => {
                        self.served = Some(json.clone());
                    }
                    Err(detail) => {
                        self.served = None;
                        failures.push((
                            shard_label(Shard::Main, &extra_ids),
                            EngineError::SpawnFailed { detail },
                        ));
                    }
                }
            }
            None => {
                let backend = self.backend.as_mut();
                backend.stop();
                self.served = None;
            }
        }

        for (index, gen) in extra_gens.iter().enumerate() {
            let label = shard_label(Shard::Extra(index), &extra_ids);
            match gen {
                Some(json) => {
                    let slot = &mut self.extra_backends[index];
                    slot.stop();
                    match slot.start(json) {
                        Ok(()) => {
                            if index < self.served_extra.len() {
                                self.served_extra[index] = Some(json.clone());
                            }
                        }
                        Err(detail) => {
                            if index < self.served_extra.len() {
                                self.served_extra[index] = None;
                            }
                            failures.push((label, EngineError::SpawnFailed { detail }));
                        }
                    }
                }
                None => {
                    if let Some(slot) = self.extra_backends.get_mut(index) {
                        slot.stop();
                    }
                    if index < self.served_extra.len() {
                        self.served_extra[index] = None;
                    }
                }
            }
        }
        for index in extra_gens.len()..self.extra_backends.len() {
            if let Some(slot) = self.extra_backends.get_mut(index) {
                slot.stop();
            }
            if index < self.served_extra.len() {
                self.served_extra[index] = None;
            }
        }
        if !failures.is_empty() {
            let mut rollback_errors: Vec<String> = Vec::new();
            let prev = prev_served.clone();
            let backend = self.backend.as_mut();
            backend.stop();
            match prev {
                Some(prev) => match backend.start(&prev) {
                    Ok(()) => self.served = Some(prev),
                    Err(error) => {
                        self.served = None;
                        rollback_errors.push(format!(
                            "rollback {} failed: {error}",
                            shard_label(Shard::Main, &extra_ids)
                        ));
                    }
                },
                None => self.served = None,
            }

            for (index, prev) in prev_served_extra.clone().into_iter().enumerate() {
                if let Some(slot) = self.extra_backends.get_mut(index) {
                    slot.stop();
                    match prev {
                        Some(prev) => match slot.start(&prev) {
                            Ok(()) => {
                                if index < self.served_extra.len() {
                                    self.served_extra[index] = Some(prev);
                                }
                            }
                            Err(error) => {
                                if index < self.served_extra.len() {
                                    self.served_extra[index] = None;
                                }
                                rollback_errors.push(format!(
                                    "rollback {} failed: {error}",
                                    shard_label(Shard::Extra(index), &extra_ids)
                                ));
                            }
                        },
                        None => {
                            if index < self.served_extra.len() {
                                self.served_extra[index] = None;
                            }
                        }
                    }
                }
            }
            let mut detail = failures
                .iter()
                .map(|(shard, error)| format!("{shard}: {error}"))
                .collect::<Vec<_>>()
                .join("; ");
            if !rollback_errors.is_empty() {
                detail = format!("{detail}; {}", rollback_errors.join("; "));
            }
            self.record_error(detail);
            let (_, first) = failures.into_iter().next().expect("failures non-empty");

            self.sync_clash_from_served();
            self.status = if self.any_backend_running() {
                EngineStatus::Running
            } else {
                EngineStatus::Stopped
            };
            return Err(first);
        }

        self.status = if self.any_backend_running() {
            EngineStatus::Running
        } else {
            EngineStatus::Stopped
        };
        self.last_config_json = self
            .served
            .clone()
            .or_else(|| extra_gens.iter().find_map(|gen| gen.clone()));

        self.sync_clash_from_served();
        self.last_error = None;
        self.reap_recovered_crashes();
        Ok(())
    }

    pub fn poll_shards(&mut self) -> Vec<(String, String)> {
        let mut crashes: Vec<(Shard, String)> = Vec::new();
        if let Some(cause) = self.backend.poll_exit() {
            crashes.push((Shard::Main, cause));
        }
        let extra_ids = self.extra_ids();
        for (index, slot) in self.extra_backends.iter_mut().enumerate() {
            if let Some(cause) = slot.poll_exit() {
                crashes.push((Shard::Extra(index), cause));
            }
        }
        let labelled: Vec<(String, String)> = crashes
            .iter()
            .map(|(shard, cause)| (shard_label(*shard, &extra_ids), cause.clone()))
            .collect();
        if labelled.is_empty() || self.active.is_empty() {
            return labelled;
        }

        for (shard, _) in &crashes {
            self.drop_crashed_served(*shard);
            self.crashed.insert(*shard);
        }
        self.totals_stale = true;
        self.clear_clash_secrets();
        self.sync_clash_from_served();
        let cause = if labelled.len() == 1 {
            labelled[0].1.clone()
        } else {
            Self::crash_detail(&labelled)
        };
        self.status = EngineStatus::Crashed {
            cause: cause.clone(),
        };
        self.record_error(format!("engine crashed ({cause})"));
        self.pending_crash = Some(Self::crash_detail(&labelled));
        labelled
    }

    /// T-30: `(shard label, pid)` per shard slot, named exactly like
    /// [`Self::poll_shards`] — "mihomo", "extra-<row id>" (or
    /// "extra-<slot>" when no row names it). `None` = that shard has no live
    /// child. The caller only ever sees pids this controller spawned; nothing
    /// here enumerates foreign processes.
    pub fn shard_processes(&self) -> Vec<(String, Option<u32>)> {
        let mut out = vec![(Shard::Main, self.backend.process_id())];
        let extra_ids = self.extra_ids();
        for (index, slot) in self.extra_backends.iter().enumerate() {
            out.push((Shard::Extra(index), slot.process_id()));
        }
        out.into_iter()
            .map(|(shard, pid)| (shard_label(shard, &extra_ids), pid))
            .collect()
    }

    pub fn crash_detail(crashes: &[(String, String)]) -> String {
        crashes
            .iter()
            .map(|(shard, cause)| format!("{shard}: {cause}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn poll(&mut self) -> Option<String> {
        self.poll_shards();
        self.pending_crash()
    }

    pub fn drain_log_lines(&mut self) -> Vec<String> {
        let mut lines = self.backend.drain_log_lines();
        for slot in self.extra_backends.iter_mut() {
            lines.extend(slot.drain_log_lines());
        }
        lines
    }

    /// The rows the engine was asked to serve. A crashed shard stays here.
    pub fn active_ids(&self) -> Vec<String> {
        self.active.iter().map(|row| row.id.clone()).collect()
    }

    /// The rows actually alive: active and served by a running shard.
    pub fn live_ids(&self) -> Vec<String> {
        self.active
            .iter()
            .filter(|row| self.is_running(&row.id))
            .map(|row| row.id.clone())
            .collect()
    }

    pub fn running_count(&self) -> usize {
        self.active.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clash_targets(&self) -> &[ClashTarget] {
        &self.clash
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_clash_targets(&mut self, targets: Vec<ClashTarget>) {
        self.clash = targets;
    }

    fn sync_clash_from_served(&mut self) {
        self.clash = self
            .served
            .as_deref()
            .and_then(|json| clash_target_from_served("mihomo", json))
            .into_iter()
            .collect();
    }

    pub fn is_running(&self, id: &str) -> bool {
        let Some(row) = self.active.iter().find(|row| row.id == id) else {
            return false;
        };

        if is_extra_core_protocol(&row.protocol) {
            return self
                .extra_slot_index(id)
                .and_then(|index| self.extra_backends.get(index))
                .is_some_and(|slot| slot.is_running());
        }
        self.backend.is_running()
    }

    pub fn status(&self) -> &EngineStatus {
        &self.status
    }

    pub fn status_text(&self) -> String {
        // K12/A5-1: the status strip owns the endpoint count in its first
        // segment; this text names the engine state only, so the center
        // segment reads `engine running · health X live · Y dead`.
        match &self.status {
            EngineStatus::Stopped => "engine stopped".to_string(),
            EngineStatus::Running => "engine running".to_string(),
            EngineStatus::Crashed { cause } => format!("engine crashed ({cause})"),
        }
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn record_error<T: ToString>(&mut self, error: T) -> T {
        self.last_error = Some(error.to_string());
        error
    }

    pub fn lan_warnings(&self) -> Vec<String> {
        self.active
            .iter()
            .filter(|row| !is_loopback_bind(&row.bind_ip))
            .map(|row| format!("\"{}\" serves on {} (LAN-visible)", row.name, row.bind_ip))
            .collect()
    }
}

/// The IpAddr-level predicate `is_loopback_bind`, the probe gate, the LAN
/// classifier and the egress guard share: IPv4-mapped loopback
/// (`::ffff:127.0.0.1`) parses to an Ipv6Addr whose std `is_loopback()` is
/// false. Stored binds KEEP that spelling (the editor only canonicalizes the
/// address bytes, and Rust's v6 Display preserves the mapped form), so every
/// check must use this predicate or the same bind reads as loopback in one
/// path and LAN-exposed in another.
pub(crate) fn is_loopback_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

pub fn lan_exposure_warning(name: &str, bind: &str) -> Option<String> {
    if is_loopback_bind(bind) {
        None
    } else {
        Some(format!(
            "\"{name}\" binds {bind}: LAN-visible; anyone on the network can use this proxy"
        ))
    }
}

pub const LAN_CONFIRM_TITLE: &str = "Expose proxy on the local network?";

pub fn requires_lan_confirm(bind: &str) -> bool {
    !is_loopback_bind(bind)
}

pub fn lan_confirm_text(name: &str, bind: &str) -> String {
    format!(
        "\"{name}\" will listen on {bind}, reachable by anyone on the local network. Start it anyway?"
    )
}

pub fn lan_confirm_description(entries: &[(String, String)]) -> String {
    let mut lines: Vec<String> = entries
        .iter()
        .map(|(name, bind)| format!("\"{name}\" on {bind}"))
        .collect();
    lines.sort();
    format!(
        "These endpoints will be LAN-visible (anyone on the local network can use them): {}. Start them anyway?",
        lines.join(", ")
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn assert_no_system_mutation(config_json: &str) -> Result<(), String> {
    let document: serde_json::Value = serde_json::from_str(config_json)
        .map_err(|_| "generated config is not JSON".to_string())?;
    if let Some((key, path)) = find_system_mutation_key(&document) {
        return Err(format!("forbidden key \"{key}\" at {path}"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(test, feature = "test-support"))]
pub struct SessionFingerprint {
    pub binds: Vec<String>,
    pub config_hash: u64,
}

#[cfg(any(test, feature = "test-support"))]
fn fnv1a_64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// The bind set plus a config-content hash the runtime group compares across
/// frames: a change means the engine's serving shape moved. No secrets — the
/// binds are the row endpoints the UI already shows.
#[cfg(any(test, feature = "test-support"))]
impl EngineController {
    pub fn session_fingerprint(&self) -> SessionFingerprint {
        let mut binds: Vec<String> = self
            .active
            .iter()
            .map(|row| format!("{}:{}", row.bind_ip.to_ascii_lowercase(), row.port))
            .collect();
        binds.sort();
        SessionFingerprint {
            binds,
            config_hash: fnv1a_64(self.last_config_json.as_deref().unwrap_or("")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::Secret;
    use serde_json::json;

    /// The mihomo generation entry point the tests call: no presets, no rule
    /// sets, the whole active set in one document.
    fn generate(configs: &[ProxyConfig]) -> Result<GeneratedConfig, EngineError> {
        generate_mihomo_config(configs)
    }

    fn fixture(
        id: &str,
        name: &str,
        protocol: &str,
        params: serde_json::Value,
        bind: &str,
        port: u16,
    ) -> ProxyConfig {
        ProxyConfig {
            id: id.to_string(),
            name: name.to_string(),
            protocol: protocol.to_string(),
            params: Secret::new(params.to_string()),
            group: "default".to_string(),
            enabled: true,
            bind_ip: bind.to_string(),
            port,
            subscription_id: None,
            identity_key: None,
            preset_id: None,
        }
    }

    fn ss_params(password: &str) -> serde_json::Value {
        json!({"type": "shadowsocks", "server": "203.0.113.7", "server_port": 8388,
               "method": "aes-128-gcm", "password": password})
    }

    fn vless_params() -> serde_json::Value {
        json!({"type": "vless", "server": "198.51.100.9", "server_port": 443,
               "uuid": "11111111-2222-4333-8444-555555555555", "encryption": "none",
               "security": "tls", "sni": "198.51.100.9", "network": "tcp"})
    }

    /// Throwaway WireGuard keys: 32 bytes each, base64. mihomo decodes
    /// `private-key`/`public-key` strictly, so the opt-in `mihomo -t` test
    /// needs the real shape, not a placeholder string.
    const WG_TEST_PRIVATE_KEY: &str = "AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=";
    const WG_TEST_PUBLIC_KEY: &str = "ISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0+P0A=";

    fn wg_params() -> serde_json::Value {
        json!({"type": "wireguard", "server": "192.0.2.44", "server_port": 51820,
               "private_key": WG_TEST_PRIVATE_KEY, "public_key": WG_TEST_PUBLIC_KEY,
               "address": "172.16.0.2/32"})
    }

    const T08_UUID: &str = "11111111-2222-4333-8444-555555555555";

    fn three_standard() -> Vec<ProxyConfig> {
        vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10801,
            ),
            fixture("2", "Beta", "vless", vless_params(), "127.0.0.1", 10802),
            fixture("3", "Gamma", "wireguard", wg_params(), "127.0.0.1", 10803),
        ]
    }

    fn t29_vless_row(id: &str, name: &str, port: u16, params: serde_json::Value) -> ProxyConfig {
        fixture(id, name, "vless", params, "127.0.0.1", port)
    }

    #[test]
    fn ticket36_served_listen_ports() {
        let doc = serde_json::json!({
            "inbounds": [
                {"type": "mixed", "tag": "in-1", "listen": "127.0.0.1", "listen_port": 10801},
                {"type": "mixed", "tag": "in-2", "listen": "0.0.0.0", "listen_port": 10802},
                {"type": "mixed", "tag": "no-port"},
            ],
        });
        assert_eq!(
            served_listen_ports(&doc.to_string()),
            vec![
                ("127.0.0.1".to_string(), 10801),
                ("0.0.0.0".to_string(), 10802),
            ]
        );
        assert!(
            served_listen_ports("not json").is_empty(),
            "garbage fails open"
        );
    }

    #[test]
    fn ticket36_missing_or_blank_listen_defaults_to_wildcard() {
        let doc = serde_json::json!({
            "inbounds": [
                {"type": "mixed", "tag": "in-1", "listen_port": 10901},
                {"type": "mixed", "tag": "in-2", "listen": "", "listen_port": 10902},
                {"type": "mixed", "tag": "in-3", "listen": "   ", "listen_port": 10903},
                {"type": "mixed", "tag": "in-4", "listen": "127.0.0.1", "listen_port": 10904},
                {"type": "mixed", "tag": "no-port"},
            ],
        });
        assert_eq!(
            custom_config_listens(&doc),
            vec![
                ("0.0.0.0".to_string(), 10901),
                ("0.0.0.0".to_string(), 10902),
                ("0.0.0.0".to_string(), 10903),
                ("127.0.0.1".to_string(), 10904),
            ]
        );
    }

    #[test]
    fn ticket36_wildcard_custom_listen_still_conflicts_same_bind() {
        // Two full-config rows cannot coexist at all now (one engine, one
        // replacement); the refusal fires before the port check.
        let row = fixture(
            "7",
            "CustomA",
            "custom-config",
            json!({
                "core": "stock",
                "config": {
                    "outbounds": [{"type": "direct", "tag": "direct"}],
                    "inbounds": [{"type": "mixed", "tag": "in-x", "listen_port": 10991}],
                }
            }),
            "127.0.0.1",
            10801,
        );
        let second = fixture(
            "8",
            "CustomB",
            "custom-config",
            json!({
                "core": "fork",
                "config": {
                    "outbounds": [{"type": "direct", "tag": "direct"}],
                    "inbounds": [{"type": "mixed", "tag": "in-y", "listen_port": 10991}],
                }
            }),
            "127.0.0.1",
            10802,
        );
        let rows = vec![row, second];
        let error = validate_activation(&rows).expect_err("two full-config rows refused");
        assert!(
            error
                .to_string()
                .contains("only one custom full-config per engine"),
            "got {error}"
        );
    }

    #[test]
    fn check_failure_blocks_start() {
        let (mut controller, handle) = EngineController::fake();
        handle.fail_check("boom: bad field");
        let error = controller
            .start_all(&three_standard())
            .expect_err("check failure blocks start");
        assert!(matches!(error, EngineError::CheckFailed { .. }));
        assert!(!handle.is_running());
        assert!(controller.last_error().is_some());
    }

    /// Real preset application contract: per-config presets override the global
    /// default, `ProxyAll` keeps pure listener-pinned passthrough, `BypassLan`
    /// routes local ranges/domains direct with a terminal proxy fallback, and
    /// chain rows refuse any preset that would emit `DIRECT`.
    #[test]
    fn attached_presets_apply_rules_and_global_default_applies_to_unattached_rows() {
        let (mut controller, handle) = EngineController::fake();
        let custom_rules = vec![
            json!({"action": "route", "domain_suffix": ["openai.com"]}),
            json!({"action": "reject", "domain_suffix": ["ads.example"]}),
        ];
        controller.set_preset_rules(HashMap::from([("p1".to_string(), custom_rules)]));

        // Default global preset on EngineController is BypassLan.
        assert_eq!(
            controller.global_preset_id(),
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID
        );
        let rows = three_standard();
        controller.start_all(&rows).expect("starts with BypassLan");
        let doc: serde_json::Value =
            serde_json::from_str(&handle.last_config().expect("config sent to backend"))
                .expect("json");
        let listeners = doc["listeners"].as_array().expect("listeners");
        assert_eq!(listeners.len(), 3);
        for listener in listeners {
            assert!(
                listener.get("proxy").is_none(),
                "routed listener omits proxy pin: {listener}"
            );
        }
        let rules: Vec<&str> = doc["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        assert!(
            rules
                .iter()
                .any(|rule| rule.starts_with("AND,((IN-PORT,10801),(OR,((")
                    && rule.contains("IP-CIDR,127.0.0.0/8,no-resolve")
                    && rule.ends_with(")),DIRECT")),
            "BypassLan emits loopback direct rule: {rules:?}"
        );
        assert_eq!(
            rules.last().copied(),
            Some("MATCH,REJECT"),
            "document backstop always stays MATCH,REJECT"
        );

        // Per-config override: row 1 uses custom preset p1, row 2 opts out to ProxyAll.
        let mut custom_row = rows[0].clone();
        custom_row.preset_id = Some("p1".to_string());
        let mut opt_out_row = rows[1].clone();
        opt_out_row.preset_id = Some(crate::preset::GLOBAL_PRESET_PROXY_ALL_ID.to_string());
        controller
            .start_all(&[custom_row, opt_out_row])
            .expect("starts with per-config overrides");
        let doc: serde_json::Value =
            serde_json::from_str(&handle.last_config().expect("config")).expect("json");
        let listeners = doc["listeners"].as_array().expect("listeners");
        assert!(
            listeners[0].get("proxy").is_none(),
            "custom preset listener routes via rules"
        );
        assert_eq!(
            listeners[1]["proxy"],
            json!("out-2"),
            "ProxyAll listener stays pinned directly to its proxy"
        );
        let rules: Vec<&str> = doc["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        assert_eq!(
            rules,
            vec![
                "AND,((IN-PORT,10801),(DOMAIN-SUFFIX,openai.com)),out-1",
                "AND,((IN-PORT,10801),(DOMAIN-SUFFIX,ads.example)),REJECT",
                "IN-PORT,10801,out-1",
                "MATCH,REJECT",
            ]
        );

        // Missing preset id fails loud instead of silently falling through.
        let mut missing_row = rows[0].clone();
        missing_row.preset_id = Some("does-not-exist".to_string());
        let err = build_mihomo_config_with_presets(
            &[missing_row],
            &HashMap::new(),
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID,
        )
        .expect_err("missing preset refuses");
        assert!(matches!(err, EngineError::BadPreset { .. }), "got {err}");
        assert!(err.to_string().contains("does-not-exist"), "got {err}");

        // Global default set to ProxyAll keeps pure passthrough.
        controller.set_global_preset(
            crate::preset::GLOBAL_PRESET_PROXY_ALL_ID.to_string(),
            Vec::new(),
        );
        controller
            .start_all(std::slice::from_ref(&rows[0]))
            .expect("starts under global ProxyAll");
        let doc: serde_json::Value =
            serde_json::from_str(&handle.last_config().expect("config")).expect("json");
        assert_eq!(doc["listeners"][0]["proxy"], json!("out-1"));
        assert_eq!(doc["rules"], json!(["MATCH,REJECT"]));

        // Chain row under global BypassLan refuses loudly (would bypass downstream hops).
        let first = fixture(
            "1",
            "First",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            21050,
        );
        let second = fixture("2", "Second", "vless", vless_params(), "127.0.0.1", 21051);
        let mut chain = fixture(
            "c1",
            "Chain",
            "chain",
            json!({"nodes": ["1", "2"]}),
            "127.0.0.1",
            21052,
        );
        controller.set_global_preset(
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID.to_string(),
            crate::preset::DefaultPreset::BypassLan.rules(),
        );
        let err = controller
            .start_all(&[first.clone(), second.clone(), chain.clone()])
            .expect_err("chain with BypassLan refuses loudly");
        assert!(matches!(err, EngineError::BadPreset { .. }), "got {err}");
        assert!(err.to_string().contains("Chain"), "names chain: {err}");
        assert!(
            err.to_string().contains("DIRECT"),
            "explains DIRECT bypass: {err}"
        );

        // Explicit ProxyAll on the chain opts out cleanly.
        chain.preset_id = Some(crate::preset::GLOBAL_PRESET_PROXY_ALL_ID.to_string());
        controller
            .start_all(&[first.clone(), second.clone(), chain.clone()])
            .expect("chain with ProxyAll starts cleanly");

        // Non-direct custom preset on a chain compiles rules targeting hop-0 + REJECT.
        chain.preset_id = Some("p1".to_string());
        controller
            .start_all(&[first, second, chain])
            .expect("chain with route+reject preset starts cleanly");
        let doc: serde_json::Value =
            serde_json::from_str(&handle.last_config().expect("config")).expect("json");
        assert_eq!(
            doc["rules"],
            json!([
                "AND,((IN-PORT,21050),(OR,((DOMAIN,local),(DOMAIN,localhost),(DOMAIN,lan),(DOMAIN,home.arpa),(DOMAIN-SUFFIX,local),(DOMAIN-SUFFIX,localhost),(DOMAIN-SUFFIX,lan),(DOMAIN-SUFFIX,home.arpa)))),DIRECT",
                "AND,((IN-PORT,21050),(OR,((IP-CIDR,127.0.0.0/8,no-resolve),(IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,172.16.0.0/12,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve),(IP-CIDR,100.64.0.0/10,no-resolve),(IP-CIDR,169.254.0.0/16,no-resolve)))),DIRECT",
                "AND,((IN-PORT,21050),(OR,((IP-CIDR,::1/128,no-resolve),(IP-CIDR,fc00::/7,no-resolve),(IP-CIDR,fe80::/10,no-resolve)))),DIRECT",
                "IN-PORT,21050,out-1",
                "AND,((IN-PORT,21051),(OR,((DOMAIN,local),(DOMAIN,localhost),(DOMAIN,lan),(DOMAIN,home.arpa),(DOMAIN-SUFFIX,local),(DOMAIN-SUFFIX,localhost),(DOMAIN-SUFFIX,lan),(DOMAIN-SUFFIX,home.arpa)))),DIRECT",
                "AND,((IN-PORT,21051),(OR,((IP-CIDR,127.0.0.0/8,no-resolve),(IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,172.16.0.0/12,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve),(IP-CIDR,100.64.0.0/10,no-resolve),(IP-CIDR,169.254.0.0/16,no-resolve)))),DIRECT",
                "AND,((IN-PORT,21051),(OR,((IP-CIDR,::1/128,no-resolve),(IP-CIDR,fc00::/7,no-resolve),(IP-CIDR,fe80::/10,no-resolve)))),DIRECT",
                "IN-PORT,21051,out-2",
                "AND,((IN-PORT,21052),(DOMAIN-SUFFIX,openai.com)),out-c1-hop-0",
                "AND,((IN-PORT,21052),(DOMAIN-SUFFIX,ads.example)),REJECT",
                "IN-PORT,21052,out-c1-hop-0",
                "MATCH,REJECT",
            ])
        );
    }

    #[test]
    fn crash_poll_records_named_cause() {
        let (mut controller, handle) = EngineController::fake();
        controller.start_all(&three_standard()).expect("starts");
        handle.inject_crash("signal: segmentation fault");
        assert_eq!(
            controller.poll().as_deref(),
            Some("mihomo: signal: segmentation fault")
        );
        assert!(matches!(controller.status(), EngineStatus::Crashed { .. }));
        assert!(controller.status_text().contains("segmentation fault"));
        assert_eq!(
            controller.poll().as_deref(),
            Some("mihomo: signal: segmentation fault"),
            "cause stays pending until handled"
        );
        controller.clear_pending_crash();
        assert!(controller.poll().is_none(), "cleared after handling");
    }

    #[test]
    fn log_pipe_buffer_stays_bounded() {
        let buffer = Arc::new(Mutex::new((0u64, VecDeque::new())));
        for index in 0..(LOG_PIPE_BUFFER + 50) {
            push_pipe_line(&buffer, 0, format!("line {index}"));
        }
        let slot = buffer.lock().expect("lock works");
        assert_eq!(
            slot.1.len(),
            LOG_PIPE_BUFFER,
            "capped, got {}",
            slot.1.len()
        );
        assert!(
            slot.1.front().is_some_and(|line| line == "line 50"),
            "oldest dropped first"
        );
    }

    #[test]
    fn log_pipe_stale_generation_dropped() {
        let buffer = Arc::new(Mutex::new((1u64, VecDeque::new())));
        push_pipe_line(&buffer, 0, "stale line".to_string());
        push_pipe_line(&buffer, 1, "fresh line".to_string());
        let slot = buffer.lock().expect("lock works");
        let lines: Vec<&String> = slot.1.iter().collect();
        assert_eq!(lines, vec!["fresh line"], "stale dropped, got {lines:?}");
    }

    #[test]
    fn log_pipe_poison_recovers_with_notice() {
        let buffer = Arc::new(Mutex::new((0u64, VecDeque::new())));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = buffer.lock().expect("first lock works");
            panic!("poison the log lock");
        }));
        push_pipe_line(&buffer, 0, "after poison".to_string());
        let slot = buffer.lock().unwrap_or_else(|poison| poison.into_inner());
        let lines: Vec<&String> = slot.1.iter().collect();
        assert!(
            lines.iter().any(|line| line.as_str() == LOG_POISON_NOTICE),
            "notice surfaced, got {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.as_str() == "after poison"),
            "reader keeps serving, got {lines:?}"
        );
    }

    #[test]
    fn log_pipe_poison_respects_reader_generation() {
        let buffer = Arc::new(Mutex::new((1u64, VecDeque::new())));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = buffer.lock().expect("first lock works");
            panic!("poison the log lock");
        }));
        push_pipe_line(&buffer, 0, "stale reader line".to_string());
        push_pipe_line(&buffer, 1, "fresh reader line".to_string());
        let slot = buffer.lock().unwrap_or_else(|poison| poison.into_inner());
        let lines: Vec<&String> = slot.1.iter().collect();
        assert!(
            !lines.iter().any(|line| line.contains("stale reader line")),
            "stale reader must not inject through the poison path, got {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("fresh reader line")),
            "fresh reader still appends, got {lines:?}"
        );
    }

    #[test]
    fn missing_binary_error_lists_searched_dirs() {
        let error = resolve_engine_binary_in(Some(Path::new("/nonexistent-manyproxy-dir")), "")
            .expect_err("no binary anywhere");
        let text = error.to_string();
        assert!(text.contains("mihomo"), "names the engine binary: {text}");
        assert!(
            !text.contains("sing-box"),
            "the retired engine's name is gone: {text}"
        );
        assert!(
            text.contains("/nonexistent-manyproxy-dir"),
            "names searched dir: {text}"
        );
        assert!(!text.contains("password"), "no secrets: {text}");
    }

    #[test]
    fn lan_warning_only_for_non_loopback() {
        assert!(is_loopback_bind("127.0.0.1"));
        assert!(is_loopback_bind("::1"));
        assert!(is_loopback_bind("localhost"));
        assert!(is_loopback_bind("LocalHost"));
        // Stored binds keep the mapped spelling, so normalize_bind_key,
        // this classifier, the probe gate and the egress guard must all
        // agree or the same bind is loopback in one path and LAN-exposed
        // in another.
        assert!(is_loopback_bind("::ffff:127.0.0.1"), "mapped loopback");
        assert!(
            is_loopback_bind("::FFFF:7f00:1"),
            "mapped alternate spelling"
        );
        assert!(
            !is_loopback_bind("::ffff:10.0.0.1"),
            "mapped LAN is not loopback"
        );
        assert!(!is_loopback_bind("2001:db8::1"));
        assert!(!requires_lan_confirm("::ffff:127.0.0.1"));
        assert!(lan_exposure_warning("A", "::ffff:127.0.0.1").is_none());
        // The collision key and the classifier must agree: an alternate
        // mapped spelling is the same loopback bind as 127.0.0.1.
        assert_eq!(normalize_bind_key("::FFFF:7f00:1"), "loopback");
        assert_eq!(
            normalize_bind_key("::ffff:127.0.0.1"),
            normalize_bind_key("127.0.0.1")
        );
        // Other 127/8 addresses are distinct sockets: a shared key would
        // invent a port collision and probe the wrong address.
        assert_ne!(normalize_bind_key("127.0.0.2"), "loopback");
        assert_eq!(
            normalize_bind_key("::ffff:127.0.0.2"),
            normalize_bind_key("127.0.0.2"),
            "mapped and plain spellings of one socket share a key"
        );
        assert_eq!(normalize_bind_key("localhost."), "loopback");
        assert!(!is_loopback_bind("0.0.0.0"));
        assert!(!requires_lan_confirm("localhost"));
        assert!(!requires_lan_confirm("127.0.0.1"));
        assert!(requires_lan_confirm("0.0.0.0"));
        assert!(lan_exposure_warning("A", "127.0.0.1").is_none());
        let warning = lan_exposure_warning("B", "0.0.0.0").expect("LAN warns");
        assert!(warning.contains("\"B\""), "names config: {warning}");

        let (mut controller, _) = EngineController::fake();
        let mut rows = three_standard();
        rows[0].bind_ip = "0.0.0.0".to_string();

        let error = controller
            .start_all(&rows)
            .expect_err("unconfirmed LAN bind fails");
        assert!(
            matches!(error, EngineError::LanConfirmRequired { .. }),
            "typed gate, got {error}"
        );
        assert!(error.to_string().contains("\"Alpha\""), "got {error}");
        controller
            .start_all_confirmed(&rows)
            .expect("custom bind starts");
        let warnings = controller.lan_warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("\"Alpha\""));
    }

    #[test]
    fn lan_confirm_gate_blocks_non_loopback_only() {
        assert!(!requires_lan_confirm("127.0.0.1"));
        assert!(!requires_lan_confirm("::1"));
        assert!(!requires_lan_confirm(" 127.0.0.2 "));
        assert!(requires_lan_confirm("0.0.0.0"));
        assert!(requires_lan_confirm("::"));
        assert!(requires_lan_confirm("192.168.1.20"));
        assert!(requires_lan_confirm("not-an-ip"), "garbage fails closed");
        assert!(requires_lan_confirm(""), "blank fails closed");
    }

    #[test]
    fn lan_confirm_text_names_config_without_secrets() {
        let single = lan_confirm_text("Home", "0.0.0.0");
        assert!(single.contains("\"Home\""), "names config: {single}");
        assert!(single.contains("0.0.0.0"), "names bind: {single}");
        for canary in ["hunter2", "LOCAL-PRIVATE", "SECRET-UUID"] {
            assert!(!single.contains(canary), "no secrets: {single}");
        }
        let multi = lan_confirm_description(&[
            ("Beta".to_string(), "192.168.1.20".to_string()),
            ("Alpha".to_string(), "0.0.0.0".to_string()),
        ]);
        assert!(
            multi.contains("\"Alpha\" on 0.0.0.0"),
            "names pair: {multi}"
        );
        assert!(
            multi.contains("\"Beta\" on 192.168.1.20"),
            "names pair: {multi}"
        );
        for canary in ["hunter2", "LOCAL-PRIVATE", "SECRET-UUID"] {
            assert!(!multi.contains(canary), "no secrets: {multi}");
        }
    }

    #[test]
    fn binary_resolution_never_elevates_or_downloads() {
        let error = resolve_engine_binary_in(None, "").expect_err("empty search roots fail");
        assert!(
            matches!(error, EngineError::MissingBinary { .. }),
            "typed failure, got {error}"
        );
        let text = error.to_string();
        assert!(
            text.contains(&engine_binary_file_name()),
            "names expected file, got {text}"
        );
        assert!(
            text.contains("no app directory"),
            "names searched dir, got {text}"
        );
    }

    fn chain_fixture(id: &str, name: &str, nodes: serde_json::Value, port: u16) -> ProxyConfig {
        fixture(
            id,
            name,
            "chain",
            json!({"nodes": nodes}),
            "127.0.0.1",
            port,
        )
    }

    #[test]
    fn bug13_xray_garbage_server_port_fails_validation() {
        let row = fixture(
            "1",
            "XrayBad",
            "xray",
            json!({"server": "198.51.100.9", "server_port": "not-a-port", "uuid": T08_UUID}),
            "127.0.0.1",
            10802,
        );
        let error = validate_activation(std::slice::from_ref(&row))
            .expect_err("garbage string port must fail before generation");
        let text = error.to_string();
        assert!(
            matches!(
                error,
                EngineError::BadParams {
                    field: "server_port",
                    ..
                }
            ),
            "typed, got {text}"
        );
        assert!(text.contains("server_port"), "names the field: {text}");
        assert!(text.contains("XrayBad"), "names the row: {text}");
    }

    #[test]
    fn bug08_custom_full_config_rejects_same_core_siblings() {
        // One engine, one replacement: a second full-config row is refused
        // whatever its legacy `core` names, and so is a full-config row that
        // would shadow an ordinary row.
        let stock = fixture(
            "1",
            "Alpha",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            10801,
        );
        let custom_stock = fixture(
            "7",
            "CustomStock",
            "custom-config",
            json!({"core": "stock",
                   "config": {"outbounds": [{"type": "direct", "tag": "direct"}]}}),
            "127.0.0.1",
            10807,
        );
        let error = validate_activation(&[stock.clone(), custom_stock.clone()])
            .expect_err("a replacement shadowing a sibling row fails");
        let text = error.to_string();
        assert!(
            matches!(error, EngineError::BadCustom { .. }),
            "typed: {text}"
        );
        assert!(
            text.contains("also claims 1 row(s)"),
            "counts the siblings: {text}"
        );
        assert!(
            text.contains("stop or move"),
            "tells the user what to do: {text}"
        );

        let plan = validate_activation(std::slice::from_ref(&custom_stock))
            .expect("a sibling-free replacement still plans");
        assert_eq!(plan.replacements.len(), 1);

        let custom_fork = fixture(
            "8",
            "CustomFork",
            "custom-config",
            json!({"core": "fork",
                   "config": {"outbounds": [{"type": "direct", "tag": "direct"}]}}),
            "127.0.0.1",
            10808,
        );
        let error = validate_activation(&[custom_stock.clone(), custom_fork])
            .expect_err("a second full-config row is refused");
        assert!(
            error.to_string().contains("only one custom full-config"),
            "got {error}"
        );
    }

    #[test]
    fn chain_shape_errors_name_nodes() {
        let lookup = |_: &str| None;
        for params in [
            json!({}),
            json!({"nodes": []}),
            json!({"nodes": ["missing-id"]}),
            json!({"nodes": [{"server": "x"}]}),
            json!({"nodes": [{"type": "chain", "nodes": []}]}),
        ] {
            let map = params.as_object().expect("object").clone();
            let error = validate_chain_nodes("Shapy", &map, &lookup).expect_err("shape fails");
            let text = error.to_string();
            assert!(text.contains("\"nodes\""), "names field: {text}");
            assert!(
                !text.contains("missing-id") || text.contains("unknown id"),
                "{text}"
            );
        }
    }

    fn t63_hop(kind: ChainHopKind, label: &str) -> ChainHop {
        ChainHop {
            kind,
            ref_id: None,
            node: None,
            label: label.to_string(),
        }
    }

    #[test]
    fn t63_rejects_consecutive_extra_core_hops() {
        let extra_first = t63_hop(ChainHopKind::Extra, "node 1");
        let std_mid = t63_hop(ChainHopKind::Standard, "node 2");
        let extra_last = t63_hop(ChainHopKind::Extra, "node 3");
        let shapes: Vec<(&str, Vec<ChainHop>)> = vec![
            (
                "AdjacentExtras",
                vec![extra_first.clone(), extra_last.clone()],
            ),
            ("SpreadExtras", vec![extra_first, std_mid, extra_last]),
        ];
        for (name, hops) in &shapes {
            let chains = [(*name, hops.as_slice())];
            let error = validate_chain_transition_order(&chains)
                .expect_err("a second extra-core hop fails");
            assert!(matches!(error, EngineError::ChainViolation { .. }));
            let text = error.to_string();
            assert!(text.contains(CHAIN_EGRESS_RULE), "family wrap: {text}");
            assert!(text.contains(name), "names chain: {text}");
            assert!(
                text.contains("at most one extracore hop per chain"),
                "family rule: {text}"
            );
            assert!(text.contains("node 1"), "names first hop: {text}");
            assert!(text.contains("node 3"), "names last hop: {text}");
        }
    }

    #[test]
    fn t63_rejects_selector_slot() {
        let autoselector = ChainHop {
            kind: ChainHopKind::Standard,
            ref_id: None,
            node: Some(
                json!({"type": "autoselector"})
                    .as_object()
                    .expect("object")
                    .clone(),
            ),
            label: "node 2".to_string(),
        };
        let slots = [t63_hop(ChainHopKind::Standard, "node 1"), autoselector];
        let chains = [("AutoSelect", slots.as_slice())];
        let error = validate_chain_transition_order(&chains).expect_err("autoselector slot fails");
        assert!(matches!(error, EngineError::ChainViolation { .. }));
        let text = error.to_string();
        assert!(text.contains(CHAIN_EGRESS_RULE), "family wrap: {text}");
        assert!(text.contains("AutoSelect"), "names chain: {text}");
        assert!(
            text.contains("chain hops cannot take an autoselector")
                && text.contains("pick a concrete row"),
            "family text: {text}"
        );
        assert!(text.contains("node 2"), "names slot: {text}");

        let rows = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10801,
            ),
            chain_fixture("8", "AutoChain", json!([{"type": "autoselector"}]), 10808),
        ];
        let error = validate_activation(&rows).expect_err("apply path rejects the slot");
        assert!(matches!(error, EngineError::ChainViolation { .. }));
        let text = error.to_string();
        assert!(
            text.contains("chain hops cannot take an autoselector"),
            "family error through the apply path: {text}"
        );
    }

    #[test]
    fn bug22_check_spawn_failure_removes_temp_config() {
        let bogus = std::env::temp_dir().join(format!(
            "manyproxy-bug22-bogus-{}-{}.exe",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&bogus, "not a real executable").expect("bogus binary written");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut perms = std::fs::metadata(&bogus).expect("meta").permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&bogus, perms);
        }

        let mut real = MihomoBackend::new();
        real.pin_binary(bogus.clone());
        let path = real.config_path.clone();
        assert!(
            real.check_config("{\"password\": \"hunter2\"}").is_err(),
            "spawning a bogus binary fails"
        );
        assert!(
            !path.exists(),
            "failed check left no secret-bearing temp config: {}",
            path.display()
        );

        let _ = std::fs::remove_file(&bogus);
    }

    #[test]
    fn t23_lan_enforcement_without_ui_gate() {
        let lan = fixture(
            "9",
            "LanRow",
            "shadowsocks",
            ss_params("pass1"),
            "0.0.0.0",
            10809,
        );
        let (mut controller, stock) = EngineController::fake();
        let error = controller
            .start_one(&lan)
            .expect_err("unconfirmed LAN start fails");
        assert!(
            matches!(error, EngineError::LanConfirmRequired { .. }),
            "typed gate, got {error}"
        );
        let text = error.to_string();
        assert!(text.contains("\"LanRow\""), "names row: {text}");
        assert!(text.contains("0.0.0.0"), "names bind: {text}");
        assert!(!stock.is_running(), "nothing started");
        assert_eq!(controller.running_count(), 0);

        controller
            .start_one_confirmed(&lan)
            .expect("confirmed LAN start works");
        assert!(stock.is_running());
        assert_eq!(controller.running_count(), 1);

        let mut moved = lan.clone();
        moved.bind_ip = "10.0.0.5".to_string();
        let error = controller
            .start_one(&moved)
            .expect_err("moved bind re-requires confirm");
        assert!(matches!(error, EngineError::LanConfirmRequired { .. }));

        let loopback = fixture(
            "1",
            "Alpha",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            10801,
        );
        controller.start_one(&loopback).expect("loopback starts");
    }

    #[test]
    fn t23_port_probe_and_alias_conflict() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
        let port = held.local_addr().expect("addr").port();
        let squatter = fixture(
            "9",
            "Squatter",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            port,
        );
        let (mut controller, stock) = EngineController::fake();
        let error = controller
            .start_all(std::slice::from_ref(&squatter))
            .expect_err("held port fails");
        assert!(
            matches!(error, EngineError::RowPortUnavailable { .. }),
            "typed, got {error}"
        );
        let text = error.to_string();
        assert!(text.contains(&port.to_string()), "names port: {text}");
        assert!(text.contains("\"Squatter\""), "names row: {text}");
        assert!(!stock.is_running(), "nothing stopped, nothing started");
        drop(held);

        let alias_rows = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10831,
            ),
            fixture("2", "Beta", "vless", vless_params(), "localhost", 10831),
        ];
        let error = validate_activation(&alias_rows).expect_err("alias conflict");
        let text = error.to_string();
        assert!(matches!(error, EngineError::PortConflict { .. }));
        assert!(
            text.contains("\"Alpha\"") && text.contains("\"Beta\""),
            "{text}"
        );
    }

    #[test]
    fn t23_duplicate_id_names_id() {
        let rows = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10801,
            ),
            fixture(
                "1",
                "Clone",
                "shadowsocks",
                ss_params("pass2"),
                "127.0.0.1",
                10802,
            ),
        ];
        let error = validate_activation(&rows).expect_err("dup id fails");
        let text = error.to_string();
        assert!(text.contains("\"1\""), "names the id: {text}");
    }

    #[test]
    fn t23_extra_exe_cleared_when_slot_empties() {
        let mut real = RealEngineBackend::extra_slot();
        real.set_extra_exe(PathBuf::from("user-core.exe"));
        assert!(real.extra_exe.is_some());
        real.clear_extra_exe();
        assert!(real.extra_exe.is_none(), "slot forgotten");
    }

    #[test]
    fn t23_config_paths_unique_per_instance() {
        let backends = [
            RealEngineBackend::extra_slot(),
            RealEngineBackend::extra_slot(),
            RealEngineBackend::extra_slot(),
        ];
        let mut seen = HashSet::new();
        for backend in &backends {
            let path = &backend.config_path;
            assert!(seen.insert(path.clone()), "shared path: {}", path.display());
            let name = path.file_name().expect("file name").to_string_lossy();
            assert!(
                name.contains(&std::process::id().to_string()),
                "pid suffix: {name}"
            );
        }
    }

    #[test]
    fn t23_drop_removes_secret_file() {
        let path = {
            let real = RealEngineBackend::extra_slot();
            let path = real.config_path.clone();
            real.write_config("{\"password\": \"hunter2\"}")
                .expect("restricted write works");
            assert!(path.exists());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(&path)
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "owner-only, got {mode:o}");
            }
            path
        };
        assert!(!path.exists(), "drop cleaned: {}", path.display());
    }

    #[test]
    fn t29_vless_encryption_nonstring_is_typed_error() {
        let row = t29_vless_row(
            "t29z",
            "VlessBad",
            19926,
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID, "encryption": 42}),
        );
        let error = generate(std::slice::from_ref(&row)).expect_err("typed");
        assert!(
            matches!(error, EngineError::BadCustom { .. }),
            "typed, got {error}"
        );
        let text = error.to_string();
        assert!(text.contains("\"encryption\""), "names the field: {text}");
        assert!(text.contains("vless"), "names the protocol: {text}");
    }

    fn t29_ansi(detail: &str) -> String {
        detail.replace("[ESC]", &char::from(27u8).to_string())
    }

    #[test]
    fn t29_strip_ansi_codes_drops_csi_keeps_text() {
        assert_eq!(strip_ansi_codes("plain"), "plain");
        assert_eq!(
            strip_ansi_codes(&t29_ansi("[ESC][31mFATAL[ESC][0m")),
            "FATAL"
        );
        assert_eq!(
            strip_ansi_codes(&t29_ansi("[ESC][31;1mboom[ESC][0m")),
            "boom"
        );
        assert_eq!(
            strip_ansi_codes(&t29_ansi("a[ESC]b")),
            "a",
            "non-CSI escape eats one char"
        );
        assert_eq!(
            strip_ansi_codes(&t29_ansi("trailing[ESC]")),
            "trailing",
            "bare tail dropped"
        );
    }

    #[test]
    fn t29_check_failed_strips_ansi_escape_codes() {
        let error = EngineError::CheckFailed {
            detail: t29_ansi("[ESC][31mFATAL[ESC][0m decode failed: boom"),
        };
        let text = error.to_string();
        assert!(text.contains("FATAL"), "text kept: {text}");
        assert!(text.contains("boom"), "text kept: {text}");
        assert!(
            !text.contains(char::from(27u8)),
            "no escape codes: {text:?}"
        );
        assert!(!text.contains("[31m"), "no SGR residue: {text}");
    }

    #[test]
    fn a7_check_failed_redacts_stderr_secrets() {
        let error = EngineError::CheckFailed {
            detail: t29_ansi(
                "[ESC][31mFATAL[ESC][0m password=hunter2 uuid 11111111-2222-4333-8444-555555555555",
            ),
        };
        let text = error.to_string();
        assert!(text.contains("FATAL"), "text kept: {text}");
        assert!(!text.contains("hunter2"), "password redacted: {text}");
        assert!(!text.contains("11111111-2222"), "uuid redacted: {text}");
        assert!(
            !text.contains(char::from(27u8)),
            "no escape codes: {text:?}"
        );
    }

    #[test]
    fn t29_controller_check_failure_has_no_ansi() {
        let row = fixture(
            "t29s",
            "AnsiRow",
            "shadowsocks",
            json!({"type": "shadowsocks", "server": "203.0.113.7",
                   "server_port": 8388, "method": "aes-128-gcm", "password": "pass1"}),
            "127.0.0.1",
            19928,
        );
        let (mut controller, stock) = EngineController::fake();
        stock.fail_check(&t29_ansi("[ESC][31;1mFATAL[ESC][0m outbounds[0]: boom"));
        let error = controller
            .start_all(std::slice::from_ref(&row))
            .expect_err("blocked");
        assert!(matches!(error, EngineError::CheckFailed { .. }));
        let text = error.to_string();
        assert!(text.contains("FATAL"), "kept: {text}");
        assert!(!text.contains(char::from(27u8)), "stripped: {text:?}");
        let last = controller.last_error().expect("recorded");
        assert!(!last.contains(char::from(27u8)), "stored clean: {last:?}");
    }

    #[test]
    fn t41_reserved_ports_rejected_at_save_and_start() {
        for port in [CLASH_PORT_START, 18755, CLASH_PORT_END] {
            let error = validate_listen_for_save("Row", "127.0.0.1", port)
                .expect_err("clash range rejected at save");
            assert!(
                matches!(error, EngineError::ReservedPort { .. }),
                "typed, got {error}"
            );
            assert!(
                error
                    .to_string()
                    .contains("clash-controller range 18501-18999"),
                "names the range: {error}"
            );
        }
        for port in [XRAY_BRIDGE_PORT_START, 11850, XRAY_BRIDGE_PORT_END] {
            let error = validate_listen_for_save("Row", "127.0.0.1", port)
                .expect_err("bridge range rejected at save");
            assert!(matches!(error, EngineError::ReservedPort { .. }));
            assert!(
                error.to_string().contains("xray-bridge range 11801-11999"),
                "names the range: {error}"
            );
        }

        for port in [0, 10801, 10999, 18081, 10921] {
            validate_listen_for_save("Row", "127.0.0.1", port).expect("save allows it");
        }

        let (mut controller, stock) = EngineController::fake();
        let bad = fixture(
            "9",
            "ClashSquatter",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            18501,
        );
        let error = controller
            .start_one(&bad)
            .expect_err("reserved port fails at start");
        assert!(matches!(error, EngineError::ReservedPort { .. }));
        assert!(!stock.is_running(), "nothing spawned");
        assert_eq!(controller.running_count(), 0);
    }

    #[test]
    fn t41_bad_bind_port_zero_privileged_fail_before_spawn() {
        let (mut controller, stock) = EngineController::fake();
        let garbage = fixture(
            "9",
            "GarbageBind",
            "shadowsocks",
            ss_params("pass1"),
            "999.999.0.1",
            10809,
        );
        let error = controller
            .start_one(&garbage)
            .expect_err("garbage bind fails");
        assert!(matches!(error, EngineError::BadBind { .. }), "got {error}");
        let zero = fixture(
            "9",
            "ZeroPort",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            0,
        );
        let error = controller.start_one(&zero).expect_err("port 0 fails");
        assert!(matches!(error, EngineError::BadPort { .. }), "got {error}");
        let privy = fixture(
            "9",
            "Privileged",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            443,
        );
        let error = controller
            .start_one(&privy)
            .expect_err("privileged port fails with guidance");
        assert!(matches!(error, EngineError::BadPort { .. }), "got {error}");
        assert!(error.to_string().contains("10801-10999"), "guides: {error}");
        assert!(!stock.is_running(), "nothing spawned");

        validate_listen_for_start("Row", "", 10801).expect("blank bind is loopback");
        validate_listen_for_start("Row", "localhost", 10801).expect("localhost ok");
    }

    #[test]
    fn t41_startup_reaper_kills_only_matching() {
        assert!(should_reap_process("sing-box.exe", 10801, &[10801]));
        assert!(should_reap_process("SING-BOX-AWG.EXE", 10801, &[10801]));
        assert!(should_reap_process("xray.exe", 11850, &[11850]));
        assert!(should_reap_process(
            "C:\\Apps\\ManyProxy\\sing-box.exe",
            10801,
            &[10801]
        ));

        assert!(!should_reap_process("chrome.exe", 10801, &[10801]));
        assert!(!should_reap_process("sing-box.exe", 9999, &[10801]));
        assert!(!should_reap_process("my-sing-box.exe", 10801, &[10801]));
        assert!(!should_reap_process("", 10801, &[10801]));

        let netstat = "\
Active Connections\r
\r
  Proto  Local Address          Foreign Address        State           PID\r
  TCP    127.0.0.1:10801        0.0.0.0:0              LISTENING       111\r
  TCP    127.0.0.1:10801        0.0.0.0:0              LISTENING       222\r
  TCP    127.0.0.1:9999         0.0.0.0:0              LISTENING       333\r
  UDP    127.0.0.1:10801        *:*                                    444\r
";
        let image_of = |pid: u32| match pid {
            111 => Some("sing-box.exe".to_string()),
            222 => Some("chrome.exe".to_string()),
            333 => Some("sing-box.exe".to_string()),
            _ => None,
        };
        let reaped = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let reaped_in = reaped.clone();
        let kill = move |pid: u32| {
            reaped_in.borrow_mut().push(pid);
            true
        };
        let dir = std::env::temp_dir().join(format!(
            "manyproxy-t41-reap-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        std::fs::write(dir.join("manyproxy-singbox-111-0.json"), "{}").expect("stale temp");
        std::fs::write(dir.join("notes.txt"), "keep").expect("other file");
        std::fs::write(dir.join("manyproxy-old.txt"), "keep").expect("wrong suffix kept");
        let report = startup_reap_and_sweep(
            &[10801],
            &dir,
            &parse_netstat_tcp_owners(netstat),
            &image_of,
            &kill,
        );
        assert_eq!(report.reaped_pids, vec![111], "only ours: {report:?}");
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(report.swept_files.len(), 1, "{report:?}");
        assert!(!dir.join("manyproxy-singbox-111-0.json").exists(), "swept");
        assert!(dir.join("notes.txt").exists(), "foreign file kept");
        assert!(dir.join("manyproxy-old.txt").exists(), "wrong suffix kept");
        assert_eq!(*reaped.borrow(), vec![111]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t41_netstat_tasklist_parsers() {
        let owners = parse_netstat_tcp_owners(
            "Active Connections\r\n  TCP    127.0.0.1:18501   0.0.0.0:0  LISTENING  42\r\n\
             garbage line\r\n  UDP    127.0.0.1:53  *:*  7\r\n",
        );
        assert_eq!(owners, vec![(18501, 42)]);
        let table = parse_tasklist_table(
            "Image Name                     PID Session#      Mem Usage\r\n\
             sing-box.exe                 42 Console          5,012 K\r\n\
             chrome.exe                  777 Console        250,000 K\r\n",
        );
        assert_eq!(
            table,
            vec![
                ("sing-box.exe".to_string(), 42),
                ("chrome.exe".to_string(), 777)
            ]
        );
        assert!(parse_netstat_tcp_owners("").is_empty());
        assert!(parse_tasklist_table("").is_empty());
    }

    #[test]
    fn t41_proc_net_tcp_finds_listener_owner() {
        let text = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:2A38 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0000000000000000 100 0 0 10 0\n\
   1: 0100007F:2A39 00000000:0000 01 00000000:00000000 00:00000000 00000000  1000        0 4343 1 0000000000000000 100 0 0 10 0\n";
        let owners = proc_tcp_owners(text, &|inode| (inode == 4242).then_some(777));
        assert_eq!(owners, vec![(10808, 777)]);
        assert!(parse_proc_net_tcp_listeners("").is_empty());
    }

    #[test]
    fn t41_lsof_t_parser_takes_bare_pids() {
        assert_eq!(parse_lsof_pids("4242\n777\n"), vec![4242, 777]);
        assert!(parse_lsof_pids("lsof: warning: something\n").is_empty());
        assert!(parse_lsof_pids("").is_empty());
    }

    #[test]
    fn t41_stale_temp_sweep_only_ours_sorted() {
        let missing = std::env::temp_dir().join(format!(
            "manyproxy-t41-sweep-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&missing);
        assert!(stale_temp_files(&missing).is_empty());
        assert!(sweep_stale_temp_files(&missing).is_empty());

        let dir = std::env::temp_dir().join(format!(
            "manyproxy-t41-sweep-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        std::fs::write(dir.join("manyproxy-b.json"), "{}").expect("stale temp");
        std::fs::write(dir.join("manyproxy-a.json"), "{}").expect("stale temp");
        std::fs::write(dir.join("manyproxy-old.txt"), "keep").expect("wrong suffix kept");
        std::fs::write(dir.join("notes.txt"), "keep").expect("foreign file kept");
        std::fs::write(dir.join("manyproxy-x.json.bak"), "keep").expect("wrong suffix kept");
        std::fs::create_dir_all(dir.join("manyproxy-nested.json")).expect("nested dir kept");
        assert_eq!(
            stale_temp_files(&dir),
            vec![dir.join("manyproxy-a.json"), dir.join("manyproxy-b.json")]
        );
        assert_eq!(
            sweep_stale_temp_files(&dir),
            vec![dir.join("manyproxy-a.json"), dir.join("manyproxy-b.json")]
        );
        assert!(!dir.join("manyproxy-a.json").exists(), "swept");
        assert!(!dir.join("manyproxy-b.json").exists(), "swept");
        assert!(dir.join("notes.txt").exists(), "foreign file kept");
        assert!(dir.join("manyproxy-old.txt").exists(), "wrong suffix kept");
        assert!(
            dir.join("manyproxy-x.json.bak").exists(),
            "wrong suffix kept"
        );
        assert!(
            dir.join("manyproxy-nested.json").is_dir(),
            "directories never swept"
        );
        assert!(stale_temp_files(&dir).is_empty());
        assert!(sweep_stale_temp_files(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t41_restart_idle_is_noop() {
        let (mut controller, stock) = EngineController::fake();
        controller.start_all(&three_standard()).expect("starts");
        let checks = stock.check_calls();
        controller.restart_crashed().expect("idle restart ok");
        assert_eq!(stock.check_calls(), checks, "no re-apply when idle");
    }

    #[test]
    fn t41_manual_reapply_clears_crash_state() {
        let (mut controller, stock) = EngineController::fake();
        let rows = three_standard();
        controller.start_all(&rows).expect("starts");
        stock.inject_crash("boom");
        assert!(!controller.poll_shards().is_empty());
        assert_eq!(controller.crashed_shards(), vec!["mihomo".to_string()]);
        assert!(controller.pending_crash().is_some(), "cause retained");

        controller.start_one(&rows[0]).expect("manual re-apply");
        assert!(
            controller.crashed_shards().is_empty(),
            "manual apply clears crash state"
        );
        assert!(controller.pending_crash().is_none(), "cause spent");

        stock.inject_crash("boom again");
        assert!(!controller.poll_shards().is_empty());
        controller.stop_one(&rows[0].id);
        assert!(
            controller.crashed_shards().is_empty(),
            "stopping the crashed rows clears crash state"
        );
    }

    #[test]
    fn t41_auto_restart_backoff_bounds() {
        use std::time::{Duration, Instant};
        assert_eq!(auto_restart_backoff_secs(5, 0), 5);
        assert_eq!(auto_restart_backoff_secs(5, 1), 10);
        assert_eq!(auto_restart_backoff_secs(5, 2), 20);
        assert_eq!(auto_restart_backoff_secs(5, 10), 300, "capped");

        let (mut controller, stock) = EngineController::fake();
        controller.start_all(&three_standard()).expect("starts");
        stock.inject_crash("boom");
        assert!(!controller.poll_shards().is_empty());
        let now = Instant::now();

        assert!(
            controller.auto_restart().enabled,
            "auto-restart is on by default"
        );
        assert!(controller.auto_restart_due(now), "first attempt immediate");

        controller.set_auto_restart(AutoRestartConfig {
            enabled: true,
            max_retries: 2,
            base_backoff_secs: 5,
        });
        controller.note_auto_restart_attempt(now);
        assert_eq!(controller.restart_attempts(), 1);
        assert!(!controller.auto_restart_due(now + Duration::from_secs(9)));
        assert!(controller.auto_restart_due(now + Duration::from_secs(10)));
        controller.note_auto_restart_attempt(now + Duration::from_secs(10));
        assert!(
            !controller.auto_restart_due(now + Duration::from_secs(10_000)),
            "retry bound holds"
        );
        controller.set_auto_restart(AutoRestartConfig {
            enabled: false,
            max_retries: 3,
            base_backoff_secs: 5,
        });
        assert!(!controller.auto_restart().enabled);
        assert_eq!(controller.restart_attempts(), 0, "disable resets");
        assert!(!controller.auto_restart_due(now), "disabled: nothing due");
        controller.note_restart_success();
        assert_eq!(controller.restart_attempts(), 0);
    }

    #[test]
    fn t41_auto_restart_budget_bounds_persistent_crash_loop() {
        use std::time::{Duration, Instant};
        let (mut controller, stock) = EngineController::fake();
        controller.start_all(&three_standard()).expect("starts");
        controller.set_auto_restart(AutoRestartConfig {
            enabled: true,
            max_retries: 2,
            base_backoff_secs: 5,
        });
        let mut now = Instant::now();
        stock.inject_crash("boom");
        assert!(!controller.poll_shards().is_empty());
        stock.fail_check("still failing to start");

        assert!(controller.auto_restart_due(now), "first attempt immediate");
        controller.note_auto_restart_attempt(now);
        assert!(controller.restart_crashed().is_err(), "spawn fails");
        assert_eq!(
            controller.restart_attempts(),
            1,
            "a failed spawn keeps the attempt"
        );

        assert!(
            !controller.auto_restart_due(now + Duration::from_secs(9)),
            "backoff holds after a failed spawn"
        );
        now += Duration::from_secs(10);
        assert!(
            controller.auto_restart_due(now),
            "second attempt after backoff"
        );
        controller.note_auto_restart_attempt(now);
        assert!(controller.restart_crashed().is_err(), "spawn still fails");
        assert_eq!(controller.restart_attempts(), 2);

        assert!(
            !controller.auto_restart_due(now + Duration::from_secs(100_000)),
            "retry budget is exhausted, no further auto attempts"
        );
        assert!(
            controller.pending_crash().is_some(),
            "the crash notification path still holds the cause"
        );

        stock.clear_failures();
        controller
            .restart_crashed()
            .expect("a manual restart still recovers");
        assert!(
            controller.crashed_shards().is_empty(),
            "manual recovery clears crash state"
        );
    }

    #[test]
    fn t41_auto_restart_budget_resets_only_after_steady_up() {
        use std::time::{Duration, Instant};
        let (mut controller, stock) = EngineController::fake();
        controller.start_all(&three_standard()).expect("starts");
        controller.set_auto_restart(AutoRestartConfig {
            enabled: true,
            max_retries: 3,
            base_backoff_secs: 5,
        });
        let now = Instant::now();
        stock.inject_crash("boom");
        assert!(!controller.poll_shards().is_empty());
        controller.note_auto_restart_attempt(now);
        controller.restart_crashed().expect("spawn ok");
        assert_eq!(
            controller.restart_attempts(),
            1,
            "a successful spawn alone does not reset the budget"
        );

        controller.settle_restart_budget(now + Duration::from_secs(4));
        assert_eq!(
            controller.restart_attempts(),
            1,
            "below the steady-up threshold: budget held"
        );
        controller.settle_restart_budget(now + Duration::from_secs(5));
        assert_eq!(
            controller.restart_attempts(),
            0,
            "steady up resets the budget"
        );

        stock.inject_crash("boom again");
        assert!(!controller.poll_shards().is_empty());
        assert!(
            controller.auto_restart_due(now + Duration::from_secs(6)),
            "a fresh budget restarts immediately"
        );
    }

    #[test]
    fn t41_stop_failure_surfaced_not_silent() {
        let (mut controller, stock) = EngineController::fake();
        let rows = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10801,
            ),
            fixture("2", "Beta", "vless", vless_params(), "127.0.0.1", 10802),
        ];
        controller.start_all(&rows).expect("starts");
        let (removed, missing) = controller.stop_one_result("missing");
        assert!(!removed);
        assert!(missing.is_none());
        stock.fail_check("re-gen broke");
        let (removed, error) = controller.stop_one_result("2");
        assert!(removed, "membership answers first");
        let error = error.expect("apply failure surfaces");
        assert!(
            matches!(error, EngineError::CheckFailed { .. }),
            "got {error}"
        );
        assert_eq!(controller.running_count(), 2, "snapshot restored");
        assert!(controller.last_error().is_some());
        stock.clear_failures();
        let (removed, error) = controller.stop_one_result("2");
        assert!(removed);
        assert!(error.is_none());
        assert_eq!(controller.running_count(), 1);
        let generations = controller.generation();
        assert!(generations >= 3, "fence moved on every mutation");
        assert!(controller.stop_all_result().is_none());
        assert_eq!(controller.running_count(), 0);
        assert!(
            controller.clash_targets().is_empty(),
            "secrets cleared on stop"
        );
    }

    /// T-05: a checked row whose port is occupied is NAMED and skipped, and
    /// the rest of the batch still starts. One occupied port must not sink
    /// the batch, and it must not report every row as failed.
    #[test]
    fn t05_start_many_additive_names_an_occupied_row_and_starts_the_rest() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
        let port = held.local_addr().expect("addr").port();
        let (mut controller, stock) = EngineController::fake();
        let rows = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10841,
            ),
            fixture(
                "2",
                "Squatter",
                "shadowsocks",
                ss_params("pass2"),
                "127.0.0.1",
                port,
            ),
            fixture("3", "Gamma", "vless", vless_params(), "127.0.0.1", 10843),
        ];
        let outcome = controller.start_many_additive(&rows, true);
        assert!(outcome.error.is_none(), "the batch survived: {outcome:?}");
        assert_eq!(
            outcome.applied,
            vec!["1".to_string(), "3".to_string()],
            "the two free rows applied: {outcome:?}"
        );
        assert_eq!(
            outcome.failed.len(),
            1,
            "only the occupied row is named, not every row: {outcome:?}"
        );
        assert_eq!(outcome.failed[0].0, "Squatter");
        assert_eq!(
            outcome.failed[0].1,
            EngineError::RowPortUnavailable {
                bind: "127.0.0.1".to_string(),
                port,
                name: "Squatter".to_string(),
            },
            "the occupied row is named with its own port, typed"
        );
        assert_eq!(controller.running_count(), 2, "the free rows serve");
        assert_eq!(stock.check_calls(), 1, "one apply for the batch");
        drop(held);
    }

    /// FIX: a failed batch must not restore the status it found. `apply` has
    /// already rolled back and computed the honest status; restoring the old
    /// `Running` would claim a serving engine while the failed rollback left
    /// no shard alive.
    #[test]
    fn t05_failed_batch_leaves_the_status_honest() {
        let (mut controller, stock) = EngineController::fake();
        let alpha = fixture(
            "1",
            "Alpha",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            10841,
        );
        let first = controller.start_many_additive(std::slice::from_ref(&alpha), true);
        assert_eq!(first.applied, vec!["1".to_string()], "{first:?}");
        assert_eq!(controller.status(), &EngineStatus::Running);

        // The shard cannot start again — neither for the batch row nor for
        // the rollback restart.
        stock.fail_start_always("sidecar refused to start");
        let beta = fixture(
            "2",
            "Beta",
            "shadowsocks",
            ss_params("pass2"),
            "127.0.0.1",
            10842,
        );
        let outcome = controller.start_many_additive(std::slice::from_ref(&beta), true);
        assert!(outcome.error.is_some(), "the apply failed: {outcome:?}");
        assert!(
            !stock.is_running(),
            "nothing serves after the failed rollback"
        );
        assert_eq!(
            controller.status(),
            &EngineStatus::Stopped,
            "no Running claim when nothing is serving"
        );
    }

    /// FIX: `apply` sets the honest status after a failed rollback. The
    /// start/stop wrappers may restore `active`, never the status: a stale
    /// `Running` would outlive the shard that made it true.
    #[test]
    fn failed_rollback_keeps_the_honest_status_in_every_wrapper() {
        let alpha = fixture(
            "1",
            "Alpha",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            10851,
        );
        let beta = fixture(
            "2",
            "Beta",
            "shadowsocks",
            ss_params("pass2"),
            "127.0.0.1",
            10852,
        );

        {
            let (mut controller, stock) = EngineController::fake();
            controller.start_one(&alpha).expect("alpha starts");
            assert_eq!(controller.status(), &EngineStatus::Running);
            stock.fail_start_always("sidecar refused to start");
            controller.start_one(&beta).expect_err("start fails");
            assert!(!stock.is_running(), "the failed rollback left no shard");
            assert_eq!(
                controller.status(),
                &EngineStatus::Stopped,
                "start_one must not restore Running"
            );
            assert_eq!(controller.active_ids(), vec!["1".to_string()]);
        }

        {
            let (mut controller, stock) = EngineController::fake();
            controller
                .start_all(std::slice::from_ref(&alpha))
                .expect("alpha starts");
            assert_eq!(controller.status(), &EngineStatus::Running);
            stock.fail_start_always("sidecar refused to start");
            controller
                .start_all(std::slice::from_ref(&beta))
                .expect_err("start_all fails");
            assert!(!stock.is_running(), "the failed rollback left no shard");
            assert_eq!(
                controller.status(),
                &EngineStatus::Stopped,
                "start_all must not restore Running"
            );
            assert_eq!(controller.active_ids(), vec!["1".to_string()]);
        }

        {
            let (mut controller, stock) = EngineController::fake();
            controller
                .start_all(std::slice::from_ref(&alpha))
                .expect("alpha starts");
            assert_eq!(controller.status(), &EngineStatus::Running);
            stock.fail_start_always("sidecar refused to start");
            let outcome = controller.start_all_subset(std::slice::from_ref(&beta), true);
            assert!(outcome.error.is_some(), "the apply failed: {outcome:?}");
            assert!(!stock.is_running(), "the failed rollback left no shard");
            assert_eq!(
                controller.status(),
                &EngineStatus::Stopped,
                "start_all_subset must not restore Running"
            );
            assert_eq!(controller.active_ids(), vec!["1".to_string()]);
        }

        {
            let (mut controller, stock) = EngineController::fake();
            controller
                .start_all(&[alpha.clone(), beta])
                .expect("both rows start");
            assert_eq!(controller.status(), &EngineStatus::Running);
            stock.fail_start_always("sidecar refused to start");
            let (removed, error) = controller.stop_one_result("1");
            assert!(removed, "the row was removed from active");
            assert!(error.is_some(), "the apply failed");
            assert!(!stock.is_running(), "the failed rollback left no shard");
            assert_eq!(
                controller.status(),
                &EngineStatus::Stopped,
                "stop_one_result must not restore Running"
            );
            assert_eq!(
                controller.active_ids(),
                vec!["1".to_string(), "2".to_string()],
                "membership is still restored"
            );
        }
    }

    /// FIX: `::1` and `127.0.0.1` are different sockets. The probe must bind
    /// the row's literal address (bracketed for IPv6) instead of collapsing
    /// the v6 loopback to v4 and declaring a busy port free.
    #[test]
    fn probe_targets_the_literal_ipv6_loopback_socket() {
        let mut held_v6 = None;
        let mut port = 0;
        for _ in 0..20 {
            let listener =
                std::net::TcpListener::bind("[::1]:0").expect("IPv6 loopback is available");
            let candidate = listener.local_addr().expect("bound addr").port();
            if std::net::TcpListener::bind(("127.0.0.1", candidate)).is_ok() {
                held_v6 = Some(listener);
                port = candidate;
                break;
            }
        }
        let held_v6 = held_v6.expect("a port free on both loopback stacks");

        let error = probe_bind_available_with("::1", port, 1)
            .expect_err("the [::1] socket the row binds is held");
        assert!(error.contains("[::1]"), "names the probed socket: {error}");

        let free = probe_bind_available_with("127.0.0.1", port, 1)
            .expect("the v4 loopback socket is a different socket");
        drop(free);
        drop(held_v6);
    }

    /// FIX: a row can be `active` with a dead shard. It holds no port, so a
    /// stranger on that port must be caught by the preflight and the row
    /// NAMED — not left to `apply`, which refuses the whole batch.
    #[test]
    fn t05_crashed_row_whose_port_is_taken_is_named_and_skipped() {
        let ephemeral = std::net::TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
        let port = ephemeral.local_addr().expect("addr").port();
        drop(ephemeral);

        let (mut controller, stock) = EngineController::fake();
        let squatter = fixture(
            "2",
            "Squatter",
            "shadowsocks",
            ss_params("pass2"),
            "127.0.0.1",
            port,
        );
        let first = controller.start_many_additive(std::slice::from_ref(&squatter), true);
        assert_eq!(first.applied, vec!["2".to_string()], "{first:?}");

        // The shard dies; the port it used to hold is free again, and a
        // stranger takes it.
        stock.inject_crash("engine exited (1)");
        controller.poll_shards();
        assert!(!controller.is_running("2"), "the shard is dead");
        let held =
            std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port is free again");

        let gamma = fixture("3", "Gamma", "vless", vless_params(), "127.0.0.1", 10843);
        let rows = vec![squatter.clone(), gamma];
        let outcome = controller.start_many_additive(&rows, true);
        assert!(outcome.error.is_none(), "the batch survives: {outcome:?}");
        assert_eq!(
            outcome.failed.len(),
            1,
            "only the dead row is named: {outcome:?}"
        );
        assert_eq!(outcome.failed[0].0, "Squatter");
        assert!(
            matches!(
                &outcome.failed[0].1,
                EngineError::RowPortUnavailable { port: taken, .. } if *taken == port
            ),
            "a stranger holds it, not a serving row: {:?}",
            outcome.failed[0].1
        );
        assert_eq!(outcome.applied, vec!["3".to_string()], "{outcome:?}");
        assert_eq!(
            controller.active_ids(),
            vec!["3".to_string()],
            "the dead row is not claimed as serving"
        );
        drop(held);
    }

    /// T-05: the shared ports (clash controller, xray bridge) are not
    /// row-local — they belong to no row, so they are never named as one.
    #[test]
    fn t05_shared_port_unavailable_is_not_row_local() {
        let error = EngineError::SharedPortUnavailable {
            bind: "127.0.0.1".to_string(),
            port: 18501,
            name: "clash controller (stock, range exhausted)".to_string(),
        };
        assert!(!is_row_local_error(&error), "shared is union-level");
        let text = error.to_string();
        assert!(text.contains("18501"), "names the port: {text}");
        assert!(text.contains("shared port unavailable"), "{text}");
        let row = EngineError::RowPortUnavailable {
            bind: "127.0.0.1".to_string(),
            port: 10801,
            name: "Alpha".to_string(),
        };
        assert!(is_row_local_error(&row), "the row's own port is row-local");
        let text = row.to_string();
        assert!(text.contains("10801"), "names the port: {text}");
        assert!(text.contains("Alpha"), "names the row: {text}");
    }

    #[test]
    fn t41_start_all_subset_single_apply() {
        let (mut controller, stock) = EngineController::fake();
        let mut rows = three_standard();
        rows.push(fixture(
            "9",
            "Broken",
            "vless",
            json!({}),
            "127.0.0.1",
            10809,
        ));
        let outcome = controller.start_all_subset(&rows, true);
        assert!(outcome.error.is_none(), "no union abort: {outcome:?}");
        assert_eq!(outcome.applied, vec!["1", "2", "3"]);
        assert_eq!(outcome.failed.len(), 1);
        assert_eq!(outcome.failed[0].0, "Broken");
        assert_eq!(stock.check_calls(), 1, "single apply, no per-row flap");
        assert_eq!(controller.running_count(), 3);

        let mut controller = EngineController::fake().0;
        let dupe = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                10801,
            ),
            fixture("2", "Beta", "vless", vless_params(), "127.0.0.1", 10801),
        ];
        let outcome = controller.start_all_subset(&dupe, true);
        assert!(
            outcome.applied.is_empty(),
            "conflict stays atomic: {outcome:?}"
        );
        assert!(outcome.error.is_some(), "union abort named: {outcome:?}");
        assert_eq!(outcome.failed.len(), 2, "every survivor named: {outcome:?}");
        assert_eq!(controller.running_count(), 0);
    }

    #[test]
    fn t41_dns_failure_typed_before_spawn() {
        let hostile = fixture(
            "9",
            "BadHost",
            "shadowsocks",
            json!({"type": "shadowsocks", "server": "no-such-host.invalid",
                   "server_port": 8388, "method": "aes-128-gcm", "password": "x"}),
            "127.0.0.1",
            10809,
        );
        let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let calls_in = calls.clone();
        let resolver = move |server: &str| {
            calls_in.borrow_mut().push(server.to_string());
            if server == "no-such-host.invalid" {
                return Err("nxdomain".to_string());
            }
            Ok(())
        };
        let error = validate_egress_resolution_with(std::slice::from_ref(&hostile), &resolver)
            .expect_err("bad hostname fails");
        assert!(
            matches!(error, EngineError::DnsFailure { .. }),
            "typed, got {error}"
        );
        let text = error.to_string();
        assert!(text.contains("\"BadHost\""), "names row: {text}");
        assert!(
            text.contains("no-such-host.invalid"),
            "names server: {text}"
        );
        assert!(text.contains("DNS failure"), "kind named: {text}");

        calls.borrow_mut().clear();
        validate_egress_resolution_with(&three_standard(), &resolver).expect("IPs pass");
        assert!(calls.borrow().is_empty(), "no lookup for IPs");

        let (mut controller, stock) = EngineController::fake();
        let error = controller
            .start_one(&hostile)
            .expect_err("apply gate refuses");
        assert!(
            matches!(error, EngineError::DnsFailure { .. }),
            "got {error}"
        );
        assert!(!stock.is_running());
    }

    #[test]
    fn t41_dns_gate_skips_cidr_interface_address() {
        let wg = fixture(
            "10",
            "WG",
            "amneziawg",
            json!({"type": "wireguard", "server": "203.0.113.7",
                   "server_port": 51820, "address": "100.64.9.141/32"}),
            "127.0.0.1",
            10810,
        );
        let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let calls_in = calls.clone();
        let resolver = move |server: &str| {
            calls_in.borrow_mut().push(server.to_string());
            Err("must not be consulted".to_string())
        };
        validate_egress_resolution_with(std::slice::from_ref(&wg), &resolver)
            .expect("CIDR address + literal server pass with no lookup");
        assert!(calls.borrow().is_empty(), "no lookup at all");

        assert!(
            resolve_egress_host("10.0.0.2/32", &resolver).is_ok(),
            "CIDR literal passes"
        );
    }

    #[test]
    fn t41_row_local_split_covers_new_variants() {
        for error in [
            EngineError::BadBind {
                name: "R".to_string(),
                bind: "bogus".to_string(),
            },
            EngineError::BadPort {
                name: "R".to_string(),
                detail: "port 0".to_string(),
            },
            EngineError::ReservedPort {
                name: "R".to_string(),
                port: 18501,
                range: clash_reserved_name(),
            },
            EngineError::DnsFailure {
                name: "R".to_string(),
                server: "bad.invalid".to_string(),
            },
            EngineError::BadExtra {
                name: "R".to_string(),
                field: "exe".to_string(),
                detail: "missing".to_string(),
            },
            EngineError::RowPortUnavailable {
                bind: "127.0.0.1".to_string(),
                port: 10801,
                name: "R".to_string(),
            },
        ] {
            assert!(is_row_local_error(&error), "row-local: {error}");
        }
        for error in [
            EngineError::SharedPortUnavailable {
                bind: "127.0.0.1".to_string(),
                port: 18501,
                name: "clash controller (stock, range exhausted)".to_string(),
            },
            EngineError::PortConflict {
                bind: "127.0.0.1".to_string(),
                port: 10801,
                first: "A".to_string(),
                second: "B".to_string(),
            },
            EngineError::MissingBinary {
                binary: engine_binary_file_name(),
                searched: "dir".to_string(),
            },
            EngineError::LanConfirmRequired {
                names: "A".to_string(),
            },
        ] {
            assert!(!is_row_local_error(&error), "union-level: {error}");
        }
    }

    #[test]
    fn t41_typo_hints_name_likely_key() {
        assert_eq!(suggest_param_key("securty"), Some("security"));
        assert_eq!(suggest_param_key("server"), None, "exact keys quiet");
        assert_eq!(suggest_param_key("up"), None, "short keys quiet");
        assert_eq!(suggest_param_key("fingerprint"), None);
        let mut params = vless_params();
        params
            .as_object_mut()
            .expect("object")
            .insert("securty".to_string(), json!("tls"));
        let hints = typo_hints_for("Typo", "vless", params.as_object().expect("object"));
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert!(hints[0].contains("securty"), "{hints:?}");
        assert!(hints[0].contains("security"), "{hints:?}");

        let custom = json!({"type": "vless", "securty": "tls"})
            .as_object()
            .expect("object")
            .clone();
        assert!(typo_hints_for("C", "custom-outbound", &custom).is_empty());

        let row = fixture("1", "Typo", "vless", params, "127.0.0.1", 10801);
        let plan = validate_activation(std::slice::from_ref(&row)).expect("warns, not fails");
        assert_eq!(plan.warnings.len(), 1, "{:?}", plan.warnings);
    }

    #[test]
    fn t41_custom_listens_conflict_names_both() {
        fn replacement(name: &str, core: &str, port: u16) -> ProxyConfig {
            fixture(
                name,
                name,
                "custom-config",
                json!({
                    "core": core,
                    "config": {
                        "outbounds": [{"type": "direct", "tag": "direct"}],
                        "inbounds": [
                            {"type": "mixed", "tag": "in-x",
                             "listen": "127.0.0.1", "listen_port": port}
                        ],
                    }
                }),
                "127.0.0.1",
                10801,
            )
        }
        let rows = vec![
            replacement("CustomA", "stock", 10991),
            replacement("CustomB", "fork", 10991),
        ];
        let error = validate_activation(&rows).expect_err("two full-config rows refused");
        assert!(
            error
                .to_string()
                .contains("only one custom full-config per engine"),
            "got {error}"
        );

        // A single full-config row's own listens still validate.
        let rows = vec![replacement("CustomA", "stock", 10991)];
        let plan = validate_activation(&rows).expect("single replacement validates");
        assert_eq!(plan.replacement_listens.len(), 1);
    }

    #[test]
    fn t41_xray_served_ports_parsed_for_own_skip() {
        let doc = serde_json::json!({
            "inbounds": [
                {"protocol": "vless", "listen": "127.0.0.1", "port": 11801},
                {"protocol": "vless", "listen": "127.0.0.1", "port": 0},
                {"protocol": "vless"},
            ],
        });
        assert_eq!(
            served_listen_ports(&doc.to_string()),
            vec![("127.0.0.1".to_string(), 11801)]
        );
        assert!(served_listen_ports("not json").is_empty(), "fails open");
    }

    #[test]
    fn t48_wait_give_up_arm_returns() {
        struct NeverExits {
            kills: usize,
        }

        impl WaitTarget for NeverExits {
            fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
                Ok(None)
            }

            fn kill(&mut self) -> std::io::Result<()> {
                self.kills += 1;
                Ok(())
            }
        }

        let mut stub = NeverExits { kills: 0 };
        let start = Instant::now();
        wait_child_bounded(&mut stub, Duration::from_millis(10));
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "give-up returns instead of hanging"
        );
        assert!(stub.kills >= 1, "escalation kill attempted");
    }

    #[cfg(windows)]
    #[test]
    fn t48_stub_executable_lifecycle() {
        if std::env::var("MANYPROXY_LIVE_CHECK").unwrap_or_default() != "1" {
            return;
        }
        use std::io::BufRead as _;

        let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_string());

        let mut cmd = std::process::Command::new(&comspec);
        cmd.args(["/c", "(echo line-one>&2 & echo line-two>&2 & exit 3)"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        crate::spawn_hidden(&mut cmd);
        let mut exiter = cmd.spawn().expect("stub spawns");
        let pipe = exiter.stderr.take().expect("stderr piped");
        let reader = std::io::BufReader::new(pipe);

        let lines: Vec<String> = reader
            .lines()
            .map(|line| line.expect("stub stderr reads").trim_end().to_string())
            .collect();
        assert_eq!(lines, vec!["line-one", "line-two"]);

        let mut backend = RealEngineBackend::extra_slot();
        backend.child = Some(exiter);
        assert!(backend.is_running());
        let deadline = Instant::now() + Duration::from_secs(10);
        let cause = loop {
            if let Some(cause) = backend.poll_exit() {
                break cause;
            }
            assert!(Instant::now() < deadline, "exited stub reaps");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(cause.contains("engine exited"), "named cause: {cause}");
        assert!(cause.contains('3'), "exit code carried: {cause}");
        assert!(backend.poll_exit().is_none(), "reap is once");
        assert!(!backend.is_running());

        let buffer = backend.log_buffer.clone();
        let gen = backend.reader_gen;
        push_pipe_line(&buffer, gen, "sidecar-hello".to_string());
        assert_eq!(backend.drain_log_lines(), vec!["sidecar-hello"]);
        assert!(backend.drain_log_lines().is_empty(), "drain takes");

        let mut cmd = std::process::Command::new(&comspec);
        cmd.args(["/c", "ping -n 30 127.0.0.1 >NUL"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        crate::spawn_hidden(&mut cmd);
        let sleeper = cmd.spawn().expect("sleeper spawns");
        let pid = sleeper.id();
        backend.child = Some(sleeper);
        push_pipe_line(&buffer, backend.reader_gen, "stale-line".to_string());
        let start = Instant::now();
        backend.stop_child();
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "stop never hangs the caller"
        );
        assert!(!backend.is_running(), "child reaped (pid {pid})");
        assert!(
            backend.drain_log_lines().is_empty(),
            "stop drops stale lines with the sidecar"
        );
    }

    /// Stages bytes the same way the confirmed download flow does: a file at
    /// the name-derived staged path (the engine resolves it via the staged
    /// map — never from disk globs).
    #[test]
    fn b5_clash_target_debug_redacts_the_controller_secret() {
        let target = ClashTarget {
            core: "mihomo".to_string(),
            port: 19090,
            secret: Secret::new("s3cret"),
        };
        let printed = format!("{target:?}");
        assert!(!printed.contains("s3cret"), "debug redacts: {printed}");
        assert_eq!(
            target.secret.expose(),
            "s3cret",
            "the poll still gets the token it needs"
        );
    }

    /// One row of the mapping table: the row's protocol, the params the
    /// importer stores for it, the mihomo proxy `type` it maps to, and the
    /// `proxies:` fields the mapping must emit.
    type MappingCase = (
        &'static str,
        serde_json::Value,
        &'static str,
        Vec<(&'static str, serde_json::Value)>,
    );

    /// Every protocol the mihomo generator serves, one fixture row each, with
    /// the mapped fields asserted on the emitted `proxies:` entry. The
    /// fixtures' params are the shapes the importer stores (link folds), not
    /// mihomo's spellings — the mapping under test is the point.
    fn mihomo_protocol_fixtures() -> Vec<MappingCase> {
        vec![        (
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "encryption": "none", "security": "tls", "sni": "example.com",
                   "network": "ws", "path": "/ws", "host": "example.com", "fp": "chrome"}),
            "vless",
            vec![
                ("server", json!("198.51.100.9")),
                ("port", json!(443)),
                ("uuid", json!(T08_UUID)),
                ("tls", json!(true)),
                ("servername", json!("example.com")),
                ("network", json!("ws")),
            ],
        ),
        (
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "security": "reality", "pbk": "A3oRvoNAnsCtWItpFcR4nQ0VyJjEJhRq8yx6shbXSVo",
                   "sid": "abcd", "sni": "example.com", "flow": "xtls-rprx-vision"}),
            "vless",
            vec![
                ("tls", json!(true)),
                ("flow", json!("xtls-rprx-vision")),
            ],
        ),
        (
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "encryption": "mlkem768x25519plus.native.0rtt.93Hg47G3qY57_ixBLUmjV977cSgTk3-_2USGE8BRtn4",
                   "network": "xhttp", "path": "/split", "mode": "stream-one"}),
            "vless",
            vec![
                ("encryption", json!("mlkem768x25519plus.native.0rtt.93Hg47G3qY57_ixBLUmjV977cSgTk3-_2USGE8BRtn4")),
                ("network", json!("xhttp")),
            ],
        ),
        (
            "vmess",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "alter_id": 0, "security": "auto", "tls": true, "sni": "example.com"}),
            "vmess",
            vec![
                ("uuid", json!(T08_UUID)),
                ("alterId", json!(0)),
                ("cipher", json!("auto")),
                ("tls", json!(true)),
            ],
        ),
        (
            "trojan",
            json!({"server": "198.51.100.9", "server_port": 443, "password": "pw",
                   "sni": "example.com", "insecure": "true"}),
            "trojan",
            vec![
                ("password", json!("pw")),
                ("sni", json!("example.com")),
                ("skip-cert-verify", json!(true)),
            ],
        ),
        (
            "shadowsocks",
            json!({"server": "198.51.100.9", "server_port": 8388,
                   "method": "aes-128-gcm", "password": "pw"}),
            "ss",
            vec![("cipher", json!("aes-128-gcm")), ("password", json!("pw"))],
        ),
        (
            "hysteria2",
            json!({"server": "198.51.100.9", "server_port": 443, "password": "pw",
                   "up_mbps": 100, "down_mbps": 50, "obfs": "salamander",
                   "obfs_password": "obpw", "sni": "example.com"}),
            "hysteria2",
            vec![
                ("password", json!("pw")),
                ("up", json!(100)),
                ("down", json!(50)),
                ("obfs", json!("salamander")),
                ("obfs-password", json!("obpw")),
            ],
        ),
        (
            "hysteria",
            json!({"server": "198.51.100.9", "server_port": 443, "auth": "pw",
                   "up": "100 Mbps", "down": "50 Mbps", "alpn": "h3"}),
            "hysteria",
            vec![
                ("auth-str", json!("pw")),
                ("up", json!("100 Mbps")),
                ("down", json!("50 Mbps")),
                ("alpn", json!(["h3"])),
            ],
        ),
        (
            "tuic",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "password": "pw", "congestion_control": "bbr", "udp_relay_mode": "native",
                   "alpn": "h3"}),
            "tuic",
            vec![
                ("uuid", json!(T08_UUID)),
                ("password", json!("pw")),
                ("congestion-controller", json!("bbr")),
                ("udp-relay-mode", json!("native")),
            ],
        ),
        (
            "wireguard",
            json!({"server": "192.0.2.44", "server_port": 51820,
                   "private_key": WG_TEST_PRIVATE_KEY, "public_key": WG_TEST_PUBLIC_KEY,
                   "address": "172.16.0.2/32", "mtu": "1280", "persistent_keepalive": "25",
                   "reserved": "1,2,3"}),
            "wireguard",
            vec![
                ("private-key", json!(WG_TEST_PRIVATE_KEY)),
                ("public-key", json!(WG_TEST_PUBLIC_KEY)),
                ("ip", json!("172.16.0.2")),
                ("mtu", json!(1280)),
                ("persistent-keepalive", json!(25)),
                ("reserved", json!([1, 2, 3])),
                ("allowed-ips", json!(["0.0.0.0/0"])),
            ],
        ),
        (
            "amneziawg",
            json!({"server": "192.0.2.90", "server_port": 51820,
                   "private_key": WG_TEST_PRIVATE_KEY, "public_key": WG_TEST_PUBLIC_KEY,
                   "address": "172.16.0.3/32", "awg_version": "2.0",
                   "jc": "5", "jmin": "40", "jmax": "70", "s1": "15", "s2": "16",
                   "h1": "1234567891", "h2": "1892234123", "h3": "1298362314", "h4": "1234567891"}),
            "wireguard",
            vec![
                ("private-key", json!(WG_TEST_PRIVATE_KEY)),
                ("public-key", json!(WG_TEST_PUBLIC_KEY)),
                ("ip", json!("172.16.0.3")),
            ],
        ),
        (
            "socks",
            json!({"server": "198.51.100.9", "server_port": 1080,
                   "username": "u", "password": "p"}),
            "socks5",
            vec![("username", json!("u")), ("password", json!("p"))],
        ),
        (
            "snell",
            json!({"server": "198.51.100.9", "server_port": 443, "psk": "p",
                   "version": "4"}),
            "snell",
            vec![("psk", json!("p")), ("version", json!(4))],
        ),
        (
            "anytls",
            json!({"server": "198.51.100.9", "server_port": 443, "password": "pw",
                   "sni": "example.com"}),
            "anytls",
            vec![("password", json!("pw")), ("sni", json!("example.com"))],
        ),
        (
            "ssh",
            json!({"server": "198.51.100.9", "server_port": 22, "user": "u",
                   "password": "p"}),
            "ssh",
            vec![("username", json!("u")), ("password", json!("p"))],
        ),
        (
            "http",
            json!({"server": "198.51.100.9", "server_port": 8080,
                   "username": "u", "password": "p"}),
            "http",
            vec![("username", json!("u")), ("password", json!("p"))],
        ),
        (
            "https",
            json!({"server": "198.51.100.9", "server_port": 443,
                   "username": "u", "password": "p"}),
            "http",
            vec![("tls", json!(true))],
        ),
        (
            "naive",
            json!({"server": "198.51.100.9", "server_port": 443,
                   "username": "u", "password": "p"}),
            "http",
            vec![("tls", json!(true)), ("username", json!("u"))],
        ),
        (
            "xray",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "flow": "xtls-rprx-vision", "network": "tcp", "security": "tls",
                   "sni": "example.com"}),
            "vless",
            vec![("flow", json!("xtls-rprx-vision")), ("tls", json!(true))],
        ),
        (
            "mieru",
            json!({"server": "198.51.100.9", "server_port": 1080,
                   "username": "u", "password": "p"}),
            "mieru",
            vec![("transport", json!("TCP")), ("username", json!("u"))],
        ),
        (
            "trusttunnel",
            json!({"server": "198.51.100.9", "server_port": 443,
                   "username": "u", "password": "p", "sni": "example.com"}),
            "trusttunnel",
            vec![("username", json!("u")), ("sni", json!("example.com"))],
        ),
    ]
    }

    #[test]
    fn mihomo_maps_every_served_protocol() {
        let mut checked = 0;
        for (index, (protocol, params, want_type, fields)) in
            mihomo_protocol_fixtures().into_iter().enumerate()
        {
            let row = fixture(
                &format!("proto-{index}"),
                &format!("Row{index}"),
                protocol,
                params.clone(),
                "127.0.0.1",
                21000 + index as u16,
            );
            let generated = generate(std::slice::from_ref(&row))
                .unwrap_or_else(|error| panic!("{protocol}: generates: {error}"));
            let proxies = generated.value()["proxies"]
                .as_array()
                .expect("proxies array")
                .clone();
            assert_eq!(proxies.len(), 1, "{protocol}: one proxy");
            let node = &proxies[0];
            assert_eq!(
                node["type"].as_str(),
                Some(want_type),
                "{protocol}: clash type"
            );
            for (field, want) in &fields {
                assert_eq!(node[*field], *want, "{protocol}: field \"{field}\" maps");
            }
            if protocol == "amneziawg" {
                let option = &node["amnezia-wg-option"];
                assert_eq!(option["version"], json!(2), "awg version pin");
                assert_eq!(option["jc"], json!(5));
                assert_eq!(option["jmin"], json!(40));
                assert_eq!(option["jmax"], json!(70));
                assert_eq!(option["s1"], json!(15));
                assert_eq!(option["s2"], json!(16));
                assert_eq!(option["h1"], json!("1234567891"));
                assert!(node.get("mtu").is_none(), "a row without mtu emits none");
                assert_eq!(
                    node["private-key"], WG_TEST_PRIVATE_KEY,
                    "the stored key passes through unmangled"
                );
            }
            // The listener carries this proxy and nothing can fall through.
            let value = generated.value();
            let listeners = value["listeners"].as_array().expect("listeners array");
            assert_eq!(listeners.len(), 1, "{protocol}: one listener");
            assert_eq!(
                listeners[0]["proxy"].as_str(),
                node["name"].as_str(),
                "{protocol}: listener pins its proxy"
            );
            assert_eq!(listeners[0]["users"], json!([]), "{protocol}: no auth");
            assert_eq!(listeners[0]["udp"], json!(true), "{protocol}: udp on");
            assert_eq!(
                listeners[0]["listen"].as_str(),
                Some("127.0.0.1"),
                "{protocol}: explicit listen"
            );
            checked += 1;
        }
        assert_eq!(checked, 21, "every served protocol exercised");
    }

    #[test]
    fn mihomo_reality_defaults_fingerprint_to_chrome() {
        let row = fixture(
            "r1",
            "Reality",
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "security": "reality", "pbk": "A3oRvoNAnsCtWItpFcR4nQ0VyJjEJhRq8yx6shbXSVo",
                   "sid": "abcd"}),
            "127.0.0.1",
            21040,
        );
        let generated = generate(std::slice::from_ref(&row)).expect("generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(
            node["client-fingerprint"],
            json!("chrome"),
            "REALITY needs uTLS; the default is chrome"
        );
        assert_eq!(
            node["reality-opts"]["public-key"],
            json!("A3oRvoNAnsCtWItpFcR4nQ0VyJjEJhRq8yx6shbXSVo")
        );
        assert_eq!(node["reality-opts"]["short-id"], json!("abcd"));
    }

    #[test]
    fn mihomo_two_hop_chain_dialer_names() {
        let first = fixture(
            "1",
            "First",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            21050,
        );
        let second = fixture("2", "Second", "vless", vless_params(), "127.0.0.1", 21051);
        let chain = fixture(
            "c1",
            "Chain",
            "chain",
            json!({"nodes": ["1", "2"]}),
            "127.0.0.1",
            21052,
        );
        let generated = generate(&[first, second, chain.clone()]).expect("generates");
        let value = generated.value();
        let proxies = value["proxies"].as_array().expect("proxies");
        // hop-0 (out of the chain row) dials through hop-1; the chain's
        // listener names hop-0.
        let hop0 = proxies
            .iter()
            .find(|node| node["name"] == json!("out-c1-hop-0"))
            .expect("hop 0 proxy");
        let hop1 = proxies
            .iter()
            .find(|node| node["name"] == json!("out-c1-hop-1"))
            .expect("hop 1 proxy");
        assert_eq!(
            hop0["dialer-proxy"],
            json!("out-c1-hop-1"),
            "hop 0 dials through hop 1"
        );
        assert!(
            hop1.get("dialer-proxy").is_none(),
            "the last hop dials directly"
        );
        assert_eq!(hop0["type"], json!("ss"), "hop 0 is the ss row");
        assert_eq!(hop1["type"], json!("vless"), "hop 1 is the vless row");
        let listener = value["listeners"]
            .as_array()
            .expect("listeners")
            .iter()
            .find(|listener| listener["name"] == json!("in-c1"))
            .expect("the chain's listener");
        assert_eq!(listener["proxy"], json!("out-c1-hop-0"));
        assert_eq!(
            value["rules"],
            json!(["MATCH,REJECT"]),
            "the backstop rule rejects anything the listeners drop"
        );
    }

    #[test]
    fn mihomo_document_has_no_forbidden_keys() {
        // One document with a bit of everything the generator can emit.
        let rows = vec![
            fixture(
                "1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                21060,
            ),
            fixture("2", "Beta", "vless", vless_params(), "127.0.0.1", 21061),
            fixture("3", "Gamma", "wireguard", wg_params(), "127.0.0.1", 21062),
            fixture(
                "c1",
                "Chain",
                "chain",
                json!({"nodes": ["1", "2"]}),
                "127.0.0.1",
                21063,
            ),
        ];
        let generated = generate(&rows).expect("generates");
        let document: serde_json::Value =
            serde_json::from_str(&generated.json).expect("the generated text is JSON");
        let top = document.as_object().expect("top-level object");
        for forbidden in MIHOMO_FORBIDDEN_KEYS {
            assert!(
                !top.contains_key(*forbidden),
                "forbidden key \"{forbidden}\" at the top level"
            );
        }
        assert!(
            !generated.json.contains("set_system_proxy"),
            "no set_system_proxy anywhere in the text"
        );
        assert!(
            !generated.json.contains("\"direct\""),
            "no direct outbound to fall through to"
        );
        assert_eq!(
            top.get("allow-lan"),
            Some(&json!(false)),
            "allow-lan stays false"
        );
        assert_eq!(
            top.get("bind-address"),
            Some(&json!("127.0.0.1")),
            "bind-address stays loopback"
        );
        assert_eq!(top.get("mode"), Some(&json!("rule")));
        assert_eq!(top.get("log-level"), Some(&json!("warning")));
        assert_eq!(top.get("ipv6"), Some(&json!(false)));
        assert_eq!(
            top.get("profile"),
            Some(&json!({"store-selected": false})),
            "no selection state on disk"
        );
        // Exactly the shape the brief fixes: nothing else at the top level.
        let expected_keys = [
            "allow-lan",
            "bind-address",
            "mode",
            "log-level",
            "ipv6",
            "profile",
            "listeners",
            "proxies",
            "rules",
        ];
        assert_eq!(top.len(), expected_keys.len(), "no extra top-level keys");
        for key in expected_keys {
            assert!(top.contains_key(key), "key \"{key}\" present");
        }
    }

    #[test]
    fn mihomo_refuses_a_listener_proxy_or_hop_dialer_missing_from_the_document() {
        // mihomo -t passes a listener naming a missing proxy (the connection
        // drops at runtime), so the generator is the only gate.
        let row = fixture(
            "1",
            "Ok",
            "shadowsocks",
            ss_params("pass1"),
            "127.0.0.1",
            21070,
        );
        let generated = generate(std::slice::from_ref(&row)).expect("generates");
        let mut document = generated.value();
        // Simulate the generator emitting a dangling reference by rewriting
        // the listener's proxy name.
        document["listeners"][0]["proxy"] = json!("out-missing");
        let error = validate_mihomo_references(&document).expect_err("dangling listener ref");
        assert!(
            error.to_string().contains("out-missing"),
            "names the missing proxy: {error}"
        );
        // And a dangling dialer-proxy.
        let mut document = generated.value();
        document["proxies"][0]["dialer-proxy"] = json!("out-missing");
        let error = validate_mihomo_references(&document).expect_err("dangling dialer ref");
        assert!(
            error.to_string().contains("out-missing"),
            "names the missing dialer: {error}"
        );
    }

    #[test]
    fn mihomo_unmapped_param_fails_loud_naming_row_and_key() {
        let row = fixture(
            "leaky-row",
            "Leaky",
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "zzz-unknown": "value"}),
            "127.0.0.1",
            21071,
        );
        let error = generate(std::slice::from_ref(&row)).expect_err("unknown key refused");
        let text = error.to_string();
        assert!(text.contains("Leaky"), "names the row: {text}");
        assert!(text.contains("zzz-unknown"), "names the key: {text}");
    }

    #[test]
    fn mihomo_unknown_and_unserved_protocols_are_typed_refusals() {
        for (protocol, params) in [
            (
                "juicity",
                json!({"server": "192.0.2.64", "server_port": 443,
                               "uuid": T08_UUID, "password": "p"}),
            ),
            (
                "noise",
                json!({"server": "192.0.2.44", "server_port": 51820,
                             "password": "p"}),
            ),
            (
                "shadowtls",
                json!({"server": "198.51.100.9", "server_port": 443,
                                 "password": "p"}),
            ),
        ] {
            let row = fixture(protocol, protocol, protocol, params, "127.0.0.1", 21080);
            let error =
                generate(std::slice::from_ref(&row)).expect_err("{protocol} has no mihomo mapping");
            assert!(
                matches!(
                    error,
                    EngineError::UnsupportedProtocol { .. } | EngineError::BadParams { .. }
                ),
                "{protocol}: typed refusal, got {error}"
            );
        }
    }

    #[test]
    fn mihomo_documents_dump_to_a_directory_when_manyproxy_dump_config_is_set() {
        let dir = match std::env::var("MANYPROXY_DUMP_CONFIG") {
            Ok(dir) if !dir.trim().is_empty() => std::path::PathBuf::from(dir),
            _ => return,
        };
        std::fs::create_dir_all(&dir).expect("dump dir creates");
        for (index, (protocol, params, ..)) in mihomo_protocol_fixtures().into_iter().enumerate() {
            let row = fixture(
                &format!("dump-{index}"),
                &format!("Dump{index}"),
                protocol,
                params.clone(),
                "127.0.0.1",
                21100 + index as u16,
            );
            let generated = generate(std::slice::from_ref(&row)).expect("generates");
            let path = dir.join(format!("{protocol}-{index}.json"));
            std::fs::write(&path, &generated.json)
                .unwrap_or_else(|error| panic!("dump writes {}: {error}", path.display()));
        }
        // One mixed document: ordinary rows plus a two-hop chain, so
        // `dialer-proxy` can be checked with `mihomo -t` too.
        let mixed = vec![
            fixture(
                "m1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                21190,
            ),
            fixture("m2", "Beta", "vless", vless_params(), "127.0.0.1", 21191),
            fixture(
                "mc",
                "Chain",
                "chain",
                json!({"nodes": ["m1", "m2"]}),
                "127.0.0.1",
                21192,
            ),
        ];
        let generated = generate(&mixed).expect("the mixed document generates");
        std::fs::write(dir.join("mixed-chain.json"), &generated.json)
            .unwrap_or_else(|error| panic!("dump writes the mixed document: {error}"));
    }

    /// Opt-in live check against the real mihomo binary: an invalid document
    /// must fail and a valid one must pass. Reads the binary from
    /// MANYPROXY_MIHOMO_BIN; never downloads.
    #[test]
    fn mihomo_live_check_via_real_binary() {
        if std::env::var("MANYPROXY_LIVE_CHECK").unwrap_or_default() != "1" {
            return;
        }
        let binary = match std::env::var("MANYPROXY_MIHOMO_BIN") {
            Ok(path) => PathBuf::from(path),
            Err(_) => return,
        };
        let mut backend = MihomoBackend::new();
        backend.pin_binary(binary.clone());
        // A syntactically valid JSON object whose proxy type mihomo refuses.
        let invalid = json!({
            "allow-lan": false,
            "mode": "rule",
            "log-level": "warning",
            "listeners": [{"name": "in-1", "type": "mixed", "listen": "127.0.0.1",
                           "port": 21501, "proxy": "out-1", "users": []}],
            "proxies": [{"name": "out-1", "type": "no-such-proxy-type"}],
        })
        .to_string();
        let error = backend
            .check_config(&invalid)
            .expect_err("mihomo -t refuses an unknown proxy type");
        assert!(
            error.contains("no-such-proxy-type") || error.contains("unsupport"),
            "mihomo's log names the failure: {error}"
        );
        // A valid minimal document.
        let valid = json!({
            "allow-lan": false,
            "bind-address": "127.0.0.1",
            "mode": "rule",
            "log-level": "warning",
            "ipv6": false,
            "profile": {"store-selected": false},
            "listeners": [{"name": "in-1", "type": "mixed", "listen": "127.0.0.1",
                           "port": 21501, "proxy": "out-1", "users": [], "udp": true}],
            "proxies": [{"name": "out-1", "type": "socks5",
                         "server": "198.51.100.9", "port": 1080}],
            "rules": ["MATCH,REJECT"],
        })
        .to_string();
        backend
            .check_config(&valid)
            .expect("mihomo -t accepts the minimal document");

        // At runtime mihomo also logs to stdout only; the sidecar log view
        // is fed from the pipes, so a start must surface the startup banner.
        backend
            .start(&valid)
            .expect("mihomo starts on the minimal document");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        loop {
            seen.extend(backend.drain_log_lines());
            if seen
                .iter()
                .any(|line| line.contains("Initial configuration complete"))
                || Instant::now() >= deadline
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        backend.stop();
        assert!(
            seen.iter()
                .any(|line| line.contains("Initial configuration complete")),
            "the runtime log carries mihomo's stdout: {seen:?}"
        );
    }

    #[test]
    fn mihomo_generated_documents_pass_the_real_binary_per_protocol() {
        if std::env::var("MANYPROXY_LIVE_CHECK").unwrap_or_default() != "1" {
            return;
        }
        let Ok(binary) = std::env::var("MANYPROXY_MIHOMO_BIN") else {
            return;
        };
        let mut backend = MihomoBackend::new();
        backend.pin_binary(PathBuf::from(binary));
        // Every generated document goes through the production `check_config`
        // path: the backend owns one `-d` dir per process and reports
        // mihomo's log, which it writes to stdout.
        for (index, (protocol, params, ..)) in mihomo_protocol_fixtures().into_iter().enumerate() {
            let row = fixture(
                &format!("live-{index}"),
                &format!("Live{index}"),
                protocol,
                params.clone(),
                "127.0.0.1",
                21600 + index as u16,
            );
            let generated = generate(std::slice::from_ref(&row))
                .unwrap_or_else(|error| panic!("LIVE {protocol}: generates: {error}"));
            backend
                .check_config(&generated.json)
                .unwrap_or_else(|error| panic!("LIVE {protocol}: mihomo -t refuses it: {error}"));
        }
        // The two-hop chain: `-t` is the only check that validates
        // `dialer-proxy`, so the generated chain must pass it too.
        let chain = vec![
            fixture(
                "lc1",
                "Alpha",
                "shadowsocks",
                ss_params("pass1"),
                "127.0.0.1",
                21690,
            ),
            fixture("lc2", "Beta", "vless", vless_params(), "127.0.0.1", 21691),
            fixture(
                "lcc",
                "Chain",
                "chain",
                json!({"nodes": ["lc1", "lc2"]}),
                "127.0.0.1",
                21692,
            ),
        ];
        let generated = generate(&chain).expect("the chain generates");
        backend
            .check_config(&generated.json)
            .unwrap_or_else(|error| panic!("LIVE chain: mihomo -t refuses it: {error}"));
    }

    #[test]
    fn mihomo_live_check_compiles_all_presets_starters_and_rich_matchers() {
        if std::env::var("MANYPROXY_LIVE_CHECK").unwrap_or_default() != "1" {
            return;
        }
        let Ok(binary) = std::env::var("MANYPROXY_MIHOMO_BIN") else {
            return;
        };
        let mut backend = MihomoBackend::new();
        backend.pin_binary(PathBuf::from(binary));

        let mut custom_presets: HashMap<String, Vec<serde_json::Value>> = HashMap::new();
        let mut all_rows: Vec<ProxyConfig> = Vec::new();
        let mut port: u16 = 21750;

        let mut add_case =
            |id: &str, name: &str, preset_id: String, rules: Vec<serde_json::Value>| {
                let mut row = fixture(
                    id,
                    name,
                    "shadowsocks",
                    ss_params("pass1"),
                    "127.0.0.1",
                    port,
                );
                row.preset_id = Some(preset_id.clone());
                custom_presets.insert(preset_id, rules);
                all_rows.push(row);
                port += 1;
            };

        add_case(
            "def-lan",
            "DefaultBypassLan",
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID.to_string(),
            crate::preset::DefaultPreset::BypassLan.rules(),
        );
        for (index, template) in crate::preset::builtin_starter_templates()
            .iter()
            .enumerate()
        {
            add_case(
                &format!("starter-{index}"),
                template.name,
                format!("starter:{}", template.id),
                crate::preset::starter_preset_rules(template),
            );
        }
        add_case(
            "rich",
            "RichMatchers",
            "custom:rich".to_string(),
            vec![
                json!({"action": "sniff", "domain": ["example.com"]}),
                json!({"action": "resolve", "server": "dns-local"}),
                json!({"action": "route", "domain": ["example.com"], "domain_suffix": ["openai.com"], "domain_keyword": ["claude"]}),
                json!({"action": "route", "domain_regex": ["^api\\.(a|b)\\.example\\.com$"]}),
                json!({"action": "direct", "ip_cidr": ["127.0.0.0/8", "::1/128", "fc00::/7", "fe80::/10"], "ip_is_private": true}),
                json!({"action": "route", "port": [443, "8443"], "port_range": "9000:9100"}),
                json!({"action": "route", "network": "tcp", "source_ip_cidr": ["10.0.0.0/8"], "source_ip_is_private": true}),
                json!({"action": "route", "source_port": 12345, "source_port_range": "2000:2010"}),
                json!({"action": "route", "process_name": ["curl.exe"], "process_path": ["C:\\Windows\\curl.exe"], "process_path_regex": ".*curl\\.exe$"}),
                json!({"action": "reject", "invert": true, "domain_suffix": ["allowed.example"]}),
                json!({"action": "route", "invert": true, "domain_suffix": ["a.example"], "port": [443]}),
                json!({"action": "route", "ip_version": 4}),
                json!({"action": "route", "ip_version": 6}),
                json!({"action": "route"}),
            ],
        );

        let generated = generate_mihomo_config_with_presets(
            &all_rows,
            &custom_presets,
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID,
        )
        .expect("combined preset document generates");
        assert_no_system_mutation(&generated.json).expect("no forbidden top-level keys");
        backend
            .check_config(&generated.json)
            .unwrap_or_else(|error| {
                panic!("LIVE presets + starters + rich matchers: mihomo -t refuses it: {error}")
            });
    }

    #[test]
    fn mihomo_live_traffic_proves_bypass_lan_direct_and_proxy_all_isolation() {
        if std::env::var("MANYPROXY_LIVE_CHECK").unwrap_or_default() != "1" {
            return;
        }
        let Ok(binary) = std::env::var("MANYPROXY_MIHOMO_BIN") else {
            return;
        };
        use std::io::{Read as _, Write as _};
        use std::net::{Shutdown, TcpListener, TcpStream};

        let target = TcpListener::bind("127.0.0.1:0").expect("loopback target binds");
        let target_port = target.local_addr().expect("target addr").port();
        let socks_trap = TcpListener::bind("127.0.0.1:0").expect("socks5 trap binds");
        let socks_port = socks_trap.local_addr().expect("socks5 addr").port();

        let target_thread = std::thread::spawn(move || {
            let mut hits = 0usize;
            let _ = target.set_nonblocking(true);
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut last_activity = Instant::now();
            while hits < 1 && Instant::now() < deadline {
                match target.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0u8; 512];
                        let _ = stream.read(&mut buf);
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                        );
                        let _ = stream.shutdown(Shutdown::Both);
                        hits += 1;
                        last_activity = Instant::now();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if hits > 0 && last_activity.elapsed() > Duration::from_millis(500) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
            hits
        });

        let socks_thread = std::thread::spawn(move || {
            let mut targets: Vec<String> = Vec::new();
            let _ = socks_trap.set_nonblocking(true);
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut last_activity = Instant::now();
            while targets.len() < 3 && Instant::now() < deadline {
                match socks_trap.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut hello = [0u8; 262];
                        let Ok(n) = stream.read(&mut hello) else {
                            continue;
                        };
                        if n < 2 || hello[0] != 0x05 {
                            continue;
                        }
                        if stream.write_all(&[0x05, 0x00]).is_err() {
                            continue;
                        }
                        let mut req = [0u8; 262];
                        let Ok(rn) = stream.read(&mut req) else {
                            continue;
                        };
                        if rn < 7 || req[0] != 0x05 || req[1] != 0x01 {
                            continue;
                        }
                        let dest = match req[3] {
                            0x01 if rn >= 10 => {
                                format!(
                                    "{}.{}.{}.{}:{}",
                                    req[4],
                                    req[5],
                                    req[6],
                                    req[7],
                                    u16::from_be_bytes([req[8], req[9]])
                                )
                            }
                            0x03 if rn >= 7 => {
                                let len = usize::from(req[4]);
                                if 5 + len + 2 <= rn {
                                    let host =
                                        String::from_utf8_lossy(&req[5..5 + len]).into_owned();
                                    let port = u16::from_be_bytes([req[5 + len], req[6 + len]]);
                                    format!("{host}:{port}")
                                } else {
                                    continue;
                                }
                            }
                            _ => continue,
                        };
                        targets.push(dest);
                        last_activity = Instant::now();
                        let _ = stream.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0]);
                        let mut http_req = [0u8; 512];
                        let _ = stream.read(&mut http_req);
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                        );
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if !targets.is_empty()
                            && last_activity.elapsed() > Duration::from_millis(500)
                        {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
            targets
        });

        let pick_port = || -> u16 {
            let probe = TcpListener::bind("127.0.0.1:0").expect("ephemeral probe binds");
            probe.local_addr().expect("probe addr").port()
        };
        let port_a = pick_port();
        let port_b = pick_port();
        let mut port_c = pick_port();
        while port_c == port_a || port_c == port_b {
            port_c = pick_port();
        }

        let mut row_a = fixture(
            "live-a",
            "RoutedA",
            "socks5",
            json!({"type": "socks5", "server": "127.0.0.1", "server_port": socks_port}),
            "127.0.0.1",
            port_a,
        );
        row_a.preset_id = None;
        let mut row_b = fixture(
            "live-b",
            "PinnedB",
            "socks5",
            json!({"type": "socks5", "server": "127.0.0.1", "server_port": socks_port}),
            "127.0.0.1",
            port_b,
        );
        row_b.preset_id = Some(crate::preset::GLOBAL_PRESET_PROXY_ALL_ID.to_string());
        let mut row_c = fixture(
            "live-c",
            "RouteOverrideC",
            "socks5",
            json!({"type": "socks5", "server": "127.0.0.1", "server_port": socks_port}),
            "127.0.0.1",
            port_c,
        );
        row_c.preset_id = Some("live-route-local".to_string());

        let custom_presets = HashMap::from([(
            "live-route-local".to_string(),
            vec![json!({"action": "route", "ip_cidr": ["127.0.0.1/32"]})],
        )]);

        let generated = generate_mihomo_config_with_presets(
            &[row_a, row_b, row_c],
            &custom_presets,
            crate::preset::GLOBAL_PRESET_BYPASS_LAN_ID,
        )
        .expect("live preset config generates");
        let mut doc = generated.value();
        // Enable info logging on the test instance so mihomo logs the matched rule and proxy.
        doc["log-level"] = json!("info");

        let temp_dir = std::env::temp_dir().join(format!(
            "manyproxy-m9-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("temp dir creates");
        let cfg_path = temp_dir.join("config.json");
        std::fs::write(&cfg_path, serde_json::to_string(&doc).expect("serializes"))
            .expect("config writes");

        let mut child = std::process::Command::new(&binary)
            .arg("-d")
            .arg(&temp_dir)
            .arg("-f")
            .arg(&cfg_path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("mihomo spawns");

        let stdout = child.stdout.take().expect("stdout pipe");
        let stderr = child.stderr.take().expect("stderr pipe");
        let log_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let spawn_reader = |reader: Box<dyn std::io::Read + Send>,
                            sink: Arc<Mutex<Vec<String>>>| {
            std::thread::spawn(move || {
                use std::io::BufRead as _;
                let buf = std::io::BufReader::new(reader);
                for line in buf.lines().map_while(Result::ok) {
                    if let Ok(mut guard) = sink.lock() {
                        guard.push(line);
                    }
                }
            });
        };
        spawn_reader(Box::new(stdout), Arc::clone(&log_lines));
        spawn_reader(Box::new(stderr), Arc::clone(&log_lines));

        let wait_deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < wait_deadline {
            let ready = log_lines
                .lock()
                .map(|lines| {
                    lines
                        .iter()
                        .any(|line| line.contains("Initial configuration complete"))
                })
                .unwrap_or(false);
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        // 1. Port A (BypassLan) -> 127.0.0.1:target_port (matches BypassLan DIRECT, hits target directly).
        // 2. Port B (ProxyAll)  -> 127.0.0.1:target_port (pinned to out-live-b, hits socks_trap, never DIRECT).
        // 3. Port C (route 127.0.0.1/32) -> 127.0.0.1:target_port (matches route rule -> out-live-c, hits socks_trap, never DIRECT).
        // 4. Port A (BypassLan) -> 192.0.2.1:80 (RFC 5737 non-private IP: misses BypassLan, hits terminal IN-PORT -> out-live-a via socks_trap, never DIRECT).
        let requests: [(u16, &str, &str); 4] = [
            (port_a, "127.0.0.1", "http"),
            (port_b, "127.0.0.1", "http"),
            (port_c, "127.0.0.1", "http"),
            (port_a, "192.0.2.1", "connect"),
        ];
        for (port, host, mode) in requests {
            let mut stream = TcpStream::connect(("127.0.0.1", port))
                .unwrap_or_else(|err| panic!("connect to mixed port {port}: {err}"));
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let req = if mode == "http" {
                format!(
                    "GET http://{host}:{target_port}/ping HTTP/1.1\r\nHost: {host}:{target_port}\r\nConnection: close\r\n\r\n"
                )
            } else {
                format!("CONNECT {host}:80 HTTP/1.1\r\nHost: {host}:80\r\n\r\n")
            };
            let _ = stream.write_all(req.as_bytes());
            let mut response = Vec::new();
            let _ = stream.read_to_end(&mut response);
            let _ = stream.shutdown(Shutdown::Both);
        }

        let log_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < log_deadline {
            let done = log_lines
                .lock()
                .map(|lines| lines.iter().filter(|line| line.contains("using ")).count() >= 4)
                .unwrap_or(false);
            if done {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&temp_dir);

        let direct_hits = target_thread.join().expect("target thread joins");
        let socks_targets = socks_thread.join().expect("socks thread joins");

        assert_eq!(
            direct_hits, 1,
            "only port A (BypassLan) dials 127.0.0.1:{target_port} directly; ports B/C/A-unmatched must never hit target directly"
        );
        assert!(
            socks_targets.contains(&format!("127.0.0.1:{target_port}")),
            "socks5 trap must observe proxied dials to 127.0.0.1:{target_port}, got {socks_targets:?}"
        );
        assert!(
            socks_targets.contains(&"192.0.2.1:80".to_string()),
            "port A unmatched destination 192.0.2.1:80 must dial out-live-a via socks5 trap (never DIRECT), got {socks_targets:?}"
        );

        let lines = log_lines.lock().expect("log lock").clone();
        let target_needle = format!("127.0.0.1:{target_port}");
        let has_a_direct = lines.iter().any(|line| {
            line.contains(&target_needle) && line.contains("DIRECT") && line.contains("127.0.0.0/8")
        });
        let has_b_out = lines.iter().any(|line| {
            line.contains(&target_needle)
                && line.contains("using out-live-b")
                && !line.contains("DIRECT")
        });
        let has_c_out = lines.iter().any(|line| {
            line.contains(&target_needle)
                && line.contains("match ")
                && line.contains("using out-live-c")
                && line.contains("127.0.0.1/32")
                && !line.contains("DIRECT")
        });
        let has_a_unmatched_out = lines.iter().any(|line| {
            line.contains("192.0.2.1:80")
                && line.contains(&format!("InPort({port_a})"))
                && line.contains("using out-live-a")
                && !line.contains("DIRECT")
        });
        assert!(
            has_a_direct,
            "port A ({port_a}) must match BypassLan DIRECT; logs: {lines:?}"
        );
        assert!(
            has_b_out,
            "port B ({port_b}) must dial PinnedB (out-live-b) without leaking to DIRECT; logs: {lines:?}"
        );
        assert!(
            has_c_out,
            "port C ({port_c}) must match route rule and dial RouteOverrideC (out-live-c) without leaking to DIRECT; logs: {lines:?}"
        );
        assert!(
            has_a_unmatched_out,
            "port A ({port_a}) non-matching 192.0.2.1:80 must dial RoutedA (out-live-a) without leaking to DIRECT; logs: {lines:?}"
        );
    }

    #[test]
    fn vmess_header_type_none_http_and_incompatible_networks() {
        let none_row = fixture(
            "vm-none",
            "VMess None",
            "vmess",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "alter_id": "0", "security": "auto", "tls": true, "sni": "example.com",
                   "network": "tcp", "header_type": "none", "skip-cert-verify": true}),
            "127.0.0.1",
            21701,
        );
        let plan = validate_activation(std::slice::from_ref(&none_row))
            .expect("vmess header_type=none passes validate_activation");
        assert!(plan.warnings.is_empty(), "no warnings: {:?}", plan.warnings);
        let generated = generate(std::slice::from_ref(&none_row))
            .expect("vmess header_type=none generates cleanly");
        let node = &generated.value()["proxies"][0];
        assert!(node.get("network").is_none(), "clean TCP: {node}");
        assert!(node.get("http-opts").is_none(), "no http-opts: {node}");
        assert_eq!(node["skip-cert-verify"], json!(true));

        let http_row = fixture(
            "vm-http",
            "VMess HTTP Obfs",
            "vmess",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "alter_id": "0", "security": "auto", "network": "tcp",
                   "header_type": "http", "host": "cdn.example.com", "path": "/req"}),
            "127.0.0.1",
            21702,
        );
        let generated = generate(std::slice::from_ref(&http_row))
            .expect("vmess header_type=http promotes to network=http");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["network"], json!("http"));
        assert_eq!(
            node["http-opts"],
            json!({"path": ["/req"], "headers": {"Host": ["cdn.example.com"]}})
        );

        for net in ["ws", "grpc", "kcp", "quic"] {
            let bad = fixture(
                &format!("vm-bad-{net}"),
                "VMess Bad Header",
                "vmess",
                json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                       "network": net, "header_type": "http"}),
                "127.0.0.1",
                21703,
            );
            let err = generate(std::slice::from_ref(&bad))
                .expect_err("header_type=http on non-tcp network must fail loudly");
            let text = err.to_string();
            assert!(
                text.contains("VMess Bad Header") && !text.contains("out-vm-bad-"),
                "diagnostic names display_name, not out-<id>: {text}"
            );
            assert!(
                text.contains("header_type") && text.contains(net),
                "names header_type and incompatible network {net}: {text}"
            );
        }
    }

    #[test]
    fn h2_and_http_transports_emit_mihomo_opts_shapes() {
        let h2_row = fixture(
            "vm-h2",
            "VMess H2",
            "vmess",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "tls": true, "sni": "h2.example.com", "network": "h2",
                   "host": "h2.example.com", "path": "/stream"}),
            "127.0.0.1",
            21704,
        );
        let generated = generate(std::slice::from_ref(&h2_row)).expect("h2 generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["network"], json!("h2"));
        assert_eq!(
            node["h2-opts"],
            json!({"path": "/stream", "host": ["h2.example.com"]})
        );
        assert!(node.get("http-opts").is_none(), "h2 uses h2-opts: {node}");

        let http_row = fixture(
            "vl-http",
            "VLESS HTTP",
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "tls": true, "sni": "cdn.example.com", "network": "http",
                   "host": "cdn.example.com", "path": "/api"}),
            "127.0.0.1",
            21705,
        );
        let generated = generate(std::slice::from_ref(&http_row)).expect("http generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["network"], json!("http"));
        assert_eq!(
            node["http-opts"],
            json!({"path": ["/api"], "headers": {"Host": ["cdn.example.com"]}})
        );
        assert!(
            node["http-opts"].get("host").is_none(),
            "http-opts uses headers.Host, not host: {node}"
        );
    }

    #[test]
    fn share_link_aliases_and_tracking_params_start_cleanly() {
        let vless = crate::import::parse_link(&format!(
            "vless://{T08_UUID}@198.51.100.9:443?security=tls&sni=example.com&packetEncoding=xudp&type=ws&ed=2048&foo=bar&remarks=x&utm_source=y#Tracked"
        ))
        .expect("vless share link parses");
        let row = fixture(
            "vl-track",
            &vless.name,
            &vless.protocol,
            serde_json::from_str(&vless.params).expect("params json"),
            "127.0.0.1",
            21706,
        );
        validate_activation(std::slice::from_ref(&row))
            .expect("tracked share link passes validate_activation");
        let generated =
            generate(std::slice::from_ref(&row)).expect("tracked share link generates cleanly");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["packet-encoding"], json!("xudp"));
        assert_eq!(node["ws-opts"]["max-early-data"], json!(2048));
        assert_eq!(
            node["ws-opts"]["early-data-header-name"],
            json!("Sec-WebSocket-Protocol")
        );

        let ss_uot = fixture(
            "ss-uot",
            "SS UoT",
            "shadowsocks",
            json!({"server": "198.51.100.9", "server_port": 8388,
                   "method": "aes-128-gcm", "password": "pw", "udp_over_tcp": true}),
            "127.0.0.1",
            21707,
        );
        let generated = generate(std::slice::from_ref(&ss_uot)).expect("ss uot generates");
        assert_eq!(generated.value()["proxies"][0]["udp-over-tcp"], json!(true));

        let snell = fixture(
            "sn-obfs",
            "Snell Obfs",
            "snell",
            json!({"server": "198.51.100.9", "server_port": 8388, "psk": "secret",
                   "version": "4", "obfs_mode": "http", "obfs_host": "cdn.example.com", "reuse": "true"}),
            "127.0.0.1",
            21708,
        );
        let generated = generate(std::slice::from_ref(&snell)).expect("snell obfs generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(
            node["obfs-opts"],
            json!({"mode": "http", "host": "cdn.example.com"})
        );
        assert_eq!(node["reuse"], json!(true));
    }

    #[test]
    fn diagnostic_errors_always_name_display_name_not_internal_tag() {
        let cases = [
            (
                "unmapped-key",
                "vless",
                json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID, "zzz-bogus": "1"}),
            ),
            (
                "bad-security",
                "vless",
                json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID, "security": "bogus"}),
            ),
            (
                "bad-network",
                "vless",
                json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID, "network": "kcp"}),
            ),
            (
                "bad-snell-version",
                "snell",
                json!({"server": "198.51.100.9", "server_port": 443, "psk": "pw", "version": "9"}),
            ),
        ];
        for (id, protocol, params) in cases {
            let row = fixture(id, "My Friendly Node", protocol, params, "127.0.0.1", 21709);
            let tag = format!("out-{id}");
            let act_err = validate_activation(std::slice::from_ref(&row))
                .expect_err("must fail validate_activation");
            assert!(
                act_err.to_string().contains("My Friendly Node")
                    && !act_err.to_string().contains(&tag),
                "{id} validate_activation leaked internal tag: {act_err}"
            );
            let gen_err =
                generate(std::slice::from_ref(&row)).expect_err("must fail generate_mihomo_config");
            assert!(
                gen_err.to_string().contains("My Friendly Node")
                    && !gen_err.to_string().contains(&tag),
                "{id} generate_mihomo_config leaked internal tag: {gen_err}"
            );
        }
    }

    #[test]
    fn share_link_reality_tuic_pinning_ws_ed_and_snell_v6() {
        let sha256_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let reality = crate::import::parse_link(&format!(
            "vless://{T08_UUID}@198.51.100.9:443?security=reality&sni=example.com&pbk=A3oRvoNAnsCtWItpFcR4nQ0VyJjEJhRq8yx6shbXSVo&sid=abcd&spx=%2F&support-x25519mlkem768=true&pcs={sha256_hex}#r"
        ))
        .expect("reality link parses");
        let r_params = serde_json::from_str::<serde_json::Value>(&reality.params).expect("json");
        assert!(r_params.get("spx").is_none(), "spx ignored at import");
        let r_row = fixture(
            "vl-reality",
            &reality.name,
            &reality.protocol,
            r_params,
            "127.0.0.1",
            21720,
        );
        let generated = generate(std::slice::from_ref(&r_row)).expect("reality generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["reality-opts"]["support-x25519mlkem768"], json!(true));
        assert_eq!(node["fingerprint"], json!(sha256_hex));

        let embedded_ed = fixture(
            "vl-ed",
            "Embedded Early Data",
            "vless",
            json!({"server": "198.51.100.9", "server_port": 443, "uuid": T08_UUID,
                   "network": "ws", "path": "/ws?ed=2048&keep=1", "host": "cdn.example.com"}),
            "127.0.0.1",
            21721,
        );
        let generated =
            generate(std::slice::from_ref(&embedded_ed)).expect("embedded ed generates");
        let ws_opts = &generated.value()["proxies"][0]["ws-opts"];
        assert_eq!(ws_opts["path"], json!("/ws?keep=1"));
        assert_eq!(ws_opts["max-early-data"], json!(2048));
        assert_eq!(
            ws_opts["early-data-header-name"],
            json!("Sec-WebSocket-Protocol")
        );

        let tuic = crate::import::parse_link(&format!(
            "tuic://{T08_UUID}:pw@198.51.100.9:443?security=tls&sni=example.com&disable_sni=1&allow_insecure=1#t"
        ))
        .expect("tuic link parses");
        let t_row = fixture(
            "tuic-1",
            &tuic.name,
            &tuic.protocol,
            serde_json::from_str(&tuic.params).expect("json"),
            "127.0.0.1",
            21722,
        );
        let generated = generate(std::slice::from_ref(&t_row)).expect("tuic generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["disable-sni"], json!(true));
        assert_eq!(node["skip-cert-verify"], json!(true));
        assert!(node.get("sni").is_none(), "disable_sni skips sni: {node}");

        let snell_v6 = fixture(
            "sn-v6",
            "Snell v6",
            "snell",
            json!({"server": "198.51.100.9", "server_port": 443, "psk": "secret",
                   "version": "6", "userkey": "uid-1", "reuse": "true", "mode": "unshaped"}),
            "127.0.0.1",
            21723,
        );
        let generated = generate(std::slice::from_ref(&snell_v6)).expect("snell v6 generates");
        let node = &generated.value()["proxies"][0];
        assert_eq!(node["version"], json!(6));
        assert_eq!(node["userkey"], json!("uid-1"));
        assert_eq!(node["reuse"], json!(true));
        assert_eq!(node["mode"], json!("unshaped"));
    }
}
