//! The guided protocol fields: one section per protocol, between the
//! Protocol rows and Advanced, built from core's fold tables.
//!
//! Belongs: the fields' own state (a [`TextEdit`] per guided field), the
//! sync that reads them back out of the JSON editor, and the folds that
//! write a guided edit into it. Not here: the server, the port and the one
//! credential (core's guided identity, `ConfigForm`'s own rows), the store
//! write, or the JSON editor itself, which stays the source of truth: every
//! guided edit folds into `params_raw` and every fold reads the section
//! states back out of it, so a hand edit in Advanced is never lost.
//!
//! The old form kept a draft per protocol and folded on save; this one
//! folds on every edit, so the JSON is whole at every instant and a test
//! reads one truth. The identity fields (uuid, password, private key,
//! auth, psk) never fold from here: the guided identity row folds them in
//! `ConfigForm::effective_params`, and a section fold passes them empty,
//! which core's `fold_text_aliases` refuses without change.

use std::collections::BTreeMap;

use manyproxy_core::{
    fold_amneziawg_into_params, fold_anytls_into_params, fold_chain_nodes_into_params,
    fold_dial_into_params, fold_http_into_params, fold_hysteria_into_params,
    fold_masque_into_params, fold_mux_into_params, fold_naive_into_params,
    fold_shadowsocks_inner_into_params, fold_shadowtls_into_params, fold_snell_into_params,
    fold_socks_into_params, fold_ssh_into_params, fold_tailscale_into_params,
    fold_tls_forced_into_params, fold_tls_optional_into_params, fold_tls_vmess_into_params,
    fold_transport_into_params, fold_trojan_inner_into_params, fold_tuic_into_params,
    fold_vless_inner_into_params, fold_vmess_inner_into_params, fold_wireguard_into_params,
    fold_xray_into_params, guided_prefill_bool, guided_prefill_value, vmess_cipher_value,
    vmess_tls_enabled, AmneziaFold, AnytlsFold, DialFold, HttpFold, HysteriaFold, MasqueFold,
    MuxFold, NaiveFold, ShadowTlsFold, SnellFold, SocksFold, SshFold, TailscaleFold, TlsForcedFold,
    TlsOptionalFold, TransportFold, TuicFold, WireguardFold, XrayFold, AWG_VERSIONS, HY_AUTH_TYPES,
    NAIVE_CC_MODES, SHADOWTLS_VERSIONS, SNELL_VERSIONS, SOCKS_VERSIONS, SS_METHODS, TUIC_CC_MODES,
    TUIC_RELAY_MODES, VMESS_CIPHERS, XRAY_FLOWS, XRAY_MUX_MODES, XRAY_NETWORKS,
};
use rune::{col, row, text, El, TextEdit, Tx};
use rune_kit::{
    Button, ButtonVariant, Collapsible, Combobox, ComboboxOption, ComboboxState, ControlSize, Kit,
    Switch,
};

use crate::dialog::{dialog_field, field_control, labelled_input, labelled_masked_input};
use crate::i18n::text_named;
use crate::t;

/// The section's own state: a draft per guided field, read back out of the
/// JSON on every protocol change and after every fold.
#[derive(Default)]
pub struct Sections {
    /// The shared stream/TLS/mux/dial details, folded shut like Advanced.
    pub details_open: bool,
    /// The protocol the state was last read for; a change re-syncs.
    synced_for: String,
    /// The JSON the state was last read from: a hand edit in Advanced
    /// re-syncs too.
    synced_json: String,
    /// Every guided field, by its section field id. `new` pre-creates one
    /// per id, so a control's accessor is always total.
    pub(crate) fields: BTreeMap<&'static str, TextEdit>,
    /// Every guided switch.
    flags: BTreeMap<&'static str, bool>,
    /// Every guided select, by the value's own words.
    choices: BTreeMap<&'static str, String>,
    /// Every guided select's own picker state.
    pickers: BTreeMap<&'static str, ComboboxState>,
    /// The chain hop picker's chosen row id, until it lands.
    hop_pick: ComboboxState,
    /// The row id the hop picker holds, until it lands.
    pub hop_pick_value: String,
}

/// The section's own field ids, one table so a test reads them by name.
pub mod field {
    pub const VLESS_FLOW: &str = "vless_flow";
    pub const VLESS_ENCODING: &str = "vless_encoding";
    pub const VMESS_AID: &str = "vmess_aid";
    pub const VMESS_CIPHER: &str = "vmess_cipher";
    pub const VMESS_ENCODING: &str = "vmess_encoding";
    pub const SS_METHOD: &str = "ss_method";
    pub const SS_PLUGIN: &str = "ss_plugin";
    pub const SS_PLUGIN_OPTS: &str = "ss_plugin_opts";
    pub const SS_UOT: &str = "ss_uot";
    pub const HY_SERVER_PORTS: &str = "hy_server_ports";
    pub const HY_HOP_INTERVAL: &str = "hy_hop_interval";
    pub const HY_UP: &str = "hy_up";
    pub const HY_DOWN: &str = "hy_down";
    pub const HY_OBFS: &str = "hy_obfs";
    pub const HY_AUTH_TYPE: &str = "hy_auth_type";
    pub const HY_RECV_CONN: &str = "hy_recv_conn";
    pub const HY_RECV_WINDOW: &str = "hy_recv_window";
    pub const HY_DISABLE_MTU: &str = "hy_disable_mtu";
    pub const TUIC_CC: &str = "tuic_cc";
    pub const TUIC_RELAY: &str = "tuic_relay";
    pub const TUIC_UOT: &str = "tuic_uot";
    pub const TUIC_ZERO_RTT: &str = "tuic_zero_rtt";
    pub const TUIC_HEARTBEAT: &str = "tuic_heartbeat";
    pub const SOCKS_VERSION: &str = "socks_version";
    pub const SOCKS_USERNAME: &str = "socks_username";
    pub const SOCKS_PASSWORD: &str = "socks_password";
    pub const SOCKS_NETWORK: &str = "socks_network";
    pub const SOCKS_UOT: &str = "socks_uot";
    pub const HTTP_USERNAME: &str = "http_username";
    pub const HTTP_PASSWORD: &str = "http_password";
    pub const HTTP_PATH: &str = "http_path";
    pub const HTTP_HEADERS: &str = "http_headers";
    pub const ANYTLS_INTERVAL: &str = "anytls_interval";
    pub const ANYTLS_TIMEOUT: &str = "anytls_timeout";
    pub const ANYTLS_MIN: &str = "anytls_min";
    pub const NAIVE_USERNAME: &str = "naive_username";
    pub const NAIVE_UOT: &str = "naive_uot";
    pub const NAIVE_QUIC: &str = "naive_quic";
    pub const NAIVE_CC: &str = "naive_cc";
    pub const SSH_USER: &str = "ssh_user";
    pub const SSH_KEY_PATH: &str = "ssh_key_path";
    pub const SSH_KEY_PASS: &str = "ssh_key_pass";
    pub const SSH_HOST_KEY: &str = "ssh_host_key";
    pub const SSH_HOST_KEY_ALGS: &str = "ssh_host_key_algs";
    pub const SSH_CLIENT_VERSION: &str = "ssh_client_version";
    pub const SNELL_VERSION: &str = "snell_version";
    pub const SNELL_OBFS_MODE: &str = "snell_obfs_mode";
    pub const SNELL_OBFS_HOST: &str = "snell_obfs_host";
    pub const SNELL_USERKEY: &str = "snell_userkey";
    pub const SNELL_REUSE: &str = "snell_reuse";
    pub const SNELL_NETWORK: &str = "snell_network";
    pub const SNELL_MODE: &str = "snell_mode";
    pub const SHADOWTLS_VERSION: &str = "shadowtls_version";
    pub const ST_PASSWORD: &str = "st_password";
    pub const WG_PUBLIC_KEY: &str = "wg_public_key";
    pub const WG_PRE_SHARED_KEY: &str = "wg_pre_shared_key";
    pub const WG_RESERVED: &str = "wg_reserved";
    pub const WG_KEEPALIVE: &str = "wg_keepalive";
    pub const WG_LOCAL_ADDR: &str = "wg_local_addr";
    pub const WG_DNS: &str = "wg_dns";
    pub const WG_MTU: &str = "wg_mtu";
    pub const WG_WORKERS: &str = "wg_workers";
    pub const WG_SYS_IFC: &str = "wg_sys_ifc";
    pub const TS_HOSTNAME: &str = "ts_hostname";
    pub const TS_CONTROL_URL: &str = "ts_control_url";
    pub const TS_EPHEMERAL: &str = "ts_ephemeral";
    pub const MQ_PUBLIC_KEY: &str = "mq_public_key";
    pub const MQ_ADDRESS: &str = "mq_address";
    pub const MQ_SNI: &str = "mq_sni";
    pub const MQ_INSECURE: &str = "mq_insecure";
    pub const MQ_MTU: &str = "mq_mtu";
    pub const AWG_ENABLE: &str = "awg_enable";
    pub const AWG_VERSION: &str = "awg_version";
    pub const AWG_JC: &str = "awg_jc";
    pub const AWG_JMIN: &str = "awg_jmin";
    pub const AWG_JMAX: &str = "awg_jmax";
    pub const AWG_S1: &str = "awg_s1";
    pub const AWG_S2: &str = "awg_s2";
    pub const AWG_S3: &str = "awg_s3";
    pub const AWG_S4: &str = "awg_s4";
    pub const AWG_H1: &str = "awg_h1";
    pub const AWG_H2: &str = "awg_h2";
    pub const AWG_H3: &str = "awg_h3";
    pub const AWG_H4: &str = "awg_h4";
    pub const AWG_I1: &str = "awg_i1";
    pub const AWG_I2: &str = "awg_i2";
    pub const AWG_I3: &str = "awg_i3";
    pub const AWG_I4: &str = "awg_i4";
    pub const AWG_I5: &str = "awg_i5";
    pub const AWG_HPK: &str = "awg_hpk";
    pub const AWG_PAD: &str = "awg_pad";
    pub const AWG_REKEY_AFTER: &str = "awg_rekey_after";
    pub const AWG_REKEY_TIMEOUT: &str = "awg_rekey_timeout";
    pub const AWG_REJECT_AFTER: &str = "awg_reject_after";
    pub const AWG_KEEPALIVE_TIMEOUT: &str = "awg_keepalive_timeout";
    pub const AWG_MAX_HANDSHAKE: &str = "awg_max_handshake";
    pub const AWG_TRAILERS: &str = "awg_trailers";
    pub const AWG_COOKIES: &str = "awg_cookies";
    pub const XRAY_ENCRYPTION: &str = "xray_encryption";
    pub const XRAY_FLOW: &str = "xray_flow";
    pub const XRAY_SNI: &str = "xray_sni";
    pub const XRAY_FP: &str = "xray_fp";
    pub const XRAY_ALPN: &str = "xray_alpn";
    pub const XRAY_PBK: &str = "xray_pbk";
    pub const XRAY_SID: &str = "xray_sid";
    pub const XRAY_SPIDERX: &str = "xray_spiderx";
    pub const XRAY_NETWORK: &str = "xray_network";
    pub const XRAY_MODE: &str = "xray_mode";
    pub const XRAY_MUX: &str = "xray_mux";
    pub const S1_NETWORK: &str = "s1_network";
    pub const S1_PATH: &str = "s1_path";
    pub const S1_HOST: &str = "s1_host";
    pub const S1_METHOD: &str = "s1_method";
    pub const S1_SERVICE_NAME: &str = "s1_service_name";
    pub const S2_ENABLE: &str = "s2_enable";
    pub const S2_SNI: &str = "s2_sni";
    pub const S2_ALPN: &str = "s2_alpn";
    pub const S2_FP: &str = "s2_fp";
    pub const S2_INSECURE: &str = "s2_insecure";
    pub const S2_PBK: &str = "s2_pbk";
    pub const S2_SID: &str = "s2_sid";
    pub const S3_MODE: &str = "s3_mode";
    pub const S3_BRUTAL: &str = "s3_brutal";
    pub const S3_UP: &str = "s3_up";
    pub const S3_DOWN: &str = "s3_down";
    pub const S4_REUSE: &str = "s4_reuse";
    pub const S4_FASTOPEN: &str = "s4_fastopen";
    pub const S4_FRAGMENT: &str = "s4_fragment";
    pub const S4_MULTIPATH: &str = "s4_multipath";
    pub const S4_TIMEOUT: &str = "s4_timeout";
    pub const S4_BIND: &str = "s4_bind";
    pub const S4_INET4: &str = "s4_inet4";
    pub const S4_INET6: &str = "s4_inet6";
}

