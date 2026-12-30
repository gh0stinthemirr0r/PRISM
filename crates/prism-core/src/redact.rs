//! Removing secrets from configuration before a person, a file or a log sees it.

use regex::{Captures, Regex};
use std::borrow::Cow;
use std::sync::LazyLock;

pub const MASK: &str = "‹hidden›";

/// Each pattern keeps everything except the group named `s`, which is a secret.
static SECRETS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // enable secret 9 $9$…  ·  username x privilege 15 secret 9 …
        r"(?i)^(\s*(?:no )?(?:enable|username \S+).*?\b(?:secret|password)\s+(?:\d+\s+)?)(?P<s>\S.*)$",
        // line and neighbor passwords:  password 7 0822455D0A16
        r"(?i)^(.*\bpassword\s+(?:\d+\s+)?)(?P<s>\S+)()$",
        // tacacs/radius keys, including `server 10.0.0.1 key 7 …`
        r"(?i)^(.*\b(?:server-key|key|key-string|pac key|ascii|psk|shared-secret)\s+(?:[0-9]\s+)?)(?P<s>\S+)()$",
        r"(?i)^(\s*crypto isakmp key\s+(?:\d\s+)?)(?P<s>\S+)(.*)$",
        r"(?i)^(\s*snmp-server community\s+)(?P<s>\S+)(.*)$",
        // v1/v2c trap receivers carry the community as the last word
        r"(?i)^(\s*snmp-server host \S+ (?:vrf \S+ )?(?:(?:traps|informs) )?(?:version (?:1|2c) )?)(?P<s>[^v\s]\S*|v[^e\s]\S*)(.*)$",
        r"(?i)^(.*\bmd5\s+(?:\d\s+)?)(?P<s>\S+)(.*)$",
        r"(?i)^(\s*ip ospf authentication-key\s+(?:\d\s+)?)(?P<s>\S+)(.*)$",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("static pattern is valid"))
    .collect()
});

static SNMP_USER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(auth (?:md5|sha\S*)|priv (?:des|3des|aes(?:[ -]\d+)?))\s+(\S+)")
        .expect("static pattern is valid")
});

/// The secret in a line and what is around it, for every command but `snmp-server user`.
fn secret(text: &str) -> Option<Captures<'_>> {
    let trimmed = text.trim_start();
    // `key 1` opens a key-chain entry and `service password-encryption` is a switch.
    let numbered = trimmed
        .strip_prefix("key ")
        .is_some_and(|n| n.len() <= 5 && n.chars().all(|c| c.is_ascii_digit()));
    if numbered || trimmed.starts_with("key chain") || trimmed.starts_with("service ") {
        return None;
    }
    SECRETS.iter().find_map(|re| re.captures(text))
}

fn is_snmp_user(text: &str) -> bool {
    text.trim_start().to_ascii_lowercase().starts_with("snmp-server user")
}

/// Mask the secrets in one configuration line.
pub fn line(text: &str) -> Cow<'_, str> {
    if is_snmp_user(text) {
        return SNMP_USER.replace_all(text, |c: &Captures| format!("{} {MASK}", &c[1]));
    }
    match secret(text) {
        Some(c) => {
            let tail = c.get(3).map_or("", |m| m.as_str());
            Cow::Owned(format!("{}{MASK}{tail}", &c[1]))
        }
        None => Cow::Borrowed(text),
    }
}

/// Whether a line sets a password as somebody typed it. A device shows it in another form,
/// such as `secret 9 $9$…`. Communities do not count, because those are shown as they are.
pub fn is_plain_password(text: &str) -> bool {
    let trimmed = text.trim_start().to_ascii_lowercase();
    if is_snmp_user(text) {
        return SNMP_USER.is_match(text) && !trimmed.contains(" localizedkey");
    }
    if ["no ", "snmp-server community", "snmp-server host"].iter().any(|p| trimmed.starts_with(p)) {
        return false;
    }
    secret(text).is_some_and(|c| {
        let is_form = |w: &str| w.bytes().all(|b| b.is_ascii_digit()) && w != "0";
        let before = c[1].split_whitespace().next_back().is_some_and(is_form);
        // `ntp authentication-key 1 md5 060506324F41 7`
        !before && c.get(3).is_none_or(|tail| tail.as_str().trim() != "7")
    })
}

