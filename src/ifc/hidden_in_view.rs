//! The elements a 3D view hides with "Hide in View > Elements"
//! (`ExportOptions::hidden_in_view`, `rvt-ifc --hidden-in-view`).
//!
//! A Revit project keeps each 3D view as a `DBView3d` record on channel 102
//! (`docs/views.md`). Its object graph embeds a `HiddenElementsViewSettings`
//! object whose `m_hiddenElements` lists the ElementIds hidden in that view one
//! by one; the view's root also has `m_explicitlyHiddenElements`, read as well.
//! Hidden categories, view filters, the view's phase and section box are other
//! fields and are not read here.
//!
//! The view is found by its `m_viewName`, exactly, among the 3D views that are
//! not templates. Revit's default 3D view is the one view Revit names itself:
//! its root has `m_named` false, and it is called `{3D}`, also in a localised
//! Revit (measured on a Turkish Revit 2027 save). When `{3D}` is asked for and
//! no view has that name, the one unnamed 3D view that is not a template is
//! taken; with none, or several (a workshared model keeps one `{3D - user}`
//! view per user, each unnamed), the view is reported as not found.
//!
//! An element the view hides keeps its entity, its properties and its
//! relations: only its body goes, as Revit draws nothing for it in that view,
//! and it carries `HiddenInView` (the view's name) in the
//! [`ELEMENT_RECORD_PROPERTY_SET`]. The parts of a hidden whole (a stair's
//! runs, a curtain wall's panels, a ramp's flight: `IfcRelAggregates`) go with
//! it, as Revit hides them with it. Nothing else changes: a door hosted in a
//! hidden wall stays, as it does in Revit.
//!
//! The record layout is measured on Revit 2027 saves; the reader runs on every
//! release whose native records frame (Revit 2015 to 2027). Where the view is
//! missing or its record does not hold the list, the export goes ahead
//! unchanged and the diagnostics say why ([`HiddenInView::status`]).

use std::collections::BTreeSet;

use super::IfcModel;
use super::entities::{IfcEntity, Property, PropertySet, PropertyValue};
use super::export_content::ELEMENT_RECORD_PROPERTY_SET;
use crate::RevitFile;
use crate::graph_value::Fv;
use crate::native_document::{NATIVE_RELEASES, Options, extract_graphs};

/// The name of Revit's default 3D view, which `rvt-ifc --hidden-in-view`
/// with no value asks for.
pub const DEFAULT_3D_VIEW: &str = "{3D}";

/// Property of the [`ELEMENT_RECORD_PROPERTY_SET`] of an element the view
/// named by `rvt-ifc --hidden-in-view` hides: the view's name. The element has
/// no body.
pub const HIDDEN_IN_VIEW_PROPERTY: &str = "HiddenInView";

/// What came of asking for a view's hidden elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HiddenInViewStatus {
    /// The view was found and its list read; `hidden` elements lost their body.
    Applied,
    /// No 3D view that is not a template has the name (`reason` says what
    /// was looked at).
    ViewNotFound,
    /// The view's records could not be read, or the view's record holds no
    /// list of hidden elements (`reason`). Nothing was hidden.
    NotRead,
}

/// The view `rvt-ifc --hidden-in-view` named and what it hid
/// (`ExportDiagnostics::hidden_in_view`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct HiddenInView {
    /// The view asked for.
    pub view: String,
    pub status: HiddenInViewStatus,
    /// The ElementId of the view taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_id: Option<u64>,
    /// The name of the view taken, where it is not the one asked for (the
    /// default 3D view found by its flag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_name: Option<String>,
    /// How many ElementIds the view lists as hidden, exported or not (an
    /// annotation or a survey point is in the list and not in the IFC).
    pub listed: usize,
    /// How many exported elements lost their body: those the view lists and
    /// the parts of the wholes among them.
    pub hidden: usize,
    /// The ElementIds (`Tag`s) of those elements, ascending.
    #[serde(default)]
    pub element_ids: Vec<u64>,
    /// Why nothing was hidden, for the statuses other than `applied`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl HiddenInView {
    pub(crate) fn not_applied(view: &str, status: HiddenInViewStatus, reason: String) -> Self {
        Self {
            view: view.to_string(),
            status,
            view_id: None,
            view_name: None,
            listed: 0,
            hidden: 0,
            element_ids: Vec::new(),
            reason: Some(reason),
        }
    }

    /// Replace the view's names, the project's own text, as
    /// [`ExportDiagnostics::anonymize`](super::ExportDiagnostics::anonymize)
    /// does. The default view's name, which Revit gives it, is kept.
    pub fn anonymize(&mut self) {
        if self.view != DEFAULT_3D_VIEW {
            self.view = crate::redact::ANONYMIZED.to_string();
        }
        if self.view_name.is_some() {
            self.view_name = Some(crate::redact::ANONYMIZED.to_string());
        }
    }
}