/// Every field id, so `new` pre-creates them all and a control's accessor
/// is total.
const ALL_FIELDS: &[&str] = &[
    field::VLESS_FLOW,
    field::VLESS_ENCODING,
    field::VMESS_AID,
    field::VMESS_CIPHER,
    field::VMESS_ENCODING,
    field::SS_METHOD,
    field::SS_PLUGIN,
    field::SS_PLUGIN_OPTS,
    field::HY_SERVER_PORTS,
    field::HY_HOP_INTERVAL,
    field::HY_UP,
    field::HY_DOWN,
    field::HY_OBFS,
    field::HY_AUTH_TYPE,
    field::HY_RECV_CONN,
    field::HY_RECV_WINDOW,
    field::TUIC_CC,
    field::TUIC_RELAY,
    field::TUIC_HEARTBEAT,
    field::SOCKS_VERSION,
    field::SOCKS_USERNAME,
    field::SOCKS_PASSWORD,
    field::SOCKS_NETWORK,
    field::HTTP_USERNAME,
    field::HTTP_PASSWORD,
    field::HTTP_PATH,
    field::HTTP_HEADERS,
    field::ANYTLS_INTERVAL,
    field::ANYTLS_TIMEOUT,
    field::ANYTLS_MIN,
    field::NAIVE_USERNAME,
    field::NAIVE_CC,
    field::SSH_USER,
    field::SSH_KEY_PATH,
    field::SSH_KEY_PASS,
    field::SSH_HOST_KEY,
    field::SSH_HOST_KEY_ALGS,
    field::SSH_CLIENT_VERSION,
    field::SNELL_VERSION,
    field::SNELL_OBFS_MODE,
    field::SNELL_OBFS_HOST,
    field::SNELL_USERKEY,
    field::SNELL_NETWORK,
    field::SNELL_MODE,
    field::SHADOWTLS_VERSION,
    field::ST_PASSWORD,
    field::WG_PUBLIC_KEY,
    field::WG_PRE_SHARED_KEY,
    field::WG_RESERVED,
    field::WG_KEEPALIVE,
    field::WG_LOCAL_ADDR,
    field::WG_DNS,
    field::WG_MTU,
    field::WG_WORKERS,
    field::TS_HOSTNAME,
    field::TS_CONTROL_URL,
    field::MQ_PUBLIC_KEY,
    field::MQ_ADDRESS,
    field::MQ_SNI,
    field::MQ_MTU,
    field::AWG_VERSION,
    field::AWG_JC,
    field::AWG_JMIN,
    field::AWG_JMAX,
    field::AWG_S1,
    field::AWG_S2,
    field::AWG_S3,
    field::AWG_S4,
    field::AWG_H1,
    field::AWG_H2,
    field::AWG_H3,
    field::AWG_H4,
    field::AWG_I1,
    field::AWG_I2,
    field::AWG_I3,
    field::AWG_I4,
    field::AWG_I5,
    field::AWG_HPK,
    field::AWG_PAD,
    field::AWG_REKEY_AFTER,
    field::AWG_REKEY_TIMEOUT,
    field::AWG_REJECT_AFTER,
    field::AWG_KEEPALIVE_TIMEOUT,
    field::AWG_MAX_HANDSHAKE,
    field::XRAY_ENCRYPTION,
    field::XRAY_FLOW,
    field::XRAY_SNI,
    field::XRAY_FP,
    field::XRAY_ALPN,
    field::XRAY_PBK,
    field::XRAY_SID,
    field::XRAY_SPIDERX,
    field::XRAY_NETWORK,
    field::XRAY_MODE,
    field::XRAY_MUX,
    field::S1_NETWORK,
    field::S1_PATH,
    field::S1_HOST,
    field::S1_METHOD,
    field::S1_SERVICE_NAME,
    field::S2_SNI,
    field::S2_ALPN,
    field::S2_FP,
    field::S2_PBK,
    field::S2_SID,
    field::S3_MODE,
    field::S3_UP,
    field::S3_DOWN,
    field::S4_TIMEOUT,
    field::S4_BIND,
    field::S4_INET4,
    field::S4_INET6,
];

/// Every switch id.
const ALL_FLAGS: &[&str] = &[
    field::SS_UOT,
    field::HY_DISABLE_MTU,
    field::TUIC_UOT,
    field::TUIC_ZERO_RTT,
    field::SOCKS_UOT,
    field::NAIVE_UOT,
    field::NAIVE_QUIC,
    field::SNELL_REUSE,
    field::WG_SYS_IFC,
    field::TS_EPHEMERAL,
    field::MQ_INSECURE,
    field::AWG_ENABLE,
    field::AWG_TRAILERS,
    field::AWG_COOKIES,
    field::S2_ENABLE,
    field::S2_INSECURE,
    field::S3_BRUTAL,
    field::S4_REUSE,
    field::S4_FASTOPEN,
    field::S4_FRAGMENT,
    field::S4_MULTIPATH,
];

/// Every select id.
const ALL_CHOICES: &[&str] = &[
    field::VLESS_FLOW,
    field::VLESS_ENCODING,
    field::VMESS_CIPHER,
    field::VMESS_ENCODING,
    field::SS_METHOD,
    field::SS_PLUGIN,
    field::HY_AUTH_TYPE,
    field::TUIC_CC,
    field::TUIC_RELAY,
    field::SOCKS_VERSION,
    field::SOCKS_NETWORK,
    field::NAIVE_CC,
    field::SNELL_VERSION,
    field::SHADOWTLS_VERSION,
    field::AWG_VERSION,
    field::XRAY_FLOW,
    field::XRAY_FP,
    field::XRAY_NETWORK,
    field::XRAY_MUX,
    field::S1_NETWORK,
    field::S2_FP,
    field::S3_MODE,
];

impl Sections {
    /// A state with every field, switch and picker pre-created, so any
    /// protocol's controls bind to something that exists.
    pub fn new() -> Sections {
        let mut sections = Sections::default();
        for key in ALL_FIELDS {
            sections.fields.insert(key, TextEdit::new(""));
        }
        for key in ALL_FLAGS {
            sections.flags.insert(key, false);
        }
        for key in ALL_CHOICES {
            sections.choices.insert(key, String::new());
            sections.pickers.insert(key, ComboboxState::default());
        }
        sections
    }

    /// The text of one field, blank when the field has none.
    pub fn text(&self, key: &str) -> String {
        self.fields
            .get(key)
            .map(|edit| edit.text.clone())
            .unwrap_or_default()
    }

    /// The flag of one switch, off when the switch is not one this
    /// protocol names.
    pub fn flag(&self, key: &str) -> bool {
        self.flags.get(key).copied().unwrap_or(false)
    }

    /// The choice of one select, blank when it is not one this protocol
    /// names.
    pub fn choice(&self, key: &str) -> String {
        self.choices.get(key).cloned().unwrap_or_default()
    }

    /// The row id the hop picker holds, until it lands.
    pub fn hop_pick(&self) -> &str {
        &self.hop_pick_value
    }

    /// Whether the protocol's section has anything to show.
    pub fn has_section(protocol: &str) -> bool {
        matches!(
            protocol.trim(),
            "vless"
                | "vmess"
                | "trojan"
                | "shadowsocks"
                | "hysteria"
                | "hysteria2"
                | "tuic"
                | "socks"
                | "http"
                | "https"
                | "anytls"
                | "naive"
                | "ssh"
                | "snell"
                | "shadowtls"
                | "wireguard"
                | "amneziawg"
                | "tailscale"
                | "masque"
                | "xray"
                | "chain"
        )
    }

    /// Which shared sections a protocol's editor carries, as the old form's
    /// panel gates did.
    pub fn plan(protocol: &str) -> Plan {
        let canonical = protocol.trim();
        Plan {
            transport: matches!(canonical, "vless" | "vmess" | "trojan"),
            tls: matches!(canonical, "vless" | "vmess" | "trojan" | "http" | "https"),
            tls_forced: matches!(
                canonical,
                "hysteria" | "hysteria2" | "tuic" | "anytls" | "naive" | "shadowtls"
            ),
            mux: matches!(canonical, "vless" | "vmess" | "trojan" | "shadowsocks"),
            dial: matches!(
                canonical,
                "vless"
                    | "vmess"
                    | "trojan"
                    | "shadowsocks"
                    | "wireguard"
                    | "amneziawg"
                    | "hysteria"
                    | "hysteria2"
                    | "tuic"
                    | "socks"
                    | "http"
                    | "https"
                    | "anytls"
                    | "naive"
                    | "ssh"
                    | "snell"
                    | "shadowtls"
            ),
        }
    }

    /// Whether any shared section shows for the protocol.
    pub fn has_details(protocol: &str) -> bool {
        Self::plan(protocol).any()
    }