/// Mask a whole configuration, certificate bodies included.
pub fn config(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_certificate = false;
    for l in text.lines() {
        let trimmed = l.trim();
        if in_certificate {
            if trimmed.eq_ignore_ascii_case("quit") {
                in_certificate = false;
                out.push_str(l);
                out.push('\n');
            }
            continue;
        }
        out.push_str(&line(l));
        out.push('\n');
        if l.starts_with(' ') && trimmed.starts_with("certificate ") {
            in_certificate = true;
            out.push_str("  ");
            out.push_str(MASK);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_secret_is_masked() {
        for (before, secret) in [
            ("enable secret 9 $9$abc$defghijk", "$9$abc"),
            ("enable password cisco123", "cisco123"),
            ("username admin privilege 15 secret 9 $9$xyz$qqq", "$9$xyz"),
            ("username svc password 7 0822455D0A16", "0822455D0A16"),
            (" password 7 13061E010803", "13061E010803"),
            (" neighbor 10.0.0.1 password 7 0822455D0A16", "0822455D0A16"),
            (" key 7 0337572B035E731F1A5C", "0337572B"),
            ("tacacs-server key 7 0337572B035E", "0337572B"),
            ("tacacs-server host 10.0.0.9 key SuperSecret", "SuperSecret"),
            (" pac key 7 104D000A0618", "104D000A"),
            ("  key-string 7 070C285F4D06", "070C285F"),
            ("snmp-server community s3cr3tRO RO 10", "s3cr3tRO"),
            ("snmp-server host 10.1.1.5 version 2c s3cr3tRO", "s3cr3tRO"),
            ("snmp-server host 10.1.1.5 traps s3cr3tRO", "s3cr3tRO"),
            ("snmp-server user nms NMS v3 auth sha AuthPass1 priv aes 128 PrivPass1", "AuthPass1"),
            ("snmp-server user nms NMS v3 auth sha AuthPass1 priv aes 128 PrivPass1", "PrivPass1"),
            ("ntp authentication-key 1 md5 060506324F41 7", "060506324F41"),
            (" ip ospf message-digest-key 1 md5 7 0822455D0A16", "0822455D0A16"),
            ("crypto isakmp key VpnKey123 address 0.0.0.0", "VpnKey123"),
        ] {
            let after = line(before);
            assert!(!after.contains(secret), "{before} → {after}");
            assert!(after.contains(MASK), "{before} → {after}");
        }
    }

    #[test]
    fn a_password_as_it_was_typed_is_told_from_what_a_device_shows() {
        for typed in [
            "enable secret cisco123",
            "username ann privilege 15 secret Winter2026",
            "username ann algorithm-type scrypt secret Winter2026",
            "username ann password 0 Winter2026",
            " password cisco",
            " key SuperSecret",
            "tacacs-server host 10.0.0.9 key SuperSecret",
            "ntp authentication-key 1 md5 SuperSecret",
            " ip ospf message-digest-key 1 md5 SuperSecret",
            "snmp-server user ann network-admin auth sha Pass1234 priv Pass1234",
        ] {
            assert!(is_plain_password(typed), "{typed}");
        }
        for shown in [
            "enable secret 9 $9$abc$defghijk",
            "username ann privilege 15 secret 9 $9$abc$defghijk",
            "username ann password 5 $5$abc$def role network-admin",
            " password 7 13061E010803",
            " key 7 0337572B035E",
            " key 1",
            "key chain OSPF",
            "ntp authentication-key 1 md5 060506324F41 7",
            " ip ospf message-digest-key 1 md5 7 0822455D0A16",
            "snmp-server user ann network-admin auth md5 0xabc priv 0xabc localizedkey",
            "snmp-server community public RO",
            "snmp-server host 10.1.1.5 version 2c public",
            "no enable password",
            "service password-encryption",
            "no username ann",
            " description password 1234 is wrong",
        ] {
            assert!(!is_plain_password(shown), "{shown}");
        }
    }

    #[test]
    fn ordinary_lines_are_untouched() {
        for l in [
            "service password-encryption",
            "key chain OSPF",
            " key 1",
            " description key contact is Sam",
            "snmp-server host 10.1.1.5 version 3 priv NMSUSER",
            "ntp server 10.0.0.1",
            " switchport access vlan 20",
            "aaa authentication login default group tacacs+ local",
            "crypto pki trustpoint TP-self-signed-1",
            "ip ssh version 2",
        ] {
            assert_eq!(line(l), l);
        }
    }

    #[test]
    fn certificates_are_dropped_and_context_survives() {
        let t = "crypto pki certificate chain TP\n certificate self-signed 01\n  30820330 30820218\n  A0030201 02020101\n  \tquit\nhostname X\n";
        let r = config(t);
        assert!(!r.contains("30820330"));
        assert!(r.contains("hostname X"));
        assert!(r.contains("quit"));
    }
}
