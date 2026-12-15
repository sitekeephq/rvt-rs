//! Where a stair run's and a landing's material is held.
//!
//! FACT under test: a run's or landing's material is not on its own record but
//! a parameter of its type (`StairsRunType`, `StairsLandingType`), held in the
//! type's `ParamValueSetElementId` as a `MaterialElem`'s ElementId, the way a
//! ramp type holds its material (#2186).
//!
//! Output, for every record of the classes asked for (default: the stair part
//! types):
//!   record <id> <class> name=<SymbolInfo m_name, or ->
//!   record <id> field <object class> <name> <value as JSON, cut at 300 characters>   (with --fields)
//!   record <id> elemid <paramId> <value>        one per ParamValueSetElementId entry
//! then for each ElementId value named:
//!   target <id> record <class> name=<first m_name>
//!
//! Usage:
//!   cargo run --profile ci -p rvt-probes --example probe_stair_part_materials -- MODEL.rvt [--fields] [CLASS ...]

use std::collections::BTreeSet;

use rvt::RevitFile;
use rvt::research::graph_value::Fv;
use rvt::research::native_document::{Options, extract_graphs};

fn id_of(value: &Fv) -> Option<i64> {
    value.get("m_id")?.get("m_id64")?.as_i64()
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: MODEL.rvt [--fields] [CLASS ...]");
    let rest: Vec<String> = args.collect();
    let fields_too = rest.iter().any(|a| a == "--fields");
    let mut classes: BTreeSet<String> = rest.into_iter().filter(|a| a != "--fields").collect();
    if classes.is_empty() {
        classes = ["StairsRunType", "StairsLandingType", "StairsType"]
            .map(String::from)
            .into();
    }
    let mut rf = RevitFile::open(&path)?;
    let mut targets: BTreeSet<u64> = BTreeSet::new();
    extract_graphs(
        &mut rf,
        &Options {
            selected_classes: classes,
            ..Options::default()
        },
        |record| {
            let id = record.identity.element_id;
            let Some(graph) = record.graph.as_ref() else {
                return Ok(());
            };
            let class = record.class_name.clone().unwrap_or_default();
            let name = graph
                .objects
                .iter()
                .find(|o| o.class_name == "SymbolInfo")
                .and_then(|o| o.fields.get("m_name")?.as_str())
                .unwrap_or("-");
            println!("record {id} {class} name={name}");
            for object in &graph.objects {
                let Some(fields) = object.fields.as_object() else {
                    continue;
                };
                if fields_too {
                    for (name, value) in fields {
                        let cut: String = value.to_string().chars().take(300).collect();
                        println!("record {id} field {} {name} {cut}", object.class_name);
                    }
                }
                if object.class_name != "ParamValueSetElementId" {
                    continue;
                }
                let Some(entries) = fields.get("m_paramSet").and_then(|v| v.as_array()) else {
                    continue;
                };
                for entry in entries {
                    let (Some(param), Some(value)) = (
                        entry.get("m_paramId").and_then(id_of),
                        entry.get("m_value").and_then(id_of),
                    ) else {
                        continue;
                    };
                    println!("record {id} elemid {param} {value}");
                    if let Ok(value) = u64::try_from(value) {
                        targets.insert(value);
                    }
                }
            }
            Ok(())
        },
    )?;
    extract_graphs(
        &mut rf,
        &Options {
            selected_ids: targets.clone(),
            ..Options::default()
        },
        |record| {
            let id = record.identity.element_id;
            if !targets.contains(&id) {
                return Ok(());
            }
            let class = record.class_name.clone().unwrap_or_default();
            let name = record
                .graph
                .as_ref()
                .and_then(|graph| {
                    graph
                        .objects
                        .iter()
                        .find_map(|o| o.fields.get("m_name").and_then(|v| v.as_str()))
                })
                .unwrap_or("-");
            println!("target {id} record {class} name={name}");
            Ok(())
        },
    )?;
    Ok(())
}