    /// Re-reads every field out of `params_raw`. Called on a protocol
    /// change and after every fold, so a hand edit in the Advanced JSON is
    /// never clobbered by the section's own stale text.
    pub fn sync(&mut self, protocol: &str, params_raw: &str) {
        self.synced_for = protocol.to_owned();
        self.synced_json = params_raw.to_owned();

        let put = |this: &mut Self, key: &'static str, value: String| {
            // A select reads its value from `choices`, not from the field's
            // text: both are written, so a fold and a re-read agree.
            if this.choices.contains_key(key) {
                this.choices.insert(key, value.clone());
            }
            let edit = this.fields.entry(key).or_insert_with(|| TextEdit::new(""));
            if edit.text != value {
                edit.replace_text(value);
            }
        };
        let flag = |this: &mut Self, key: &'static str, on: bool| {
            this.flags.insert(key, on);
        };

        match protocol {
            "vless" => {
                put(
                    self,
                    field::VLESS_FLOW,
                    guided_prefill_value(params_raw, &["flow"]),
                );
                put(
                    self,
                    field::VLESS_ENCODING,
                    guided_prefill_value(params_raw, &["packet_encoding", "packetEncoding"]),
                );
            }
            "vmess" => {
                put(
                    self,
                    field::VMESS_AID,
                    guided_prefill_value(params_raw, &["alter_id", "aid"]),
                );
                put(self, field::VMESS_CIPHER, vmess_cipher_value(params_raw));
                put(
                    self,
                    field::VMESS_ENCODING,
                    guided_prefill_value(params_raw, &["packet_encoding", "packetEncoding"]),
                );
            }
            "shadowsocks" => {
                put(
                    self,
                    field::SS_METHOD,
                    guided_prefill_value(params_raw, &["method"]),
                );
                put(
                    self,
                    field::SS_PLUGIN,
                    guided_prefill_value(params_raw, &["plugin"]),
                );
                put(
                    self,
                    field::SS_PLUGIN_OPTS,
                    guided_prefill_value(params_raw, &["plugin_opts", "plugin-opts", "pluginOpts"]),
                );
                flag(
                    self,
                    field::SS_UOT,
                    guided_prefill_bool(params_raw, &["udp_over_tcp", "uot"]),
                );
            }
            "hysteria2" | "hysteria" => {
                put(
                    self,
                    field::HY_SERVER_PORTS,
                    guided_prefill_value(params_raw, &["server_ports"]),
                );
                put(
                    self,
                    field::HY_HOP_INTERVAL,
                    guided_prefill_value(params_raw, &["hop_interval"]),
                );
                put(
                    self,
                    field::HY_UP,
                    guided_prefill_value(params_raw, &["up", "up_mbps", "upmbps"]),
                );
                put(
                    self,
                    field::HY_DOWN,
                    guided_prefill_value(params_raw, &["down", "down_mbps", "downmbps"]),
                );
                put(
                    self,
                    field::HY_OBFS,
                    guided_prefill_value(params_raw, &["obfs"]),
                );
                put(
                    self,
                    field::HY_AUTH_TYPE,
                    guided_prefill_value(params_raw, &["auth_type"]),
                );
                put(
                    self,
                    field::HY_RECV_CONN,
                    guided_prefill_value(params_raw, &["recv_window_conn"]),
                );
                put(
                    self,
                    field::HY_RECV_WINDOW,
                    guided_prefill_value(params_raw, &["recv_window"]),
                );
                flag(
                    self,
                    field::HY_DISABLE_MTU,
                    guided_prefill_bool(params_raw, &["disable_mtu_discovery"]),
                );
            }
            "tuic" => {
                put(
                    self,
                    field::TUIC_CC,
                    guided_prefill_value(params_raw, &["congestion_control"]),
                );
                put(
                    self,
                    field::TUIC_RELAY,
                    guided_prefill_value(params_raw, &["udp_relay_mode"]),
                );
                flag(
                    self,
                    field::TUIC_UOT,
                    guided_prefill_bool(params_raw, &["udp_over_stream"]),
                );
                flag(
                    self,
                    field::TUIC_ZERO_RTT,
                    guided_prefill_bool(params_raw, &["zero_rtt_handshake", "zero_rtt"]),
                );
                put(
                    self,
                    field::TUIC_HEARTBEAT,
                    guided_prefill_value(params_raw, &["heartbeat"]),
                );
            }
            "socks" => {
                put(
                    self,
                    field::SOCKS_VERSION,
                    guided_prefill_value(params_raw, &["version"]),
                );
                put(
                    self,
                    field::SOCKS_USERNAME,
                    guided_prefill_value(params_raw, &["username"]),
                );
                put(
                    self,
                    field::SOCKS_PASSWORD,
                    guided_prefill_value(params_raw, &["password"]),
                );
                put(
                    self,
                    field::SOCKS_NETWORK,
                    guided_prefill_value(params_raw, &["network"]),
                );
                flag(
                    self,
                    field::SOCKS_UOT,
                    guided_prefill_bool(params_raw, &["udp_over_tcp", "uot"]),
                );
            }
            "http" | "https" => {
                put(
                    self,
                    field::HTTP_USERNAME,
                    guided_prefill_value(params_raw, &["username"]),
                );
                put(
                    self,
                    field::HTTP_PASSWORD,
                    guided_prefill_value(params_raw, &["password"]),
                );
                put(
                    self,
                    field::HTTP_PATH,
                    guided_prefill_value(params_raw, &["path"]),
                );
                put(
                    self,
                    field::HTTP_HEADERS,
                    guided_prefill_value(params_raw, &["headers"]),
                );
            }
            "anytls" => {
                put(
                    self,
                    field::ANYTLS_INTERVAL,
                    guided_prefill_value(params_raw, &["idle_session_check_interval", "interval"]),
                );
                put(
                    self,
                    field::ANYTLS_TIMEOUT,
                    guided_prefill_value(params_raw, &["idle_session_timeout", "timeout"]),
                );
                put(
                    self,
                    field::ANYTLS_MIN,
                    guided_prefill_value(params_raw, &["min_idle_session"]),
                );
            }
            "naive" => {
                put(
                    self,
                    field::NAIVE_USERNAME,
                    guided_prefill_value(params_raw, &["username"]),
                );
                flag(
                    self,
                    field::NAIVE_UOT,
                    guided_prefill_bool(params_raw, &["udp_over_tcp", "uot"]),
                );
                flag(
                    self,
                    field::NAIVE_QUIC,
                    guided_prefill_bool(params_raw, &["quic"]),
                );
                put(
                    self,
                    field::NAIVE_CC,
                    guided_prefill_value(
                        params_raw,
                        &["quic_congestion_control", "congestion_control"],
                    ),
                );
            }
            "ssh" => {
                put(
                    self,
                    field::SSH_USER,
                    guided_prefill_value(params_raw, &["user", "username"]),
                );
                put(
                    self,
                    field::SSH_KEY_PATH,
                    guided_prefill_value(params_raw, &["private_key_path"]),
                );
                put(
                    self,
                    field::SSH_KEY_PASS,
                    guided_prefill_value(
                        params_raw,
                        &["private_key_passphrase", "private_key_pass"],
                    ),
                );
                put(
                    self,
                    field::SSH_HOST_KEY,
                    guided_prefill_value(params_raw, &["host_key"]),
                );
                put(
                    self,
                    field::SSH_HOST_KEY_ALGS,
                    guided_prefill_value(params_raw, &["host_key_algorithms"]),
                );
                put(
                    self,
                    field::SSH_CLIENT_VERSION,
                    guided_prefill_value(params_raw, &["client_version"]),
                );
            }
            "snell" => {
                put(
                    self,
                    field::SNELL_VERSION,
                    guided_prefill_value(params_raw, &["version"]),
                );
                put(
                    self,
                    field::SNELL_OBFS_MODE,
                    guided_prefill_value(params_raw, &["obfs_mode", "obfs"]),
                );
                put(
                    self,
                    field::SNELL_OBFS_HOST,
                    guided_prefill_value(params_raw, &["obfs_host", "obfs-host"]),
                );
                put(
                    self,
                    field::SNELL_USERKEY,
                    guided_prefill_value(params_raw, &["userkey"]),
                );
                flag(
                    self,
                    field::SNELL_REUSE,
                    guided_prefill_bool(params_raw, &["reuse"]),
                );
                put(
                    self,
                    field::SNELL_NETWORK,
                    guided_prefill_value(params_raw, &["network"]),
                );
                put(
                    self,
                    field::SNELL_MODE,
                    guided_prefill_value(params_raw, &["mode"]),
                );
            }
            "shadowtls" => {
                put(
                    self,
                    field::SHADOWTLS_VERSION,
                    guided_prefill_value(params_raw, &["version"]),
                );
                put(
                    self,
                    field::ST_PASSWORD,
                    guided_prefill_value(params_raw, &["password"]),
                );
            }
            "wireguard" | "amneziawg" => {
                put(
                    self,
                    field::WG_PUBLIC_KEY,
                    guided_prefill_value(params_raw, &["public_key", "publickey"]),
                );
                put(
                    self,
                    field::WG_PRE_SHARED_KEY,
                    guided_prefill_value(
                        params_raw,
                        &["pre_shared_key", "presharedkey", "preshared_key"],
                    ),
                );
                put(
                    self,
                    field::WG_RESERVED,
                    guided_prefill_value(params_raw, &["reserved"]),
                );
                put(
                    self,
                    field::WG_KEEPALIVE,
                    guided_prefill_value(
                        params_raw,
                        &["persistent_keepalive", "persistent_keepalive_interval"],
                    ),
                );
                put(
                    self,
                    field::WG_LOCAL_ADDR,
                    guided_prefill_value(params_raw, &["address", "local_address", "local_addr"]),
                );
                put(
                    self,
                    field::WG_DNS,
                    guided_prefill_value(params_raw, &["dns"]),
                );
                put(
                    self,
                    field::WG_MTU,
                    guided_prefill_value(params_raw, &["mtu"]),
                );
                put(
                    self,
                    field::WG_WORKERS,
                    guided_prefill_value(params_raw, &["workers"]),
                );
                flag(
                    self,
                    field::WG_SYS_IFC,
                    guided_prefill_bool(params_raw, &["system", "sys_ifc"]),
                );
            }
            "xray" => {
                put(
                    self,
                    field::XRAY_ENCRYPTION,
                    guided_prefill_value(params_raw, &["encryption"]),
                );
                put(
                    self,
                    field::XRAY_FLOW,
                    guided_prefill_value(params_raw, &["flow"]),
                );
                put(
                    self,
                    field::XRAY_SNI,
                    guided_prefill_value(params_raw, &["sni"]),
                );
                put(
                    self,
                    field::XRAY_FP,
                    guided_prefill_value(params_raw, &["fp", "fingerprint"]),
                );
                put(
                    self,
                    field::XRAY_ALPN,
                    guided_prefill_value(params_raw, &["alpn"]),
                );
                put(
                    self,
                    field::XRAY_PBK,
                    guided_prefill_value(params_raw, &["pbk"]),
                );
                put(
                    self,
                    field::XRAY_SID,
                    guided_prefill_value(params_raw, &["sid"]),
                );
                put(
                    self,
                    field::XRAY_SPIDERX,
                    guided_prefill_value(params_raw, &["spiderx"]),
                );
                put(
                    self,
                    field::XRAY_NETWORK,
                    guided_prefill_value(params_raw, &["network"]),
                );
                put(
                    self,
                    field::XRAY_MODE,
                    guided_prefill_value(params_raw, &["mode"]),
                );
                put(
                    self,
                    field::XRAY_MUX,
                    guided_prefill_value(params_raw, &["xray_mux"]),
                );
            }
            "tailscale" => {
                put(
                    self,
                    field::TS_HOSTNAME,
                    guided_prefill_value(params_raw, &["hostname"]),
                );
                put(
                    self,
                    field::TS_CONTROL_URL,
                    guided_prefill_value(params_raw, &["control_url", "control-url", "controlurl"]),
                );
                flag(
                    self,
                    field::TS_EPHEMERAL,
                    guided_prefill_bool(params_raw, &["ephemeral"]),
                );
            }
            "masque" => {
                put(
                    self,
                    field::MQ_PUBLIC_KEY,
                    guided_prefill_value(params_raw, &["public_key", "publickey"]),
                );
                put(
                    self,
                    field::MQ_ADDRESS,
                    guided_prefill_value(params_raw, &["address", "local_address", "ip"]),
                );
                put(
                    self,
                    field::MQ_SNI,
                    guided_prefill_value(params_raw, &["sni", "peer"]),
                );
                flag(
                    self,
                    field::MQ_INSECURE,
                    guided_prefill_bool(
                        params_raw,
                        &[
                            "insecure",
                            "allowInsecure",
                            "allow_insecure",
                            "allowinsecure",
                            "skip-cert-verify",
                            "skip_cert_verify",
                        ],
                    ),
                );
                put(
                    self,
                    field::MQ_MTU,
                    guided_prefill_value(params_raw, &["mtu"]),
                );
            }
            _ => {}
        }

        if protocol == "amneziawg" {
            flag(
                self,
                field::AWG_ENABLE,
                guided_prefill_bool(params_raw, &["enable_amnezia"]),
            );
            put(
                self,
                field::AWG_VERSION,
                guided_prefill_value(params_raw, &["awg_version"]),
            );
            for (key, keys) in [
                (field::AWG_JC, ["jc"]),
                (field::AWG_JMIN, ["jmin"]),
                (field::AWG_JMAX, ["jmax"]),
                (field::AWG_S1, ["s1"]),
                (field::AWG_S2, ["s2"]),
                (field::AWG_S3, ["s3"]),
                (field::AWG_S4, ["s4"]),
                (field::AWG_H1, ["h1"]),
                (field::AWG_H2, ["h2"]),
                (field::AWG_H3, ["h3"]),
                (field::AWG_H4, ["h4"]),
                (field::AWG_I1, ["i1"]),
                (field::AWG_I2, ["i2"]),
                (field::AWG_I3, ["i3"]),
                (field::AWG_I4, ["i4"]),
                (field::AWG_I5, ["i5"]),
                (field::AWG_HPK, ["headerprotectionkey"]),
                (field::AWG_PAD, ["contentpaddingaddition"]),
                (field::AWG_REKEY_AFTER, ["rekeyaftertime"]),
                (field::AWG_REKEY_TIMEOUT, ["rekeytimeout"]),
                (field::AWG_REJECT_AFTER, ["rejectaftertime"]),
                (field::AWG_KEEPALIVE_TIMEOUT, ["keepalivetimeout"]),
                (field::AWG_MAX_HANDSHAKE, ["maxhandshakeattempts"]),
            ] {
                put(self, key, guided_prefill_value(params_raw, &keys));
            }
            flag(
                self,
                field::AWG_TRAILERS,
                guided_prefill_bool(params_raw, &["randomtrailers", "random_trailers"]),
            );
            flag(
                self,
                field::AWG_COOKIES,
                guided_prefill_bool(params_raw, &["disablecookies", "disable_cookies"]),
            );
        }

        // The stream-transport, TLS and mux panels rode the vless/vmess/trojan
        // pages in the old form; the same set decides here.
        let plan = Self::plan(protocol);
        if plan.transport {
            put(
                self,
                field::S1_NETWORK,
                guided_prefill_value(params_raw, &["network"]),
            );
            put(
                self,
                field::S1_PATH,
                guided_prefill_value(params_raw, &["path"]),
            );
            put(
                self,
                field::S1_HOST,
                guided_prefill_value(params_raw, &["host"]),
            );
            put(
                self,
                field::S1_METHOD,
                guided_prefill_value(params_raw, &["method"]),
            );
            put(
                self,
                field::S1_SERVICE_NAME,
                guided_prefill_value(params_raw, &["service_name", "serviceName"]),
            );
        }
        if plan.tls || plan.tls_forced {
            put(
                self,
                field::S2_SNI,
                guided_prefill_value(params_raw, &["sni", "peer"]),
            );
            put(
                self,
                field::S2_ALPN,
                guided_prefill_value(params_raw, &["alpn"]),
            );
            put(
                self,
                field::S2_FP,
                guided_prefill_value(params_raw, &["fp", "fingerprint"]),
            );
            flag(
                self,
                field::S2_INSECURE,
                guided_prefill_bool(
                    params_raw,
                    &[
                        "insecure",
                        "allowInsecure",
                        "allow_insecure",
                        "allowinsecure",
                    ],
                ),
            );
            put(
                self,
                field::S2_PBK,
                guided_prefill_value(params_raw, &["pbk"]),
            );
            put(
                self,
                field::S2_SID,
                guided_prefill_value(params_raw, &["sid"]),
            );
            if plan.tls {
                // The fold's own semantics: a security value present (tls,
                // reality) means TLS is on; no key means off. A bool read
                // would call the string "tls" false.
                flag(
                    self,
                    field::S2_ENABLE,
                    if protocol == "vmess" {
                        vmess_tls_enabled(params_raw)
                    } else {
                        !guided_prefill_value(params_raw, &["security"])
                            .trim()
                            .is_empty()
                            || guided_prefill_bool(params_raw, &["tls"])
                    },
                );
            }
        }
        if plan.mux {
            put(
                self,
                field::S3_MODE,
                guided_prefill_value(params_raw, &["mux"]),
            );
            flag(
                self,
                field::S3_BRUTAL,
                guided_prefill_bool(params_raw, &["brutal_enable"]),
            );
            put(
                self,
                field::S3_UP,
                guided_prefill_value(params_raw, &["brutal_up_mbps"]),
            );
            put(
                self,
                field::S3_DOWN,
                guided_prefill_value(params_raw, &["brutal_down_mbps"]),
            );
        }
        if plan.dial {
            flag(
                self,
                field::S4_REUSE,
                guided_prefill_bool(params_raw, &["reuse_addr"]),
            );
            flag(
                self,
                field::S4_FASTOPEN,
                guided_prefill_bool(params_raw, &["tcp_fast_open"]),
            );
            flag(
                self,
                field::S4_FRAGMENT,
                guided_prefill_bool(params_raw, &["udp_fragment"]),
            );
            flag(
                self,
                field::S4_MULTIPATH,
                guided_prefill_bool(params_raw, &["tcp_multi_path"]),
            );
            put(
                self,
                field::S4_TIMEOUT,
                guided_prefill_value(params_raw, &["connect_timeout"]),
            );
            put(
                self,
                field::S4_BIND,
                guided_prefill_value(params_raw, &["bind_interface"]),
            );
            put(
                self,
                field::S4_INET4,
                guided_prefill_value(params_raw, &["inet4_bind_address"]),
            );
            put(
                self,
                field::S4_INET6,
                guided_prefill_value(params_raw, &["inet6_bind_address"]),
            );
        }
    }

    /// Whether the state is stale for `protocol`/`params_raw` now. True after
    /// a protocol change or a hand edit in the Advanced JSON.
    pub fn stale(&self, protocol: &str, params_raw: &str) -> bool {
        self.synced_for != protocol || self.synced_json != params_raw
    }

    /// The mux mode the section holds, with brutal's forced On: the old
    /// `s3_effective_mode`.
    pub fn s3_effective_mode(&self) -> String {
        if self.flag(field::S3_BRUTAL) {
            "on".to_owned()
        } else {
            self.choice(field::S3_MODE)
        }
    }

    /// One text field's new value landed in its `TextEdit` (the control's
    /// `on_edit` binds there): fold the whole section into `params_raw` and
    /// re-read, so the JSON and the fields agree.
    pub fn edited(&mut self, protocol: &str, params_raw: &str, _key: &'static str) -> String {
        let folded = self.fold_all(protocol, params_raw);
        self.sync(protocol, &folded);
        folded
    }

    /// One switch flipped.
    pub fn flagged(
        &mut self,
        protocol: &str,
        params_raw: &str,
        key: &'static str,
        on: bool,
    ) -> String {
        self.flags.insert(key, on);
        // Brutal forces mux On, as the old form's effective mode did.
        if key == field::S3_BRUTAL && on {
            self.choices.insert(field::S3_MODE, "on".to_owned());
        }
        let folded = self.fold_all(protocol, params_raw);
        self.sync(protocol, &folded);
        folded
    }

    /// One select chosen.
    pub fn chose(
        &mut self,
        protocol: &str,
        params_raw: &str,
        key: &'static str,
        value: &str,
    ) -> String {
        self.choices.insert(key, value.to_owned());
        let folded = self.fold_all(protocol, params_raw);
        self.sync(protocol, &folded);
        folded
    }

    /// Every fold this protocol's section speaks, in order: the protocol's
    /// own, then the shared stream/TLS/mux/dial ones, then AmneziaWG's.
    pub fn fold_all(&self, protocol: &str, params_raw: &str) -> String {
        let plan = Self::plan(protocol);
        let mut out = self.fold_protocol(protocol, params_raw);
        if plan.transport {
            out = self.fold_transport(&out);
        }
        if plan.tls {
            out = self.fold_tls(protocol, &out);
        }
        if plan.tls_forced {
            out = self.fold_tls_forced(&out);
        }
        if plan.mux {
            out = self.fold_mux(&out);
        }
        if plan.dial {
            out = self.fold_dial(&out);
        }
        if protocol == "amneziawg" {
            out = self.fold_amnezia(&out);
        }
        out
    }

    /// The protocol's own fold, from the section's state. The identity
    /// fields pass empty: core's `fold_text_aliases` refuses a blank, and
    /// the guided identity row folds them in `effective_params`.
    fn fold_protocol(&self, protocol: &str, params_raw: &str) -> String {
        match protocol {
            "vless" => fold_vless_inner_into_params(
                params_raw,
                "",
                &self.choice(field::VLESS_FLOW),
                &self.choice(field::VLESS_ENCODING),
            ),
            "vmess" => fold_vmess_inner_into_params(
                params_raw,
                "",
                &self.text(field::VMESS_AID),
                &self.choice(field::VMESS_CIPHER),
                &self.choice(field::VMESS_ENCODING),
            ),
            "trojan" => fold_trojan_inner_into_params(params_raw, ""),
            "shadowsocks" => fold_shadowsocks_inner_into_params(
                params_raw,
                &self.choice(field::SS_METHOD),
                "",
                &self.choice(field::SS_PLUGIN),
                &self.text(field::SS_PLUGIN_OPTS),
                self.flag(field::SS_UOT),
            ),
            "hysteria2" | "hysteria" => fold_hysteria_into_params(
                params_raw,
                &HysteriaFold {
                    server_ports: self.text(field::HY_SERVER_PORTS),
                    hop_interval: self.text(field::HY_HOP_INTERVAL),
                    up: self.text(field::HY_UP),
                    down: self.text(field::HY_DOWN),
                    obfs: self.text(field::HY_OBFS),
                    auth_type: self.choice(field::HY_AUTH_TYPE),
                    auth: String::new(),
                    recv_window_conn: self.text(field::HY_RECV_CONN),
                    recv_window: self.text(field::HY_RECV_WINDOW),
                    disable_mtu_discovery: self.flag(field::HY_DISABLE_MTU),
                    password: String::new(),
                },
                protocol == "hysteria2",
            ),
            "tuic" => fold_tuic_into_params(
                params_raw,
                &TuicFold {
                    uuid: String::new(),
                    password: String::new(),
                    congestion_control: self.choice(field::TUIC_CC),
                    udp_relay_mode: self.choice(field::TUIC_RELAY),
                    udp_over_stream: self.flag(field::TUIC_UOT),
                    zero_rtt_handshake: self.flag(field::TUIC_ZERO_RTT),
                    heartbeat: self.text(field::TUIC_HEARTBEAT),
                },
            ),
            "socks" => fold_socks_into_params(
                params_raw,
                &SocksFold {
                    version: self.choice(field::SOCKS_VERSION),
                    username: self.text(field::SOCKS_USERNAME),
                    password: self.text(field::SOCKS_PASSWORD),
                    network: if self.choice(field::SOCKS_NETWORK).is_empty() {
                        "tcp".to_owned()
                    } else {
                        self.choice(field::SOCKS_NETWORK)
                    },
                    udp_over_tcp: self.flag(field::SOCKS_UOT),
                },
            ),
            "http" | "https" => fold_http_into_params(
                params_raw,
                &HttpFold {
                    username: self.text(field::HTTP_USERNAME),
                    password: self.text(field::HTTP_PASSWORD),
                    path: self.text(field::HTTP_PATH),
                    headers: self.text(field::HTTP_HEADERS),
                },
            ),
            "anytls" => fold_anytls_into_params(
                params_raw,
                &AnytlsFold {
                    password: String::new(),
                    interval: self.text(field::ANYTLS_INTERVAL),
                    timeout: self.text(field::ANYTLS_TIMEOUT),
                    min: self.text(field::ANYTLS_MIN),
                },
            ),
            "naive" => fold_naive_into_params(
                params_raw,
                &NaiveFold {
                    username: self.text(field::NAIVE_USERNAME),
                    password: String::new(),
                    udp_over_tcp: self.flag(field::NAIVE_UOT),
                    quic: self.flag(field::NAIVE_QUIC),
                    congestion_control: self.choice(field::NAIVE_CC),
                },
            ),
            "ssh" => fold_ssh_into_params(
                params_raw,
                &SshFold {
                    user: self.text(field::SSH_USER),
                    password: String::new(),
                    private_key: String::new(),
                    private_key_path: self.text(field::SSH_KEY_PATH),
                    private_key_passphrase: self.text(field::SSH_KEY_PASS),
                    host_key: self.text(field::SSH_HOST_KEY),
                    host_key_algorithms: self.text(field::SSH_HOST_KEY_ALGS),
                    client_version: self.text(field::SSH_CLIENT_VERSION),
                },
            ),
            "snell" => fold_snell_into_params(
                params_raw,
                &SnellFold {
                    psk: String::new(),
                    version: self.choice(field::SNELL_VERSION),
                    obfs_mode: self.text(field::SNELL_OBFS_MODE),
                    obfs_host: self.text(field::SNELL_OBFS_HOST),
                    userkey: self.text(field::SNELL_USERKEY),
                    reuse: self.flag(field::SNELL_REUSE),
                    network: self.text(field::SNELL_NETWORK),
                    mode: self.text(field::SNELL_MODE),
                },
            ),
            "shadowtls" => fold_shadowtls_into_params(
                params_raw,
                &ShadowTlsFold {
                    version: self.choice(field::SHADOWTLS_VERSION),
                    password: self.text(field::ST_PASSWORD),
                },
            ),
            "wireguard" | "amneziawg" => fold_wireguard_into_params(
                params_raw,
                &WireguardFold {
                    private_key: String::new(),
                    public_key: self.text(field::WG_PUBLIC_KEY),
                    pre_shared_key: self.text(field::WG_PRE_SHARED_KEY),
                    reserved: self.text(field::WG_RESERVED),
                    persistent_keepalive: self.text(field::WG_KEEPALIVE),
                    local_addr: self.text(field::WG_LOCAL_ADDR),
                    dns: self.text(field::WG_DNS),
                    mtu: self.text(field::WG_MTU),
                    workers: self.text(field::WG_WORKERS),
                    sys_ifc: self.flag(field::WG_SYS_IFC),
                },
            ),
            "xray" => fold_xray_into_params(
                params_raw,
                &XrayFold {
                    uuid: String::new(),
                    encryption: self.text(field::XRAY_ENCRYPTION),
                    flow: self.choice(field::XRAY_FLOW),
                    sni: self.text(field::XRAY_SNI),
                    fp: self.choice(field::XRAY_FP),
                    alpn: self.text(field::XRAY_ALPN),
                    pbk: self.text(field::XRAY_PBK),
                    sid: self.text(field::XRAY_SID),
                    spiderx: self.text(field::XRAY_SPIDERX),
                    network: self.choice(field::XRAY_NETWORK),
                    mode: self.text(field::XRAY_MODE),
                    mux: self.choice(field::XRAY_MUX),
                },
            ),
            "tailscale" => fold_tailscale_into_params(
                params_raw,
                &TailscaleFold {
                    auth_key: String::new(),
                    hostname: self.text(field::TS_HOSTNAME),
                    control_url: self.text(field::TS_CONTROL_URL),
                    ephemeral: self.flag(field::TS_EPHEMERAL),
                },
            ),
            "masque" => fold_masque_into_params(
                params_raw,
                &MasqueFold {
                    private_key: String::new(),
                    public_key: self.text(field::MQ_PUBLIC_KEY),
                    address: self.text(field::MQ_ADDRESS),
                    sni: self.text(field::MQ_SNI),
                    insecure: self.flag(field::MQ_INSECURE),
                    mtu: self.text(field::MQ_MTU),
                },
            ),
            _ => params_raw.to_owned(),
        }
    }

    /// The AmneziaWG-specific fold, on a wireguard row the WG fold has
    /// already written.
    pub fn fold_amnezia(&self, params_raw: &str) -> String {
        fold_amneziawg_into_params(
            params_raw,
            &AmneziaFold {
                enable_amnezia: self.flag(field::AWG_ENABLE),
                version: self.choice(field::AWG_VERSION),
                jc: self.text(field::AWG_JC),
                jmin: self.text(field::AWG_JMIN),
                jmax: self.text(field::AWG_JMAX),
                s1: self.text(field::AWG_S1),
                s2: self.text(field::AWG_S2),
                s3: self.text(field::AWG_S3),
                s4: self.text(field::AWG_S4),
                h1: self.text(field::AWG_H1),
                h2: self.text(field::AWG_H2),
                h3: self.text(field::AWG_H3),
                h4: self.text(field::AWG_H4),
                i1: self.text(field::AWG_I1),
                i2: self.text(field::AWG_I2),
                i3: self.text(field::AWG_I3),
                i4: self.text(field::AWG_I4),
                i5: self.text(field::AWG_I5),
                header_protection_key: self.text(field::AWG_HPK),
                content_padding_addition: self.text(field::AWG_PAD),
                rekey_after_time: self.text(field::AWG_REKEY_AFTER),
                rekey_timeout: self.text(field::AWG_REKEY_TIMEOUT),
                reject_after_time: self.text(field::AWG_REJECT_AFTER),
                keepalive_timeout: self.text(field::AWG_KEEPALIVE_TIMEOUT),
                max_handshake_attempts: self.text(field::AWG_MAX_HANDSHAKE),
                random_trailers: self.flag(field::AWG_TRAILERS),
                disable_cookies: self.flag(field::AWG_COOKIES),
            },
        )
    }

    /// The stream-transport fold (the old s1).
    pub fn fold_transport(&self, params_raw: &str) -> String {
        fold_transport_into_params(
            params_raw,
            &TransportFold {
                network: if self.choice(field::S1_NETWORK).is_empty() {
                    "tcp".to_owned()
                } else {
                    self.choice(field::S1_NETWORK)
                },
                path: self.text(field::S1_PATH),
                host: self.text(field::S1_HOST),
                method: self.text(field::S1_METHOD),
                service_name: self.text(field::S1_SERVICE_NAME),
            },
        )
    }

    /// The TLS fold with its Enable switch, as the old `tls_optional_fold`.
    /// Vmess speaks its own legacy shape.
    pub fn fold_tls(&self, protocol: &str, params_raw: &str) -> String {
        let fold = TlsOptionalFold {
            enable: self.flag(field::S2_ENABLE),
            sni: self.text(field::S2_SNI),
            alpn: self.text(field::S2_ALPN),
            fp: self.choice(field::S2_FP),
            insecure: self.flag(field::S2_INSECURE),
            pbk: self.text(field::S2_PBK),
            sid: self.text(field::S2_SID),
        };
        if protocol == "vmess" {
            fold_tls_vmess_into_params(params_raw, &fold)
        } else {
            fold_tls_optional_into_params(params_raw, &fold)
        }
    }

    /// The forced-TLS protocols' fold: the details only, security locked.
    pub fn fold_tls_forced(&self, params_raw: &str) -> String {
        fold_tls_forced_into_params(
            params_raw,
            &TlsForcedFold {
                sni: self.text(field::S2_SNI),
                alpn: self.text(field::S2_ALPN),
                fp: self.choice(field::S2_FP),
                insecure: self.flag(field::S2_INSECURE),
                pbk: self.text(field::S2_PBK),
                sid: self.text(field::S2_SID),
            },
        )
    }

    /// The mux fold, with brutal's forced On.
    pub fn fold_mux(&self, params_raw: &str) -> String {
        fold_mux_into_params(
            params_raw,
            &MuxFold {
                mode: self.s3_effective_mode(),
                brutal_enable: self.flag(field::S3_BRUTAL),
                brutal_up_mbps: self.text(field::S3_UP),
                brutal_down_mbps: self.text(field::S3_DOWN),
            },
        )
    }

    /// The dial fold (the old s4).
    pub fn fold_dial(&self, params_raw: &str) -> String {
        fold_dial_into_params(
            params_raw,
            &DialFold {
                reuse_addr: self.flag(field::S4_REUSE),
                tcp_fast_open: self.flag(field::S4_FASTOPEN),
                udp_fragment: self.flag(field::S4_FRAGMENT),
                tcp_multi_path: self.flag(field::S4_MULTIPATH),
                connect_timeout: self.text(field::S4_TIMEOUT),
                bind_interface: self.text(field::S4_BIND),
                inet4_bind_address: self.text(field::S4_INET4),
                inet6_bind_address: self.text(field::S4_INET6),
            },
        )
    }

    /// The chain's nodes fold: `nodes` back into the JSON whole. The
    /// picker's pick is spent: the choice landed or was refused.
    pub fn fold_chain_nodes(&mut self, params_raw: &str, nodes: &[serde_json::Value]) -> String {
        self.hop_pick_value = String::new();
        fold_chain_nodes_into_params(params_raw, nodes)
    }
}

