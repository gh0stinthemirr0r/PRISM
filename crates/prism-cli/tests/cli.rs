//! The command line as a pipeline sees it: exit codes, output, and no secrets in either.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GOOD: &str =
    "hostname LAB-SW01\n!\ninterface Vlan10\n ip address 192.0.2.5 255.255.255.0\n!\nend\n";
const BAD: &str = "hostname LAB-SW02\n!\nip http server\nsnmp-server community private RW\n!\n\
                   interface Vlan10\n ip address 192.0.2.6 255.255.255.0\n!\nend\n";
/// One rule, so that new built-in rules do not change what these tests expect.
const PACK: &str = r#"{ "id": "mine", "name": "Mine", "version": "1", "description": "", "rules": [
  { "id": "no-http", "title": "No HTTP", "severity": "medium", "scope": "device",
    "check": { "kind": "absent", "pattern": "^ip http server$" }, "rationale": "Clear text." } ] }"#;

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().expect("temporary folder"))
    }
    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, text).expect("written");
        path
    }
}

fn prism(args: &[&str], paths: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_prism")).args(args).args(paths).output().expect("started")
}

fn code(o: &Output) -> i32 {
    o.status.code().expect("ended by itself")
}

#[test]
fn a_finding_a_clean_file_and_an_unreadable_one_differ() {
    let dir = Folder::new();
    let (good, bad) = (dir.put("good.cfg", GOOD), dir.put("bad.cfg", BAD));
    let missing = dir.0.path().join("missing.cfg");
    assert_eq!(code(&prism(&["check", "--fail-on", "never"], &[&bad])), 0);
    assert_eq!(code(&prism(&["check", "--fail-on", "critical"], &[&bad])), 1);
    assert_eq!(code(&prism(&["check"], &[&missing])), 2);
    let empty = dir.put("empty.cfg", "nothing that looks like a switch\n");
    assert_eq!(code(&prism(&["check"], &[&empty])), 2);

    let pack = dir.put("mine.json", PACK);
    let mine = |file: &Path, level: &str| {
        let out =
            prism(&["check", "--format", "json", "--fail-on", level, "--policy"], &[&pack, file]);
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        (code(&out), report.to_string().contains("no-http"))
    };
    assert_eq!(mine(&bad, "never"), (0, true));
    assert!(!mine(&good, "never").1);
    let broken = dir.put("broken.json", "{");
    assert_eq!(code(&prism(&["check", "--policy"], &[&broken, &good])), 2);
}

#[test]
fn no_format_shows_a_secret() {
    let dir = Folder::new();
    let bad = dir.put("bad.cfg", &BAD.replace("private", "Tr0ub4dor"));
    for format in ["text", "json", "sarif"] {
        let out = prism(&["check", "--format", format], &[&bad]);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(text.len() > 100, "{format} says something");
        assert!(!text.contains("Tr0ub4dor"), "{format}: {text}");
    }
    let other = dir.put("other.cfg", &BAD.replace("private", "0therS3cret"));
    let out = prism(&["diff"], &[&bad, &other]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("snmp-server community"), "{text}");
    assert!(!text.contains("Tr0ub4dor") && !text.contains("0therS3cret"), "{text}");
}

#[test]
fn sarif_is_what_code_scanning_expects() {
    let dir = Folder::new();
    let out = prism(&["check", "--format", "sarif"], &[&dir.put("bad.cfg", BAD)]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["version"], "2.1.0");
    let run = &report["runs"][0];
    let rules: Vec<&str> = run["tool"]["driver"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    let results = run["results"].as_array().unwrap();
    assert!(!results.is_empty());
    for r in results {
        assert!(rules.contains(&r["ruleId"].as_str().unwrap()), "{r}");
        assert!(["error", "warning", "note"].contains(&r["level"].as_str().unwrap()), "{r}");
        assert!(!r["message"]["text"].as_str().unwrap().is_empty());
        let place = &r["locations"][0]["physicalLocation"];
        assert!(place["artifactLocation"]["uri"].as_str().unwrap().ends_with("bad.cfg"), "{r}");
        assert!(place["region"]["startLine"].as_u64().is_none_or(|l| l > 0), "{r}");
    }
}

#[test]
fn a_comparison_answers_like_diff() {
    let dir = Folder::new();
    let (good, bad) = (dir.put("good.cfg", GOOD), dir.put("bad.cfg", BAD));
    assert_eq!(code(&prism(&["diff"], &[&good, &good])), 0);
    assert_eq!(code(&prism(&["diff"], &[&good, &bad])), 1);
    assert_eq!(code(&prism(&["diff"], &[&good, &dir.0.path().join("missing.cfg")])), 2);
}

#[test]
fn evidence_that_is_none_is_refused() {
    let dir = Folder::new();
    assert_eq!(code(&prism(&["verify"], &[&dir.put("e.json", "{}")])), 2);
}