/// One `DBView3d` record as this reader needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct View3d {
    pub id: u64,
    pub name: String,
    /// `m_named`: false for the views Revit names itself.
    pub named: Option<bool>,
    pub template: bool,
    /// The ElementIds the view hides; `None` where its record holds no
    /// `HiddenElementsViewSettings`.
    pub hidden: Option<BTreeSet<u64>>,
}

/// The views read from a file: every `DBView3d` whose graph decoded, and how
/// many did not.
#[derive(Debug, Clone, Default)]
pub(crate) struct Views3d {
    pub views: Vec<View3d>,
    pub undecoded: usize,
}

/// The ElementId in `{"m_id": {"m_id64": n}}` (Revit 2024 on) or
/// `{"m_id": {"m_id": n}}` (before, RE-280).
fn id_of(value: &Fv) -> Option<u64> {
    let inner = value.get("m_id")?;
    inner
        .get("m_id64")
        .or_else(|| inner.get("m_id"))?
        .as_i64()
        .and_then(|id| u64::try_from(id).ok())
        .filter(|id| *id > 0)
}

fn ids_in(value: Option<&Fv>, into: &mut BTreeSet<u64>) {
    for item in value.and_then(Fv::as_array).into_iter().flatten() {
        if let Some(id) = id_of(item) {
            into.insert(id);
        }
    }
}

/// A `DBView3d` record from its graph's objects, as `(class, fields)`; the
/// first is the root. `None` where the root is not a `DBView3d`.
pub(crate) fn view_from_objects<'a>(
    id: u64,
    mut objects: impl Iterator<Item = (&'a str, &'a Fv)>,
) -> Option<View3d> {
    let (class, root) = objects.next()?;
    if class != "DBView3d" {
        return None;
    }
    let mut hidden: Option<BTreeSet<u64>> = None;
    for (class, fields) in objects {
        if class == "HiddenElementsViewSettings" {
            ids_in(
                fields.get("m_hiddenElements"),
                hidden.get_or_insert_default(),
            );
        }
    }
    if let Some(set) = hidden.as_mut() {
        ids_in(root.get("m_explicitlyHiddenElements"), set);
    }
    Some(View3d {
        id,
        name: root
            .get("m_viewName")
            .and_then(Fv::as_str)
            .unwrap_or_default()
            .to_string(),
        named: root.get("m_named").and_then(Fv::as_bool),
        template: root
            .get("m_isTemplate")
            .and_then(Fv::as_bool)
            .unwrap_or(false),
        hidden,
    })
}

/// Every `DBView3d` record of `rf`: one pass over the file's records of that
/// class alone.
pub(crate) fn read_views(rf: &mut RevitFile) -> anyhow::Result<Views3d> {
    let classes: BTreeSet<String> = std::iter::once("DBView3d".to_string()).collect();
    let options = Options {
        selected_classes: classes.clone(),
        graph_classes: Some(classes),
        releases: NATIVE_RELEASES,
        index_records: false,
        ..Options::default()
    };
    let mut out = Views3d::default();
    extract_graphs(rf, &options, |record| {
        let id = record.identity.element_id;
        let view = record.graph.as_ref().and_then(|graph| {
            view_from_objects(
                id,
                graph
                    .objects
                    .iter()
                    .map(|object| (object.class_name.as_str(), &object.fields)),
            )
        });
        match view {
            Some(view) => out.views.push(view),
            None => out.undecoded += 1,
        }
        Ok(())
    })?;
    out.views.sort_by_key(|view| view.id);
    Ok(out)
}