/// Which shared sections a protocol's editor carries, as the old form's
/// panel gates did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// The stream transport (network) section.
    pub transport: bool,
    /// The TLS section with its Enable switch.
    pub tls: bool,
    /// Security details only: TLS is always on for the protocol.
    pub tls_forced: bool,
    /// The mux section.
    pub mux: bool,
    /// The dial fields section.
    pub dial: bool,
}

impl Plan {
    /// Whether any shared section shows.
    pub fn any(self) -> bool {
        self.transport || self.tls || self.tls_forced || self.mux || self.dial
    }
}

/// A key by name, for the per-field copy: the ids are data, so a build-
/// checked literal cannot name them. `text_named` renders the key itself
/// and logs once when the catalogue lacks it, which the catalogue test
/// would have caught in the code that names it.
fn named(name: &str) -> String {
    text_named(name)
}

/// A choice row's title: catalogue keys (the `form.config.` ones) resolve;
/// a plain word (`chrome`, `tcp`) is the title itself.
fn titled(word: &str) -> String {
    if word.starts_with("form.config.") {
        text_named(word)
    } else {
        word.to_owned()
    }
}

/// The catalogue key for a section field's label or help.
fn guided_key(key: &str, part: &str) -> String {
    format!("form.config.guided.{key}.{part}")
}

