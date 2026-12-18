//! `rvt-ifc --views-json`: the project's 3D views, the one its Publish
//! Settings open, and what each one hides (`src/ifc/publish_set.rs`,
//! `docs/views.md`).
//!
//! On the synthetic tier-one corpus the switch must leave the IFC unchanged,
//! byte for byte, and still write a views file that says what it found. On
//! Autodesk's Snowdon Towers 2024 samples (not redistributable: fetched by
//! `tools/fetch-autodesk-samples.sh DIR 2024 2024 snowdon_towers_sample_...`
//! into the directory `RVT_AUTODESK_SAMPLES_DIR` names; skipped without it) the
//! default view is the first 3D view of each model's Publish Settings, and the
//! views' hidden lists are the ones measured when the reader was written.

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

/// Runs rvt-ifc on `input`; the IFC text and, with `views`, the views file.
fn export(input: &Path, dir: &Path, name: &str, views: bool) -> (String, Option<Value>) {
    let output = dir.join(format!("{name}.ifc"));
    let views_path = dir.join(format!("{name}.views.json"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_rvt-ifc"));
    command
        .arg(input)
        .arg("-o")
        .arg(&output)
        .arg("--allow-partial")
        .env("SOURCE_DATE_EPOCH", "0");
    if views {
        command.arg("--views-json").arg(&views_path);
    }
    let run = command.output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let views =
        views.then(|| serde_json::from_slice(&std::fs::read(&views_path).unwrap()).unwrap());
    (std::fs::read_to_string(output).unwrap(), views)
}

#[test]
fn the_views_file_leaves_the_ifc_unchanged() {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("corpus/tier1/architectural-2024/architectural-2024.rvt");
    let dir = temp_dir("rvt-views-json");
    let (plain, _) = export(&input, &dir, "plain", false);
    let (asked, views) = export(&input, &dir, "asked", true);
    assert_eq!(plain, asked, "the views file changes nothing in the IFC");
    let views = views.unwrap();
    assert_eq!(views["schema"], "rvt-rs/revit-views/1");
    assert!(views["views"].is_array());
    assert!(views["publish"]["status"].is_string());
    // A default view is one of the views listed, or there is none.
    match views["default_view"].as_u64() {
        Some(id) => assert!(
            views["views"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"] == id && v["default"] == true)
        ),
        None => assert!(views["default_source"].is_null()),
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_views_file_is_not_written_anonymized() {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("corpus/tier1/architectural-2024/architectural-2024.rvt");
    let dir = temp_dir("rvt-views-json-anon");
    let run = Command::new(env!("CARGO_BIN_EXE_rvt-ifc"))
        .arg(&input)
        .arg("-o")
        .arg(dir.join("x.ifc"))
        .arg("--anonymize")
        .arg("--views-json")
        .arg(dir.join("x.views.json"))
        .output()
        .unwrap();
    assert!(
        !run.status.success(),
        "--views-json holds the project's names"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// One view of a views file: `(name, published, default, hidden count)`.
fn view(views: &Value, name: &str) -> (bool, bool, usize) {
    let view = views["views"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("no view {name:?}"));
    (
        view["published"].as_bool().unwrap(),
        view["default"].as_bool().unwrap(),
        view["hidden"].as_array().unwrap().len(),
    )
}

/// `(file, default view, 3D views listed, published 3D views, (view, published, hidden) checked)`
type SnowdonCase<'a> = (&'a str, &'a str, usize, usize, &'a [(&'a str, bool, usize)]);

#[test]
fn snowdon_opens_the_first_published_3d_view() {
    let Some(dir) = std::env::var_os("RVT_AUTODESK_SAMPLES_DIR").map(PathBuf::from) else {
        eprintln!("skipping: RVT_AUTODESK_SAMPLES_DIR is not set");
        return;
    };
    let out = temp_dir("rvt-views-snowdon");
    let cases: [SnowdonCase; 3] = [
        (
            "2024-snowdon_towers_sample_hvac.rvt",
            "3D HVAC Layout",
            3,
            1,
            &[("3D HVAC Layout", true, 0), ("{3D}", false, 0)],
        ),
        (
            "2024-snowdon_towers_sample_structural.rvt",
            "Structure Only",
            13,
            12,
            &[
                ("Structure Only", true, 0),
                ("Structure Foundations", true, 1199),
                ("Structure Framing", true, 256),
            ],
        ),
        (
            "2024-snowdon_towers_sample_architectural.rvt",
            "Coord - Arch Walls",
            37,
            5,
            &[
                ("Coord - Arch Walls", true, 4805),
                ("Coord - Arch Residential Cores", false, 4775),
                ("{3D}", false, 0),
            ],
        ),
    ];
    for (file, default, listed, published, checked) in cases {
        let path = dir.join(file);
        if !path.exists() {
            eprintln!("skipping {file}: not in RVT_AUTODESK_SAMPLES_DIR");
            continue;
        }
        let (_, views) = export(&path, &out, file, true);
        let views = views.unwrap();
        assert_eq!(views["default_source"], "publish", "{file}");
        assert_eq!(views["publish"]["status"], "read", "{file}");
        let all = views["views"].as_array().unwrap();
        assert_eq!(all.len(), listed, "{file}");
        assert_eq!(
            all.iter().filter(|v| v["published"] == true).count(),
            published,
            "{file}"
        );
        // Published views come first, the default among them.
        assert_eq!(all[0]["name"], default, "{file}");
        assert!(view(&views, default).1, "{file}");
        assert_eq!(
            views["starting_view_is_3d"], false,
            "{file}: the Starting View is a sheet"
        );
        for (name, is_published, hidden) in checked {
            let (p, _, h) = view(&views, name);
            assert_eq!((p, h), (*is_published, *hidden), "{file}: {name}");
        }
        // Every view says what it does not apply, and every camera is a unit frame.
        for v in all {
            assert_eq!(
                v["not_applied"],
                serde_json::json!(["phase_filter", "view_filters", "section_box"])
            );
            if let Some(camera) = v["camera"].as_object() {
                let len = |key: &str| {
                    camera[key]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|x| x.as_f64().unwrap().powi(2))
                        .sum::<f64>()
                        .sqrt()
                };
                assert!((len("direction") - 1.0).abs() < 1e-3, "{file}");
                assert!((len("up") - 1.0).abs() < 1e-3, "{file}");
            }
        }
        // Camera views are perspective, {3D} is not.
        if file.contains("architectural") {
            let camera = |name: &str| {
                all.iter().find(|v| v["name"] == name).unwrap()["camera"]["perspective"].clone()
            };
            assert_eq!(camera("Camera at Kitchen 01"), true);
            assert_eq!(camera("{3D}"), false);
        }
    }
    std::fs::remove_dir_all(out).unwrap();
}
