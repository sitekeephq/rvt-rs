//! `rvt-ifc --hidden-in-view`: the elements a 3D view hides lose their body,
//! keep their entity, and the diagnostics say what was done
//! (`src/ifc/hidden_in_view.rs`, `docs/export-diagnostics.md`).
//!
//! The synthetic tier-one corpus holds no view records, so on it the switch
//! must change nothing in the IFC and say why in the diagnostics: a view that
//! is not found never fails the conversion. A real project with a view that
//! hides elements runs where `RVT_HIDDEN_IN_VIEW_FILE` names one (no such file
//! is redistributable); it skips otherwise.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nonce}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs rvt-ifc on `input` with `extra`; the IFC text and the diagnostics.
fn export(input: &Path, dir: &Path, name: &str, extra: &[&str]) -> (String, Value) {
    let output = dir.join(format!("{name}.ifc"));
    let diagnostics = dir.join(format!("{name}.json"));
    let run = Command::new(env!("CARGO_BIN_EXE_rvt-ifc"))
        .arg(input)
        .arg("-o")
        .arg(&output)
        .arg("--allow-partial")
        .arg("--diagnostics")
        .arg(&diagnostics)
        .args(extra)
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    (
        std::fs::read_to_string(output).unwrap(),
        serde_json::from_slice(&std::fs::read(diagnostics).unwrap()).unwrap(),
    )
}

#[test]
fn a_file_without_the_view_converts_as_before_and_says_why() {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("corpus/tier1/architectural-2024/architectural-2024.rvt");
    let dir = temp_dir("rvt-hidden-in-view");
    let (plain, plain_report) = export(&input, &dir, "plain", &[]);
    let (asked, report) = export(&input, &dir, "asked", &["--hidden-in-view"]);
    assert_eq!(plain, asked, "a view not found changes nothing in the IFC");
    assert!(plain_report.get("hidden_in_view").is_none());
    let entry = &report["hidden_in_view"];
    assert_eq!(entry["view"], "{3D}");
    assert_ne!(entry["status"], "applied");
    assert_eq!(entry["hidden"], 0);
    assert!(entry["reason"].as_str().is_some_and(|r| !r.is_empty()));
    // A named view, the same.
    let (_, named) = export(&input, &dir, "named", &["--hidden-in-view", "Site 3D"]);
    assert_eq!(named["hidden_in_view"]["view"], "Site 3D");
    assert_eq!(named["hidden_in_view"]["hidden"], 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// `(Tag, Representation)` of each `IfcElement` instance whose `Tag` is set.
fn tags(step: &str) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for line in step.lines() {
        let Some((_, body)) = line.split_once('=') else {
            continue;
        };
        let Some((_, args)) = body.split_once('(') else {
            continue;
        };
        let (mut fields, mut current, mut quoted, mut depth) =
            (Vec::new(), String::new(), false, 0);
        for c in args.chars() {
            match c {
                '\'' => quoted = !quoted,
                '(' if !quoted => depth += 1,
                ')' if !quoted => depth -= 1,
                ',' if !quoted && depth == 0 => {
                    fields.push(std::mem::take(&mut current));
                    continue;
                }
                _ => {}
            }
            current.push(c);
        }
        fields.push(current);
        if fields.len() > 8 {
            let tag = fields[7].trim().trim_matches('\'');
            if !tag.is_empty() && tag.bytes().all(|b| b.is_ascii_digit()) {
                out.insert(tag.to_string(), fields[6].trim().to_string());
            }
        }
    }
    out
}

#[test]
fn elements_hidden_in_a_real_view_lose_their_body_only() {
    let Some(input) = std::env::var_os("RVT_HIDDEN_IN_VIEW_FILE").map(PathBuf::from) else {
        eprintln!("skipping: RVT_HIDDEN_IN_VIEW_FILE is not set");
        return;
    };
    let view = std::env::var("RVT_HIDDEN_IN_VIEW_NAME").unwrap_or_else(|_| "{3D}".into());
    let dir = temp_dir("rvt-hidden-in-view-real");
    let (plain, plain_report) = export(&input, &dir, "plain", &[]);
    let (asked, report) = export(&input, &dir, "asked", &["--hidden-in-view", &view]);
    let entry = &report["hidden_in_view"];
    assert_eq!(entry["status"], "applied", "{entry}");
    let hidden: Vec<String> = entry["element_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_u64().unwrap().to_string())
        .collect();
    assert!(!hidden.is_empty(), "the view hides no exported element");
    // Copies that share a Tag (a multistory stair's) are each counted.
    let count = entry["hidden"].as_u64().unwrap() as usize;
    assert!(count >= hidden.len());
    let (before, after) = (tags(&plain), tags(&asked));
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "every element keeps its entity"
    );
    for (tag, representation) in &after {
        if hidden.contains(tag) {
            assert_eq!(representation, "$", "{tag} keeps a body");
        } else {
            assert_eq!(
                (before[tag] == "$"),
                (representation == "$"),
                "{tag} changed its body"
            );
        }
    }
    assert_eq!(
        asked
            .matches("IFCPROPERTYSINGLEVALUE('HiddenInView'")
            .count(),
        count
    );
    assert_eq!(
        plain_report["exported"]["building_elements"],
        report["exported"]["building_elements"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}