/// One guided field: label, help and control under one key a test reads.
fn section_field(kit: &'static Kit, key: &str, label: &str, help: &str, control: El) -> El {
    dialog_field(
        kit,
        format!("config-field-{key}"),
        label,
        false,
        Some(help),
        control,
    )
}

/// The accessors a section control binds to: the edit lives in
/// `app.form.sections.fields[key]`, pre-created by `Sections::new`.
fn edit_accessor(
    key: &'static str,
) -> (
    impl Fn(&mut crate::App) -> &mut TextEdit,
    impl Fn(&mut crate::App, &mut Tx) + 'static,
) {
    (
        move |app: &mut crate::App| {
            app.form
                .sections
                .fields
                .entry(key)
                .or_insert_with(|| TextEdit::new(""))
        },
        move |app: &mut crate::App, _: &mut Tx| app.form.section_edited(key),
    )
}

/// A single-line field bound to a section field.
fn text_row(kit: &'static Kit, key: &'static str, value: &Sections, placeholder: &str) -> El {
    let edit = value
        .fields
        .get(key)
        .cloned()
        .unwrap_or_else(|| TextEdit::new(""));
    let label = named(&guided_key(key, "label"));
    let help = named(&guided_key(key, "help"));
    let (on_edit, on_change) = edit_accessor(key);
    section_field(
        kit,
        key,
        &label,
        &help,
        field_control(
            format!("config-{key}"),
            labelled_input(&label, &edit)
                .placeholder(placeholder)
                .on_edit(on_edit)
                .on_change(on_change)
                .build(kit),
        ),
    )
}