/// The view `name` asks for among `views`, by the rule in the module's
/// documentation, or why there is none.
pub(crate) fn find<'a>(views: &'a Views3d, name: &str) -> Result<&'a View3d, String> {
    let candidates: Vec<&View3d> = views.views.iter().filter(|view| !view.template).collect();
    if let Some(view) = candidates.iter().find(|view| view.name == name) {
        return Ok(view);
    }
    if name == DEFAULT_3D_VIEW {
        let unnamed: Vec<&&View3d> = candidates
            .iter()
            .filter(|view| view.named == Some(false))
            .collect();
        if let [view] = unnamed.as_slice() {
            return Ok(view);
        }
        if unnamed.len() > 1 {
            return Err(format!(
                "no 3D view is named {name:?}, and {} views Revit named itself could each be the default one",
                unnamed.len()
            ));
        }
    }
    let mut reason = format!(
        "no 3D view that is not a template is named {name:?} ({} such views read",
        candidates.len()
    );
    if views.undecoded > 0 {
        reason.push_str(&format!(
            ", {} 3D view records not decoded",
            views.undecoded
        ));
    }
    reason.push(')');
    Err(reason)
}

/// The view's hidden ElementIds, read from `rf`, or the diagnostics entry that
/// says why there are none. Never an error: the export goes ahead either way.
pub(crate) fn read(
    rf: &mut RevitFile,
    name: &str,
) -> Result<(View3d, BTreeSet<u64>), Box<HiddenInView>> {
    let views = read_views(rf).map_err(|error| {
        Box::new(HiddenInView::not_applied(
            name,
            HiddenInViewStatus::NotRead,
            format!("the 3D views could not be read: {error:#}"),
        ))
    })?;
    let view = find(&views, name).map_err(|reason| {
        Box::new(HiddenInView::not_applied(
            name,
            HiddenInViewStatus::ViewNotFound,
            reason,
        ))
    })?;
    let Some(hidden) = view.hidden.clone() else {
        let mut entry = HiddenInView::not_applied(
            name,
            HiddenInViewStatus::NotRead,
            "the view's record holds no HiddenElementsViewSettings".to_string(),
        );
        entry.view_id = Some(view.id);
        return Err(Box::new(entry));
    };
    Ok((view.clone(), hidden))
}

/// The element's ElementId, written as its `Tag`.
fn tag(entity: &IfcEntity) -> Option<u64> {
    match entity {
        IfcEntity::BuildingElement { type_guid, .. } => type_guid.as_deref()?.parse().ok(),
        _ => None,
    }
}

