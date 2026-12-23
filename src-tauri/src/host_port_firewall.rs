use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr};

#[derive(Deserialize)]
pub(super) struct Inventory {
    pub(super) rules: Vec<Rule>,
    profiles: Vec<Profile>,
    policies: Vec<Policy>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Interface {
    pub(super) address: Ipv4Addr,
    pub(super) name: String,
    pub(super) interface_index: u32,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Rule {
    pub(super) address: Ipv4Addr,
    pub(super) port: u16,
    pub(super) active: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    interface_index: u32,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Policy {
    name: String,
    enabled: bool,
    default_block: bool,
    default_allow: bool,
    block_all: bool,
    local_rules_allowed: bool,
    disabled_interfaces: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct InboundRules {
    rules: Vec<InboundRule>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct InboundRule {
    name: String,
    display_name: String,
    source: String,
    action: String,
    profiles: Vec<String>,
    program: String,
    protocol: String,
    local_addresses: Vec<String>,
    local_ports: Vec<String>,
    remote_addresses: Vec<String>,
    remote_ports: Vec<String>,
    interface_aliases: Vec<String>,
    scoped: bool,
    authenticated_bypass: bool,
}

fn local_address_matches(value: &str, address: Ipv4Addr) -> Option<bool> {
    if value.eq_ignore_ascii_case("any") || value == "*" { return Some(true); }
    if let Ok(exact) = value.parse::<IpAddr>() { return Some(exact == IpAddr::V4(address)); }
    if let Some((base, width)) = value.split_once('/') {
        return match base.parse::<IpAddr>().ok()? {
            IpAddr::V6(_) => Some(false),
            IpAddr::V4(base) => {
                let bits = width.parse::<u32>().ok()?;
                let mask = if bits == 0 { 0 } else { u32::MAX.checked_shl(32u32.checked_sub(bits)?)? };
                Some(u32::from(base) & mask == u32::from(address) & mask)
            }
        };
    }
    if let Some((first, last)) = value.split_once('-') {
        return match (first.parse::<IpAddr>().ok()?, last.parse::<IpAddr>().ok()?) {
            (IpAddr::V4(first), IpAddr::V4(last)) => Some((first..=last).contains(&address)),
            _ => Some(false),
        };
    }
    None
}

fn local_port_matches(value: &str, port: u16) -> Option<bool> {
    if value.eq_ignore_ascii_case("any") || value == "*" { return Some(true); }
    if let Ok(exact) = value.parse::<u16>() { return Some(exact == port); }
    let (first, last) = value.split_once('-')?;
    Some((first.parse::<u16>().ok()?..=last.parse::<u16>().ok()?).contains(&port))
}

fn scope_matches(values: &[String], matches: impl Fn(&str) -> Option<bool>) -> Option<bool> {
    if values.is_empty() { return Some(true); }
    let mut uncertain = false;
    for value in values {
        match matches(value) {
            Some(true) => return Some(true),
            None => uncertain = true,
            Some(false) => {}
        }
    }
    if uncertain { None } else { Some(false) }
}

impl Inventory {
    pub(super) fn assess<'a>(&'a self, interface: &Interface, port: u16, inbound: Option<&InboundRules>)
        -> (&'static str, Option<&'a str>, Vec<Value>) {
        let profile = self.profiles.iter().find(|profile| profile.interface_index == interface.interface_index)
            .map(|profile| profile.name.as_str());
        let Some(policy) = self.policies.iter().find(|policy| Some(policy.name.as_str()) == profile) else {
            return ("unknown", profile, vec![]);
        };
        if !policy.enabled || policy.disabled_interfaces.iter().any(|alias| alias.eq_ignore_ascii_case(&interface.name)) {
            return ("disabled", profile, vec![]);
        }
        if policy.block_all { return ("policyBlock", profile, vec![]); }
        let Some(inbound) = inbound else { return ("unknown", profile, vec![]); };
        let owned = self.rules.iter().find(|rule| rule.address == interface.address && rule.port == port);
        let owned_active = policy.local_rules_allowed && owned.is_some_and(|rule| rule.active);
        let mut allow = owned_active;
        let mut scoped_allow = false;
        let mut block = false;
        let mut scoped = false;
        let mut verdict_rules = Vec::new();
        for rule in &inbound.rules {
            if !policy.local_rules_allowed && rule.source.eq_ignore_ascii_case("Local") { continue; }
            if !rule.profiles.iter().any(|name| name.eq_ignore_ascii_case("any") || Some(name.as_str()) == profile) ||
                !rule.interface_aliases.iter().any(|alias| alias.eq_ignore_ascii_case("any") || alias.eq_ignore_ascii_case(&interface.name))
                    && !rule.interface_aliases.is_empty() {
                continue;
            }
            let address_match = scope_matches(&rule.local_addresses, |value| local_address_matches(value, interface.address));
            let port_match = scope_matches(&rule.local_ports, |value| local_port_matches(value, port));
            if address_match == Some(false) || port_match == Some(false) { continue; }
            let conditional = rule.scoped || address_match.is_none() || port_match.is_none();
            match rule.action.as_str() {
                "Block" => {
                    block = true;
                    scoped |= conditional;
                }
                "Allow" => {
                    allow |= !conditional;
                    scoped_allow |= conditional;
                    scoped |= conditional;
                }
                _ => continue,
            }
            verdict_rules.push(json!({"rule":rule,"conditional":conditional}));
        }
        let state = if block && (allow || scoped_allow) { "ruleConflict" }
            else if block { "ruleBlocked" }
            else if owned_active { "ruleActive" }
            else if allow { "externalAllow" }
            else if scoped { "ruleScoped" }
            else if owned.is_some() { "ruleInactive" }
            else if policy.default_block { "defaultBlock" }
            else if policy.default_allow { "defaultAllow" }
            else { "unknown" };
        (state, profile, verdict_rules)
    }
}