/// A masked single-line field bound to a section field.
fn secret_row(kit: &'static Kit, key: &'static str, value: &Sections, placeholder: &str) -> El {
    let edit = value
        .fields
        .get(key)
        .cloned()
        .unwrap_or_else(|| TextEdit::new(""));
    let label = named(&guided_key(key, "label"));
    let help = named(&guided_key(key, "help"));
    let (on_edit, on_change) = edit_accessor(key);
    section_field(
        kit,
        key,
        &label,
        &help,
        field_control(
            format!("config-{key}"),
            labelled_masked_input(&label, &edit)
                .placeholder(placeholder)
                .on_edit(on_edit)
                .on_change(on_change)
                .build(kit),
        ),
    )
}

/// One switch bound to a section flag.
fn switch_row(kit: &'static Kit, key: &'static str, on: bool) -> El {
    Switch::new(on)
        .label(named(&guided_key(key, "label")))
        .description(named(&guided_key(key, "help")))
        .on_toggle(move |app: &mut crate::App| app.form.section_flagged(key))
        .build(kit)
        .key(format!("config-{key}"))
}

/// One select bound to a section choice, as a combobox over `options`.
/// `options` pairs values with catalogue keys or plain words; a stored
/// value the options do not name joins them as its own row, so a hand-set
/// value shows as itself and a fold writes it back unchanged.
fn choice_row(
    kit: &'static Kit,
    layer: &mut Vec<El>,
    key: &'static str,
    options: &[(&'static str, &'static str)],
    s: &Sections,
) -> El {
    let current = s.choice(key);
    let label = named(&guided_key(key, "label"));
    let help = named(&guided_key(key, "help"));
    let titled: Vec<(String, String)> = options
        .iter()
        .map(|(value, title)| ((*value).to_owned(), titled(title)))
        .collect();
    let mut opts: Vec<ComboboxOption> = titled
        .iter()
        .map(|(value, title)| ComboboxOption::new(format!("{key}-option-{value}"), title.clone()))
        .collect();
    if !current.is_empty() && !titled.iter().any(|(value, _)| value == &current) {
        opts.push(ComboboxOption::new(
            format!("{key}-option-{current}"),
            current.clone(),
        ));
    }
    // The render-time state is the one the map holds; the accessor the
    // control binds reaches the same entry.
    let state = s.pickers.get(key).cloned().unwrap_or_default();
    section_field(
        kit,
        key,
        &label,
        &help,
        Combobox::new(
            format!("config-{key}"),
            s.pickers.get(key).unwrap_or(&state),
            &opts,
            move |app: &mut crate::App| app.form.sections.pickers.entry(key).or_default(),
        )
        .label(label.clone())
        .current(Some(&format!("{key}-option-{current}")))
        .placeholder(label.clone())
        .width(crate::forms::config::DIALOG_WIDTH - crate::forms::config::DIALOG_BODY_PADDING * 2.0)
        .on_choose(move |app: &mut crate::App, id: &str, _| {
            let value = id.trim_start_matches(&format!("{key}-option-")).to_owned();
            app.form.section_chose(key, &value);
        })
        .build(kit, layer),
    )
}
/// A caption, as the old junk-train and v3 captions were.
fn caption(kit: &'static Kit, key: &str, message: &str) -> El {
    text(named(message))
        .key(key.to_owned())
        .font(kit.ty.small_medium)
        .color(kit.c.text_muted)
}

/// A small ghost button with its help, as the reveal button is.
fn small_button(
    kit: &'static Kit,
    key: &str,
    label: &str,
    help: &str,
    press: impl Fn(&mut crate::App) + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .help(help)
        .on_press(press)
        .build(kit)
        .key(key.to_owned())
}

/// The whole guided surface for the draft's protocol: the protocol's own
/// block, then the shared stream/TLS/mux/dial details behind one
/// collapsible. `None` for a protocol the sections do not name.
pub fn element(
    form: &super::config::ConfigForm,
    kit: &'static Kit,
    layer: &mut Vec<El>,
) -> Option<El> {
    let protocol = form.protocol.clone();
    if !Sections::has_section(&protocol) {
        return None;
    }
    let mut body = col()
        .key("config-guided-body")
        .w_full()
        .gap(12.0)
        .children(block(form, &protocol, kit, layer));
    let plan = Sections::plan(&protocol);
    if plan.any() {
        body = body.child(details(form, &protocol, plan, kit, layer));
    }
    Some(col().key("config-guided").w_full().gap(12.0).child(body))
}