/// Take the body from every building element of `model` whose `Tag` is in
/// `hidden`, and from the parts of each such whole, and mark them with
/// [`HIDDEN_IN_VIEW_PROPERTY`] = `view`. Returns the entry for the
/// diagnostics, `status` [`HiddenInViewStatus::Applied`].
pub(crate) fn apply(
    model: &mut IfcModel,
    asked: &str,
    view: &View3d,
    hidden: &BTreeSet<u64>,
) -> HiddenInView {
    let mut targets: BTreeSet<usize> = model
        .entities
        .iter()
        .enumerate()
        .filter(|(_, entity)| tag(entity).is_some_and(|id| hidden.contains(&id)))
        .map(|(index, _)| index)
        .collect();
    // The parts of a hidden whole, and theirs in turn.
    loop {
        let before = targets.len();
        for entity in &model.entities {
            if let IfcEntity::Aggregate { whole, parts } = entity {
                if targets.contains(whole) {
                    targets.extend(parts.iter().copied());
                }
            }
        }
        if targets.len() == before {
            break;
        }
    }
    let mut element_ids = BTreeSet::new();
    let mut extra_sets = Vec::new();
    let mut count = 0;
    for &index in &targets {
        let Some(IfcEntity::BuildingElement {
            type_guid,
            property_set,
            extrusion,
            solid_shape,
            representation_map_index,
            ..
        }) = model.entities.get_mut(index)
        else {
            continue;
        };
        count += 1;
        if let Some(id) = type_guid.as_deref().and_then(|tag| tag.parse::<u64>().ok()) {
            element_ids.insert(id);
        }
        *extrusion = None;
        *solid_shape = None;
        *representation_map_index = None;
        let property = Property {
            name: HIDDEN_IN_VIEW_PROPERTY.to_string(),
            value: PropertyValue::Text(view.name.clone()),
        };
        match property_set {
            Some(set) if set.name == ELEMENT_RECORD_PROPERTY_SET => {
                set.properties
                    .retain(|property| property.name != HIDDEN_IN_VIEW_PROPERTY);
                set.properties.push(property);
            }
            _ => extra_sets.push(IfcEntity::ElementPropertySet {
                element: index,
                set: PropertySet {
                    name: ELEMENT_RECORD_PROPERTY_SET.to_string(),
                    properties: vec![property],
                },
            }),
        }
    }
    model.entities.extend(extra_sets);
    HiddenInView {
        view: asked.to_string(),
        status: HiddenInViewStatus::Applied,
        view_id: Some(view.id),
        view_name: (view.name != asked).then(|| view.name.clone()),
        listed: hidden.len(),
        hidden: count,
        element_ids: element_ids.into_iter().collect(),
        reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn id(n: u64) -> serde_json::Value {
        json!({ "m_id": { "m_id64": n } })
    }

    fn view(id_: u64, name: &str, named: bool, template: bool, hidden: &[u64]) -> View3d {
        let root = Fv::from_value(&json!({
            "m_viewName": name,
            "m_named": named,
            "m_isTemplate": template,
            "m_explicitlyHiddenElements": [],
        }));
        let settings = Fv::from_value(&json!({
            "m_foreignElements": [],
            "m_hiddenElements": hidden.iter().map(|n| id(*n)).collect::<Vec<_>>(),
        }));
        view_from_objects(
            id_,
            [
                ("DBView3d", &root),
                ("HideElementsMgr", &Fv::from_value(&json!({}))),
                ("HiddenElementsViewSettings", &settings),
            ]
            .into_iter(),
        )
        .expect("a DBView3d")
    }

    #[test]
    fn reads_the_hidden_list_and_the_flags() {
        let v = view(7, "{3D}", false, false, &[30, 10, 20]);
        assert_eq!(v.name, "{3D}");
        assert_eq!(v.named, Some(false));
        assert!(!v.template);
        assert_eq!(v.hidden, Some(BTreeSet::from([10, 20, 30])));
    }

    #[test]
    fn reads_the_ids_of_a_save_before_2024_and_the_root_list() {
        let root = Fv::from_value(&json!({
            "m_viewName": "Old",
            "m_explicitlyHiddenElements": [{ "m_id": { "m_id": 5 } }],
        }));
        let settings = Fv::from_value(&json!({
            "m_hiddenElements": [{ "m_id": { "m_id": 4 } }, { "m_id": { "m_id": -1 } }],
        }));
        let v = view_from_objects(
            1,
            [
                ("DBView3d", &root),
                ("HiddenElementsViewSettings", &settings),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(v.hidden, Some(BTreeSet::from([4, 5])));
        assert_eq!(v.named, None);
    }

    #[test]
    fn a_record_without_the_settings_has_no_list() {
        let root = Fv::from_value(&json!({ "m_viewName": "{3D}" }));
        let v = view_from_objects(1, [("DBView3d", &root)].into_iter()).unwrap();
        assert_eq!(v.hidden, None);
        let other = Fv::from_value(&json!({}));
        assert!(view_from_objects(1, [("DBViewPlan", &other)].into_iter()).is_none());
    }

    #[test]
    fn finds_by_name_then_the_default_view_by_its_flag() {
        let views = Views3d {
            views: vec![
                view(1, "{3D}", true, true, &[]),
                view(2, "Presentation", true, false, &[9]),
                view(3, "{3B}", false, false, &[8]),
            ],
            undecoded: 0,
        };
        assert_eq!(find(&views, "Presentation").unwrap().id, 2);
        // The template named {3D} is never taken; the unnamed view is.
        assert_eq!(find(&views, "{3D}").unwrap().id, 3);
        assert!(find(&views, "Missing").is_err());
        // Several unnamed views: no guess.
        let mut ambiguous = views.clone();
        ambiguous
            .views
            .push(view(4, "{3D - user}", false, false, &[]));
        assert!(find(&ambiguous, "{3D}").unwrap_err().contains("2 views"));
        // An exact name still wins.
        ambiguous.views.push(view(5, "{3D}", false, false, &[]));
        assert_eq!(find(&ambiguous, "{3D}").unwrap().id, 5);
    }

    fn element(tag: &str, body: bool) -> IfcEntity {
        let mut e = IfcEntity::BuildingElement {
            ifc_type: "IFCBUILDINGELEMENTPROXY".into(),
            name: format!("e{tag}"),
            type_guid: Some(tag.into()),
            predefined_type: None,
            storey_index: None,
            material_index: None,
            property_set: Some(PropertySet {
                name: ELEMENT_RECORD_PROPERTY_SET.into(),
                properties: vec![],
            }),
            location_feet: Some([0.0, 0.0, 0.0]),
            rotation_radians: None,
            extrusion: None,
            host_element_index: None,
            material_layer_set_index: None,
            material_profile_set_index: None,
            solid_shape: None,
            representation_map_index: None,
        };
        if let (true, IfcEntity::BuildingElement { extrusion, .. }) = (body, &mut e) {
            *extrusion = Some(super::super::entities::Extrusion::rectangle(1.0, 1.0, 1.0));
        }
        e
    }

    fn has_body(model: &IfcModel, index: usize) -> bool {
        matches!(
            &model.entities[index],
            IfcEntity::BuildingElement {
                extrusion: Some(_),
                ..
            }
        )
    }

    #[test]
    fn takes_the_body_of_listed_elements_and_their_parts() {
        let mut model = IfcModel {
            entities: vec![
                element("100", true), // hidden
                element("200", true), // a whole, hidden
                element("201", true), // its part
                element("300", true), // stays
                IfcEntity::Aggregate {
                    whole: 1,
                    parts: vec![2],
                },
            ],
            ..IfcModel::default()
        };
        if let IfcEntity::BuildingElement { property_set, .. } = &mut model.entities[0] {
            *property_set = None;
        }
        let v = view(9, "{3D}", false, false, &[100, 200, 999]);
        let hidden = v.hidden.clone().unwrap();
        let entry = apply(&mut model, "{3D}", &v, &hidden);
        assert_eq!(entry.status, HiddenInViewStatus::Applied);
        assert_eq!(entry.listed, 3);
        assert_eq!(entry.hidden, 3);
        assert_eq!(entry.element_ids, vec![100, 200, 201]);
        assert_eq!(entry.view_name, None);
        assert!(!has_body(&model, 0) && !has_body(&model, 1) && !has_body(&model, 2));
        assert!(has_body(&model, 3));
        // The element without the record set gets one of its own.
        let added = model.entities.iter().filter(|e| {
            matches!(e, IfcEntity::ElementPropertySet { element: 0, set }
                if set.properties.iter().any(|p| p.name == HIDDEN_IN_VIEW_PROPERTY))
        });
        assert_eq!(added.count(), 1);
        let IfcEntity::BuildingElement {
            property_set: Some(set),
            ..
        } = &model.entities[1]
        else {
            panic!("element");
        };
        assert!(matches!(
            &set.properties[0].value,
            PropertyValue::Text(name) if name == "{3D}"
        ));
    }

    #[test]
    fn anonymize_keeps_the_default_name_only() {
        let mut entry =
            HiddenInView::not_applied("{3D}", HiddenInViewStatus::ViewNotFound, String::new());
        entry.anonymize();
        assert_eq!(entry.view, "{3D}");
        let mut entry =
            HiddenInView::not_applied("Site plan 3D", HiddenInViewStatus::Applied, String::new());
        entry.view_name = Some("x".into());
        entry.anonymize();
        assert_eq!(entry.view, crate::redact::ANONYMIZED);
        assert_eq!(entry.view_name.as_deref(), Some(crate::redact::ANONYMIZED));
    }
}