/// The protocol's own fields, one match per protocol like the old blocks.
fn block(
    form: &super::config::ConfigForm,
    protocol: &str,
    kit: &'static Kit,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let s = &form.sections;
    let mut rows: Vec<El> = Vec::new();
    match protocol {
        "vless" => {
            rows.push(uuid_block(kit, "vless"));
            rows.push(choice_row(
                kit,
                layer,
                field::VLESS_FLOW,
                &vless_flow_options(),
                s,
            ));
            rows.push(choice_row(
                kit,
                layer,
                field::VLESS_ENCODING,
                &encoding_options(),
                s,
            ));
        }
        "vmess" => {
            rows.push(uuid_block(kit, "vmess"));
            rows.push(text_row(kit, field::VMESS_AID, s, "0"));
            rows.push(choice_row(
                kit,
                layer,
                field::VMESS_CIPHER,
                &vmess_cipher_options(),
                s,
            ));
            rows.push(choice_row(
                kit,
                layer,
                field::VMESS_ENCODING,
                &encoding_options(),
                s,
            ));
        }
        "shadowsocks" => {
            rows.push(choice_row(
                kit,
                layer,
                field::SS_METHOD,
                &ss_method_options(),
                s,
            ));
            rows.push(choice_row(
                kit,
                layer,
                field::SS_PLUGIN,
                &ss_plugin_options(),
                s,
            ));
            rows.push(text_row(kit, field::SS_PLUGIN_OPTS, s, ""));
            rows.push(switch_row(kit, field::SS_UOT, s.flag(field::SS_UOT)));
        }
        "hysteria2" | "hysteria" => {
            let is_v2 = protocol == "hysteria2";
            rows.push(text_row(kit, field::HY_SERVER_PORTS, s, "9000-9010"));
            rows.push(text_row(kit, field::HY_HOP_INTERVAL, s, "30s"));
            rows.push(text_row(kit, field::HY_UP, s, ""));
            rows.push(text_row(kit, field::HY_DOWN, s, ""));
            rows.push(text_row(kit, field::HY_OBFS, s, ""));
            if !is_v2 {
                rows.push(choice_row(
                    kit,
                    layer,
                    field::HY_AUTH_TYPE,
                    &hy_auth_options(),
                    s,
                ));
                rows.push(text_row(kit, field::HY_RECV_CONN, s, ""));
                rows.push(text_row(kit, field::HY_RECV_WINDOW, s, ""));
                rows.push(switch_row(
                    kit,
                    field::HY_DISABLE_MTU,
                    s.flag(field::HY_DISABLE_MTU),
                ));
            }
        }
        "tuic" => {
            rows.push(uuid_block(kit, "tuic"));
            rows.push(choice_row(
                kit,
                layer,
                field::TUIC_CC,
                &tuic_cc_options(),
                s,
            ));
            rows.push(choice_row(
                kit,
                layer,
                field::TUIC_RELAY,
                &tuic_relay_options(),
                s,
            ));
            rows.push(switch_row(kit, field::TUIC_UOT, s.flag(field::TUIC_UOT)));
            rows.push(switch_row(
                kit,
                field::TUIC_ZERO_RTT,
                s.flag(field::TUIC_ZERO_RTT),
            ));
            rows.push(text_row(kit, field::TUIC_HEARTBEAT, s, "10s"));
        }
        "socks" => {
            rows.push(choice_row(
                kit,
                layer,
                field::SOCKS_VERSION,
                &socks_version_options(),
                s,
            ));
            rows.push(text_row(kit, field::SOCKS_USERNAME, s, ""));
            rows.push(secret_row(kit, field::SOCKS_PASSWORD, s, ""));
            rows.push(choice_row(
                kit,
                layer,
                field::SOCKS_NETWORK,
                &socks_network_options(),
                s,
            ));
            rows.push(switch_row(kit, field::SOCKS_UOT, s.flag(field::SOCKS_UOT)));
        }
        "http" | "https" => {
            rows.push(text_row(kit, field::HTTP_USERNAME, s, ""));
            rows.push(secret_row(kit, field::HTTP_PASSWORD, s, ""));
            rows.push(text_row(kit, field::HTTP_PATH, s, "/"));
            rows.push(text_row(kit, field::HTTP_HEADERS, s, ""));
        }
        "anytls" => {
            rows.push(text_row(kit, field::ANYTLS_INTERVAL, s, "30s"));
            rows.push(text_row(kit, field::ANYTLS_TIMEOUT, s, "30s"));
            rows.push(text_row(kit, field::ANYTLS_MIN, s, ""));
        }
        "naive" => {
            rows.push(text_row(kit, field::NAIVE_USERNAME, s, ""));
            rows.push(switch_row(kit, field::NAIVE_UOT, s.flag(field::NAIVE_UOT)));
            rows.push(switch_row(
                kit,
                field::NAIVE_QUIC,
                s.flag(field::NAIVE_QUIC),
            ));
            rows.push(choice_row(
                kit,
                layer,
                field::NAIVE_CC,
                &naive_cc_options(),
                s,
            ));
        }
        "ssh" => {
            rows.push(text_row(kit, field::SSH_USER, s, "root"));
            rows.push(text_row(kit, field::SSH_KEY_PATH, s, ""));
            rows.push(secret_row(kit, field::SSH_KEY_PASS, s, ""));
            rows.push(text_row(kit, field::SSH_HOST_KEY, s, ""));
            rows.push(text_row(kit, field::SSH_HOST_KEY_ALGS, s, ""));
            rows.push(text_row(kit, field::SSH_CLIENT_VERSION, s, ""));
        }
        "snell" => {
            rows.push(choice_row(
                kit,
                layer,
                field::SNELL_VERSION,
                &snell_version_options(),
                s,
            ));
            rows.push(text_row(kit, field::SNELL_OBFS_MODE, s, ""));
            rows.push(text_row(kit, field::SNELL_OBFS_HOST, s, ""));
            rows.push(text_row(kit, field::SNELL_USERKEY, s, ""));
            rows.push(text_row(kit, field::SNELL_NETWORK, s, ""));
            rows.push(text_row(kit, field::SNELL_MODE, s, ""));
            rows.push(switch_row(
                kit,
                field::SNELL_REUSE,
                s.flag(field::SNELL_REUSE),
            ));
        }
        "shadowtls" => {
            rows.push(choice_row(
                kit,
                layer,
                field::SHADOWTLS_VERSION,
                &shadowtls_version_options(),
                s,
            ));
            rows.push(secret_row(kit, field::ST_PASSWORD, s, ""));
        }
        "wireguard" | "amneziawg" => {
            rows.push(wg_key_row(kit));
            rows.push(text_row(kit, field::WG_PUBLIC_KEY, s, ""));
            rows.push(secret_row(kit, field::WG_PRE_SHARED_KEY, s, ""));
            rows.push(text_row(kit, field::WG_RESERVED, s, ""));
            rows.push(text_row(kit, field::WG_KEEPALIVE, s, "25"));
            rows.push(text_row(kit, field::WG_LOCAL_ADDR, s, "172.16.0.2/32"));
            rows.push(text_row(kit, field::WG_DNS, s, ""));
            rows.push(text_row(kit, field::WG_MTU, s, "1420"));
            rows.push(text_row(kit, field::WG_WORKERS, s, ""));
            rows.push(switch_row(
                kit,
                field::WG_SYS_IFC,
                s.flag(field::WG_SYS_IFC),
            ));
        }
        "xray" => {
            rows.push(uuid_block(kit, "xray"));
            rows.push(text_row(kit, field::XRAY_ENCRYPTION, s, "none"));
            rows.push(choice_row(
                kit,
                layer,
                field::XRAY_FLOW,
                &xray_flow_options(),
                s,
            ));
            rows.push(text_row(kit, field::XRAY_SNI, s, ""));
            rows.push(choice_row(kit, layer, field::XRAY_FP, &fp_options(), s));
            rows.push(text_row(kit, field::XRAY_ALPN, s, ""));
            rows.push(text_row(kit, field::XRAY_PBK, s, ""));
            rows.push(text_row(kit, field::XRAY_SID, s, ""));
            rows.push(text_row(kit, field::XRAY_SPIDERX, s, ""));
            rows.push(choice_row(
                kit,
                layer,
                field::XRAY_NETWORK,
                &xray_network_options(),
                s,
            ));
            rows.push(text_row(kit, field::XRAY_MODE, s, ""));
            rows.push(choice_row(
                kit,
                layer,
                field::XRAY_MUX,
                &xray_mux_options(),
                s,
            ));
        }
        "tailscale" => {
            rows.push(text_row(kit, field::TS_HOSTNAME, s, ""));
            rows.push(text_row(
                kit,
                field::TS_CONTROL_URL,
                s,
                "https://controlplane.tailscale.com",
            ));
            rows.push(switch_row(
                kit,
                field::TS_EPHEMERAL,
                s.flag(field::TS_EPHEMERAL),
            ));
        }
        "masque" => {
            rows.push(text_row(kit, field::MQ_PUBLIC_KEY, s, ""));
            rows.push(text_row(kit, field::MQ_ADDRESS, s, "10.0.0.2/32"));
            rows.push(caption(
                kit,
                "config-masque-address-caption",
                "form.config.guided.masque-address",
            ));
            rows.push(text_row(kit, field::MQ_SNI, s, ""));
            rows.push(switch_row(
                kit,
                field::MQ_INSECURE,
                s.flag(field::MQ_INSECURE),
            ));
            rows.push(text_row(kit, field::MQ_MTU, s, "1280"));
        }
        "chain" => rows.push(chain_block(form, kit, layer)),
        _ => {}
    }

    if protocol == "amneziawg" {
        rows.push(switch_row(
            kit,
            field::AWG_ENABLE,
            s.flag(field::AWG_ENABLE),
        ));
        rows.push(choice_row(
            kit,
            layer,
            field::AWG_VERSION,
            &awg_version_options(),
            s,
        ));
        rows.push(caption(
            kit,
            "config-awg-junk-caption",
            "form.config.guided.awg-junk",
        ));
        for key in [
            field::AWG_JC,
            field::AWG_JMIN,
            field::AWG_JMAX,
            field::AWG_S1,
            field::AWG_S2,
            field::AWG_S3,
            field::AWG_S4,
            field::AWG_H1,
            field::AWG_H2,
            field::AWG_H3,
            field::AWG_H4,
            field::AWG_I1,
            field::AWG_I2,
            field::AWG_I3,
            field::AWG_I4,
            field::AWG_I5,
        ] {
            rows.push(text_row(kit, key, s, ""));
        }
        // The v3-only fields gate on the version, and stored values are
        // never wiped by hiding them.
        if s.choice(field::AWG_VERSION) == "3.x" {
            rows.push(caption(
                kit,
                "config-awg-v3-caption",
                "form.config.guided.awg-v3",
            ));
            for key in [
                field::AWG_HPK,
                field::AWG_PAD,
                field::AWG_REKEY_AFTER,
                field::AWG_REKEY_TIMEOUT,
                field::AWG_REJECT_AFTER,
                field::AWG_KEEPALIVE_TIMEOUT,
                field::AWG_MAX_HANDSHAKE,
            ] {
                rows.push(text_row(kit, key, s, ""));
            }
            rows.push(switch_row(
                kit,
                field::AWG_TRAILERS,
                s.flag(field::AWG_TRAILERS),
            ));
            rows.push(switch_row(
                kit,
                field::AWG_COOKIES,
                s.flag(field::AWG_COOKIES),
            ));
        }
    }
    rows
}

/// The shared stream/TLS/mux/dial details, behind one collapsible like the
/// old Advanced Settings panel.
fn details(
    form: &super::config::ConfigForm,
    protocol: &str,
    plan: Plan,
    kit: &'static Kit,
    layer: &mut Vec<El>,
) -> El {
    let mut body = col().key("config-details-body").w_full().gap(12.0);
    if plan.transport {
        body = body.child(transport_section(form, kit, layer));
    }
    if plan.tls {
        body = body.child(tls_section(form, false, kit, layer));
    }
    if plan.tls_forced {
        body = body.child(tls_section(form, true, kit, layer));
    }
    // Mux is unavailable with the xtls-rprx-vision flow; stored mux keys
    // are preserved by not folding them.
    if plan.mux
        && !(protocol == "vless" && form.sections.choice(field::VLESS_FLOW) == "xtls-rprx-vision")
    {
        body = body.child(mux_section(form, kit, layer));
    }
    if plan.dial {
        body = body.child(dial_section(form, kit));
    }
    Collapsible::new(t!("form.config.guided.details"), form.sections.details_open)
        .arrow_always()
        .on_toggle(|app: &mut crate::App| {
            app.form.sections.details_open = !app.form.sections.details_open
        })
        .child(body)
        .build(kit)
        .key("config-guided-details")
}

/// The old s1: the stream transport, with the camouflage fields the
/// network names (ws: path+host; httpupgrade/http: host+path, http also
/// method; grpc: service name).
fn transport_section(
    form: &super::config::ConfigForm,
    kit: &'static Kit,
    layer: &mut Vec<El>,
) -> El {
    let s = &form.sections;
    let network = s.choice(field::S1_NETWORK);
    let mut body = col()
        .key("config-s1-section")
        .w_full()
        .gap(12.0)
        .child(choice_row(
            kit,
            layer,
            field::S1_NETWORK,
            &network_options(),
            s,
        ));
    let disguised = match network.as_str() {
        "ws" => {
            body = body
                .child(text_row(kit, field::S1_PATH, s, "/path"))
                .child(text_row(kit, field::S1_HOST, s, ""));
            true
        }
        "httpupgrade" | "http" => {
            body = body
                .child(text_row(kit, field::S1_HOST, s, ""))
                .child(text_row(kit, field::S1_PATH, s, "/path"));
            if network == "http" {
                body = body.child(text_row(kit, field::S1_METHOD, s, "GET"));
            }
            true
        }
        "grpc" => {
            body = body.child(text_row(kit, field::S1_SERVICE_NAME, s, "TunService"));
            true
        }
        _ => false,
    };
    if disguised {
        body = body.child(caption(
            kit,
            "config-camouflage-caption",
            "form.config.guided.camouflage",
        ));
    }
    body
}

/// The old s2: TLS enable (unless forced) and the security details.
fn tls_section(
    form: &super::config::ConfigForm,
    forced: bool,
    kit: &'static Kit,
    layer: &mut Vec<El>,
) -> El {
    let s = &form.sections;
    let mut body = col().key("config-s2-section").w_full().gap(12.0);
    if forced {
        body = body.child(
            text(t!("form.config.guided.tls-forced-note"))
                .key("config-s2-forced-note")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    } else {
        body = body.child(switch_row(kit, field::S2_ENABLE, s.flag(field::S2_ENABLE)));
    }
    body = body
        .child(text_row(kit, field::S2_SNI, s, ""))
        .child(text_row(kit, field::S2_ALPN, s, "h2, http/1.1"))
        .child(choice_row(kit, layer, field::S2_FP, &fp_options(), s))
        .child(switch_row(
            kit,
            field::S2_INSECURE,
            s.flag(field::S2_INSECURE),
        ))
        .child(text_row(kit, field::S2_PBK, s, ""))
        .child(text_row(kit, field::S2_SID, s, ""));
    body
}

/// The old s3: mux mode and brutal.
fn mux_section(form: &super::config::ConfigForm, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let s = &form.sections;
    let effective = s.s3_effective_mode();
    let mut body = col()
        .key("config-s3-section")
        .w_full()
        .gap(12.0)
        .child(choice_row(
            kit,
            layer,
            field::S3_MODE,
            &mux_mode_options(),
            s,
        ));
    let brutal = s.flag(field::S3_BRUTAL);
    body = body
        .child(switch_row(kit, field::S3_BRUTAL, brutal))
        .child(text_row(kit, field::S3_UP, s, "100"))
        .child(text_row(kit, field::S3_DOWN, s, "100"));
    if brutal && effective == "on" && s.choice(field::S3_MODE) != "on" {
        body = body.child(
            text(t!("form.config.guided.brutal-forces-mux"))
                .key("config-s3-brutal-note")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    }
    body
}

/// The old s4: the dial fields.
fn dial_section(form: &super::config::ConfigForm, kit: &'static Kit) -> El {
    let s = &form.sections;
    col()
        .key("config-s4-section")
        .w_full()
        .gap(12.0)
        .child(switch_row(kit, field::S4_REUSE, s.flag(field::S4_REUSE)))
        .child(switch_row(
            kit,
            field::S4_FASTOPEN,
            s.flag(field::S4_FASTOPEN),
        ))
        .child(switch_row(
            kit,
            field::S4_FRAGMENT,
            s.flag(field::S4_FRAGMENT),
        ))
        .child(switch_row(
            kit,
            field::S4_MULTIPATH,
            s.flag(field::S4_MULTIPATH),
        ))
        .child(text_row(kit, field::S4_TIMEOUT, s, "5"))
        .child(text_row(kit, field::S4_BIND, s, ""))
        .child(text_row(kit, field::S4_INET4, s, ""))
        .child(text_row(kit, field::S4_INET6, s, ""))
}

/// The old chain_block: the hop picker and the hop list. Only hops the
/// engine's own rules let stand are offered: `chain_hop_rule` decides per
/// row, and a chain row and a protocol no engine serves are never in the
/// list. The removed `custom-config` and `extra-core` kinds can no longer be
/// stored, so no row of either kind can reach it.
fn chain_block(form: &super::config::ConfigForm, kit: &'static Kit, layer: &mut Vec<El>) -> El {
    let hops = manyproxy_core::chain_nodes_of(&form.params.text);
    let mut options: Vec<ComboboxOption> = vec![ComboboxOption::new(
        "chain-pick-option-",
        t!("form.config.guided.chain-pick"),
    )];
    for candidate in form.hop_candidates() {
        options.push(ComboboxOption::new(
            format!("chain-pick-option-{}", candidate.id),
            format!("{} ({})", candidate.name, candidate.protocol),
        ));
    }
    let mut body = col()
        .key("config-chain-section")
        .w_full()
        .gap(12.0)
        .child(
            Combobox::new(
                "config-chain-pick",
                &form.sections.hop_pick,
                &options,
                |app: &mut crate::App| &mut app.form.sections.hop_pick,
            )
            .label(t!("form.config.guided.chain-pick-label"))
            .current(Some(&format!(
                "chain-pick-option-{}",
                form.sections.hop_pick()
            )))
            .placeholder(t!("form.config.guided.chain-pick"))
            .search_placeholder(t!("form.config.protocol.search"))
            .width(
                crate::forms::config::DIALOG_WIDTH
                    - crate::forms::config::DIALOG_BODY_PADDING * 2.0,
            )
            .on_choose(|app: &mut crate::App, id: &str, _| {
                app.form.sections.hop_pick_value =
                    id.trim_start_matches("chain-pick-option-").to_owned();
            })
            .build(kit, layer),
        )
        .child(small_button(
            kit,
            "config-chain-hop-add",
            t!("form.config.guided.chain-add"),
            t!("form.config.guided.chain-add-help"),
            |app: &mut crate::App| app.form.chain_hop_added(),
        ));
    if let Some(error) = &form.chain_error {
        body = body.child(
            text(error.clone())
                .key("config-chain-error")
                .role("status")
                .font(kit.ty.small)
                .color(crate::palette::tones(kit.dark).failed_text[0])
                .wrap(),
        );
    }
    if hops.is_empty() {
        body = body.child(
            text(t!("form.config.guided.chain-empty"))
                .key("config-chain-hops-empty")
                .font(kit.ty.small)
                .color(kit.c.text_muted)
                .wrap(),
        );
    } else {
        for (index, node) in hops.iter().enumerate() {
            body = body.child(chain_hop_row(form, node, index, kit));
        }
    }
    body
}

/// One hop's row: its label, and Replace and Remove.
fn chain_hop_row(
    form: &super::config::ConfigForm,
    node: &serde_json::Value,
    index: usize,
    kit: &'static Kit,
) -> El {
    let label = hop_label(node, index, form);
    row()
        .key(format!("config-chain-hop-{index}"))
        .w_full()
        .gap(8.0)
        .items_start()
        .child(
            text(label)
                .key(format!("config-chain-hop-{index}-label"))
                .font(kit.ty.ui)
                .grow(1.0)
                .wrap(),
        )
        .child(small_button(
            kit,
            &format!("config-chain-hop-replace-{index}"),
            t!("form.config.guided.chain-replace"),
            t!("form.config.guided.chain-replace-help"),
            move |app: &mut crate::App| app.form.chain_hop_replaced(index),
        ))
        .child(small_button(
            kit,
            &format!("config-chain-hop-remove-{index}"),
            t!("form.config.guided.chain-remove"),
            t!("form.config.guided.chain-remove-help"),
            move |app: &mut crate::App| app.form.chain_hop_removed(index),
        ))
}

/// One hop as the user reads it: `1. name (protocol)` for a row
/// reference, `1. marker (inline)` for a hand-written outbound.
fn hop_label(node: &serde_json::Value, index: usize, form: &super::config::ConfigForm) -> String {
    match node {
        serde_json::Value::String(id) => {
            let id = id.trim();
            match form.rows_snapshot.iter().find(|row| row.id == id) {
                Some(row) => format!("{}. {} ({})", index + 1, row.name, row.protocol),
                None => format!("{}. {id}", index + 1),
            }
        }
        serde_json::Value::Object(map) => {
            let marker = map
                .get("type")
                .or_else(|| map.get("protocol"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|marker| !marker.is_empty())
                .unwrap_or("outbound");
            format!("{}. {marker} (inline)", index + 1)
        }
        _ => format!("{}. hop", index + 1),
    }
}

/// The UUID field with its Generate button, for the protocols whose
/// credential is a UUID (vless, vmess, tuic, xray). The identity value
/// itself is `ConfigForm`'s; the button only fills it.
fn uuid_block(kit: &'static Kit, id_prefix: &str) -> El {
    let label = t!("form.config.guided.uuid-label").to_owned();
    let help = t!("form.config.guided.uuid-help").to_owned();
    dialog_field(
        kit,
        format!("config-field-{id_prefix}-uuid"),
        &label,
        false,
        Some(&help),
        field_control(
            format!("config-{id_prefix}-uuid"),
            small_button(
                kit,
                &format!("config-{id_prefix}-uuid-generate"),
                t!("form.config.generate"),
                t!("form.config.guided.uuid-generate-help"),
                |app: &mut crate::App| app.form.generate_uuid_identity(),
            ),
        ),
    )
}

/// The WireGuard private-key row with its Generate button. The private key
/// itself is the guided identity row's; the button fills it.
fn wg_key_row(kit: &'static Kit) -> El {
    let label = t!("form.config.guided.wg-key-label").to_owned();
    let help = t!("form.config.guided.wg-key-help").to_owned();
    dialog_field(
        kit,
        "config-field-wg-private-key",
        &label,
        false,
        Some(&help),
        field_control(
            "config-wg-private-key",
            small_button(
                kit,
                "config-wg-private-key-generate",
                t!("form.config.generate"),
                t!("form.config.guided.wg-key-generate-help"),
                |app: &mut crate::App| app.form.generate_wireguard_identity(),
            ),
        ),
    )
}

// --- The choice tables, from core's own constants where core has one ------

fn vless_flow_options() -> Vec<(&'static str, &'static str)> {
    vec![("", "form.config.choice.default-flow")]
}

fn encoding_options() -> Vec<(&'static str, &'static str)> {
    vec![("", "form.config.choice.default")]
}

fn network_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("tcp", "tcp"),
        ("ws", "ws"),
        ("httpupgrade", "httpupgrade"),
        ("http", "http"),
        ("grpc", "grpc"),
        ("quic", "quic"),
    ]
}

fn mux_mode_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("", "form.config.choice.keep-default"),
        ("on", "on"),
        ("off", "off"),
    ]
}

fn vmess_cipher_options() -> Vec<(&'static str, &'static str)> {
    VMESS_CIPHERS
        .iter()
        .map(|cipher| {
            let title = if *cipher == "auto" {
                "form.config.choice.auto-cipher"
            } else {
                cipher
            };
            (*cipher, title)
        })
        .collect()
}

fn ss_method_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.select-method")];
    items.extend(SS_METHODS.iter().map(|method| (*method, *method)));
    items
}

fn ss_plugin_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("", "form.config.choice.no-plugin"),
        ("obfs-local", "obfs-local"),
        ("v2ray-plugin", "v2ray-plugin"),
    ]
}

fn hy_auth_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> = vec![("", "form.config.choice.default")];
    items.extend(HY_AUTH_TYPES.iter().map(|marker| (*marker, *marker)));
    items
}

fn tuic_cc_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> = vec![("", "form.config.choice.select")];
    items.extend(TUIC_CC_MODES.iter().map(|mode| (*mode, *mode)));
    items
}

fn tuic_relay_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> = vec![("", "form.config.choice.select")];
    items.extend(TUIC_RELAY_MODES.iter().map(|mode| (*mode, *mode)));
    items
}

fn socks_version_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.select-version-blank5")];
    items.extend(SOCKS_VERSIONS.iter().map(|version| (*version, *version)));
    items
}

fn socks_network_options() -> Vec<(&'static str, &'static str)> {
    vec![("tcp", "tcp"), ("udp", "udp")]
}

fn naive_cc_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> = vec![("", "form.config.choice.select")];
    items.extend(NAIVE_CC_MODES.iter().map(|mode| (*mode, *mode)));
    items
}

fn snell_version_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.select-version-blank4")];
    items.extend(SNELL_VERSIONS.iter().map(|version| (*version, *version)));
    items
}

fn shadowtls_version_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.select-version-blank1")];
    items.extend(
        SHADOWTLS_VERSIONS
            .iter()
            .map(|version| (*version, *version)),
    );
    items
}

fn awg_version_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.select-version")];
    items.extend(AWG_VERSIONS.iter().map(|version| (*version, *version)));
    items
}

fn fp_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("", "form.config.choice.default-fp"),
        ("chrome", "chrome"),
        ("firefox", "firefox"),
        ("edge", "edge"),
        ("safari", "safari"),
        ("360", "360"),
        ("qq", "qq"),
        ("ios", "ios"),
        ("android", "android"),
        ("random", "random"),
        ("randomized", "randomized"),
    ]
}

fn xray_flow_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.default-flow")];
    items.extend(XRAY_FLOWS.iter().map(|flow| (*flow, *flow)));
    items
}

fn xray_network_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.select-network")];
    items.extend(XRAY_NETWORKS.iter().map(|network| (*network, *network)));
    items
}

fn xray_mux_options() -> Vec<(&'static str, &'static str)> {
    let mut items: Vec<(&'static str, &'static str)> =
        vec![("", "form.config.choice.keep-default")];
    items.extend(XRAY_MUX_MODES.iter().map(|mode| (*mode, *mode)));
    items
}
