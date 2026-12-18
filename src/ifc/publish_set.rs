//! A project's 3D views, the one its Publish Settings open, and what each one
//! hides (`ExportOptions::views`, `rvt-ifc --views-json`).
//!
//! A viewer that opens a converted project the way Autodesk Docs opens a
//! published one shows the 3D view the project's author chose, with what that
//! view hides left out. This module lists every 3D view that is not a template,
//! and for each one the GlobalIds of the exported elements it hides and its
//! camera, so that the viewer can open any of them on one complete IFC. The IFC
//! itself is not changed.
//!
//! ## Which view opens
//!
//! 1. The first 3D view of the project's **Publish Settings**: the view and
//!    sheet sets ticked in Revit's Publish Settings dialog are an Extensible
//!    Storage entity on the `ProjectInfo` element (schema
//!    `ExportViewSheetSetListSchema`, vendor ADSK, GUID
//!    [`PUBLISH_SCHEMA_GUID`]), whose field `ExportViewViewSheetSetIdList`
//!    lists the ElementIds of the ticked `ViewSheetSet` elements, in order.
//!    A set's `m_orderedViewSheetList.m_dbDrawingIds` lists its views and
//!    sheets by their `DBDrawing` id, which a view names as its
//!    `m_dbDrawingId`.
//! 2. Otherwise the project's **Starting View**
//!    (`InitialViewSettings.m_initialViewId`), where it is a 3D view.
//! 3. Otherwise Revit's default 3D view `{3D}`, found as
//!    [`hidden_in_view`](super::hidden_in_view) finds it.
//!
//! With none of them there is no default view and every element shows.
//!
//! ## What a view hides
//!
//! - The elements hidden one by one ("Hide in View > Elements"), as
//!   [`hidden_in_view`](super::hidden_in_view) reads them, and the parts of
//!   each hidden whole (a stair's runs, a curtain wall's panels).
//! - The elements whose category, or whose category's parent, the view turns
//!   off in Visibility/Graphics (`IckyExcludedCategoriesSetPtrWrapper
//!   .m_categoryIds`), and every model element where the view turns model
//!   categories off altogether (`m_modelsExcluded`). An element's category is
//!   the `Category` of its `Other` property set or its record's
//!   `BuiltInCategory`; an element with neither is never hidden by category.
//! - A view that has a view template: Revit writes the template's
//!   Visibility/Graphics settings into the view's own record when the
//!   template is applied (on Autodesk's Snowdon Towers 2024 samples every view
//!   that has a template holds the very category list its template holds), so
//!   the view's own list is read and the template is reported.
//!
//! The view's phase filter, its view filters and its section box are not
//! applied; each view says so in its `not_applied`.
//!
//! The records are measured on Autodesk's Revit 2024 samples and read on every
//! release whose native records frame (Revit 2015 to 2027). The Extensible
//! Storage catalog does not decode on Revit 2015 to 2020 saves, so there the
//! Publish Settings are reported as not read and the Starting View or `{3D}`
//! opens. Nothing here fails a conversion: what is not read is reported.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::IfcModel;
use super::entities::{IfcEntity, PropertyValue};
use super::export_content::REVIT_OTHER_SET;
use super::hidden_in_view::{self, DEFAULT_3D_VIEW, View3d};
use crate::RevitFile;
use crate::graph_value::Fv;
use crate::native_document::{NATIVE_RELEASES, Options, extract_graphs};
use crate::partition_element_records::BUILTIN_CATEGORY_NAMES;

/// The `schema` of the views JSON this module writes.
pub const VIEWS_SCHEMA: &str = "rvt-rs/revit-views/1";

/// The GUID of Revit's `ExportViewSheetSetListSchema`, which holds the
/// Publish Settings.
pub const PUBLISH_SCHEMA_GUID: &str = "57c66e83-4651-496b-aebb-69d085752c1b";

/// The name of Revit's `ExportViewSheetSetListSchema`.
pub const PUBLISH_SCHEMA_NAME: &str = "ExportViewSheetSetListSchema";

/// The field of [`PUBLISH_SCHEMA_NAME`] that lists the ticked sets.
const PUBLISH_FIELD: &str = "ExportViewViewSheetSetIdList";

/// The view settings no view's hidden list takes into account.
pub const NOT_APPLIED: [&str; 3] = ["phase_filter", "view_filters", "section_box"];

/// `Viewer.m_projMethodType` of a perspective (camera) view; an orthographic
/// view stores 1 (measured on the Snowdon Towers samples: every camera view
/// 2, every other 3D view 1).
const PERSPECTIVE: i64 = 2;

/// Feet to metres: the IFC's length unit.
const FOOT: f64 = 0.3048;

/// Where the default view comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DefaultViewSource {
    /// The first 3D view of the Publish Settings.
    Publish,
    /// The Starting View.
    Starting,
    /// Revit's default 3D view `{3D}`.
    Default3d,
}

/// What came of reading the Publish Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PublishStatus {
    /// The entity was read; `sets` lists the ticked sets (possibly none).
    Read,
    /// `ProjectInfo` carries no Publish Settings entity: nothing was ever
    /// ticked, or the project was never published.
    None,
    /// The entity could not be read (`reason`).
    NotRead,
}

/// The project's Publish Settings.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct PublishSettings {
    pub status: PublishStatus,
    /// The ticked sets, in the order the entity lists them.
    #[serde(default)]
    pub sets: Vec<PublishedSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One ticked view and sheet set.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct PublishedSet {
    /// The `ViewSheetSet`'s ElementId.
    pub id: u64,
    /// `m_name`; empty where the set's record was not read.
    pub name: String,
    /// How many views and sheets it holds.
    pub items: usize,
    /// The ElementIds of the 3D views among them that are not templates, in
    /// the set's order.
    pub views_3d: Vec<u64>,
}

/// A 3D view's camera, in the IFC's coordinates (metres, `+Z` up).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct ViewCamera {
    /// The eye.
    pub eye: [f64; 3],
    /// The unit looking direction.
    pub direction: [f64; 3],
    /// The unit up direction.
    pub up: [f64; 3],
    /// The point looked at, where Revit stores one on the looking axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<[f64; 3]>,
    /// A perspective (camera) view; an orthographic one otherwise.
    pub perspective: bool,
}

/// The view template a view names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct TemplateRef {
    pub id: u64,
    /// The template's name; empty where its record was not read.
    pub name: String,
    /// Whether the template's category list is the view's own (`None` where
    /// the template's record was not read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_categories: Option<bool>,
}

/// One 3D view that is not a template.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct RevitView {
    /// The view's ElementId.
    pub id: u64,
    /// `m_viewName`.
    pub name: String,
    /// The view this export opens by default.
    pub default: bool,
    /// The view is in a set the Publish Settings tick.
    pub published: bool,
    /// The names of those sets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub publish_sets: Vec<String>,
    /// The view is the project's Starting View.
    pub starting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateRef>,
    /// The camera; `None` where the view's `Viewer` record does not give one.
    pub camera: Option<ViewCamera>,
    /// How many ElementIds the view hides one by one, exported or not;
    /// `None` where the record holds no list.
    pub hidden_elements_listed: Option<usize>,
    /// The categories the view turns off (`BuiltInCategory` ids, negative, or
    /// the ElementIds of a project's own sub-categories).
    pub categories_off: Vec<i64>,
    /// The view turns every model category off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub model_categories_off: bool,
    /// The GlobalIds of the exported elements the view hides, ascending.
    pub hidden: Vec<String>,
    /// Of those, how many are hidden one by one (or are parts of such) and how
    /// many by category; an element hidden both ways counts in both.
    pub hidden_by_element: usize,
    pub hidden_by_category: usize,
    /// The view's settings not taken into account.
    pub not_applied: Vec<String>,
}

/// The views JSON (`rvt-ifc --views-json`): every 3D view that is not a
/// template, published ones first, and the one to open.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct RevitViews {
    /// [`VIEWS_SCHEMA`].
    pub schema: String,
    /// The Revit release of the file, where read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revit_version: Option<u32>,
    /// The ElementId of the view to open, `None` where there is none.
    pub default_view: Option<u64>,
    /// Where it comes from.
    pub default_source: Option<DefaultViewSource>,
    pub publish: PublishSettings,
    /// `InitialViewSettings.m_initialViewId`, of any kind of view.
    pub starting_view: Option<u64>,
    /// Whether the Starting View is a 3D view this lists.
    pub starting_view_is_3d: bool,
    /// Building elements of the IFC whose category was read, of all.
    pub elements_with_category: usize,
    pub elements: usize,
    /// How many `DBView3d` records did not decode.
    pub undecoded_views: usize,
    pub views: Vec<RevitView>,
    /// What went wrong, where something did; the list is still usable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl RevitViews {
    /// The default view, where there is one.
    pub fn default(&self) -> Option<&RevitView> {
        self.views.iter().find(|view| view.default)
    }
}

/// One `DBView3d` as this module needs it, beside what
/// [`hidden_in_view`] reads of it.
#[derive(Debug, Clone)]
struct ViewRecord {
    view: View3d,
    drawing: Option<u64>,
    template_id: Option<u64>,
    categories_off: Option<Vec<i64>>,
    models_off: bool,
    viewer_id: Option<u64>,
    /// The root's fields, for the camera.
    root: serde_json::Value,
}

/// What [`read`] takes from the file, before the model is final.
#[derive(Debug, Clone, Default)]
pub(crate) struct ViewsRead {
    revit_version: Option<u32>,
    views: Vec<ViewRecord>,
    undecoded: usize,
    viewers: BTreeMap<u64, serde_json::Value>,
    /// `(id, name, drawing ids)` of each `ViewSheetSet`.
    sets: Vec<(u64, String, Vec<u64>)>,
    /// `Ok(None)`: no entity; `Err`: not read.
    publish: Option<Result<Vec<u64>, String>>,
    starting: Option<u64>,
    /// ElementId → `BuiltInCategory`, from the walk's element records.
    categories: HashMap<u64, i64>,
    warnings: Vec<String>,
}

/// The ElementId in `{"m_id": {"m_id64": n}}` (Revit 2024 on) or
/// `{"m_id": {"m_id": n}}` (before), negative ids included.
fn signed_id(value: &Fv) -> Option<i64> {
    let inner = value.get("m_id")?;
    inner.get("m_id64").or_else(|| inner.get("m_id"))?.as_i64()
}

fn positive_id(value: Option<&Fv>) -> Option<u64> {
    value
        .and_then(signed_id)
        .and_then(|id| u64::try_from(id).ok())
        .filter(|id| *id > 0)
}

/// The classes this read selects, among those the file's schema names.
fn classes(rf: &mut RevitFile) -> anyhow::Result<BTreeSet<String>> {
    let wanted = [
        "DBView3d",
        "Viewer",
        "Viewer3d",
        "ViewSheetSet",
        "ProjectInfo",
        "InitialViewSettings",
    ];
    let names = crate::native_document::class_names(rf)?;
    Ok(names
        .into_iter()
        .filter(|name| wanted.contains(&name.as_str()))
        .collect())
}

/// The ids an ES entity's integer-array field holds.
fn publish_list(entity: &serde_json::Value) -> Option<Vec<u64>> {
    let fields = entity.get("fields")?.as_array()?;
    let field = fields
        .iter()
        .find(|field| field.get("name").and_then(|n| n.as_str()) == Some(PUBLISH_FIELD))?;
    Some(
        field
            .get("raw_value")?
            .as_array()?
            .iter()
            .filter_map(serde_json::Value::as_i64)
            .filter_map(|id| u64::try_from(id).ok())
            .collect(),
    )
}

fn is_publish_entity(entity: &serde_json::Value) -> bool {
    let name = entity.get("schema_name").and_then(|n| n.as_str());
    let guid = entity
        .get("schema_guid")
        .or_else(|| entity.get("guid"))
        .and_then(|g| g.as_str());
    name == Some(PUBLISH_SCHEMA_NAME)
        || guid.is_some_and(|g| g.eq_ignore_ascii_case(PUBLISH_SCHEMA_GUID))
}

/// Read the 3D views, the view and sheet sets, the Publish Settings and the
/// Starting View of `rf`, in one pass over their records, and the categories
/// of the elements the export's walk decoded. Never an error: what is not
/// read is a warning.
pub(crate) fn read(
    rf: &mut RevitFile,
    limits: crate::walker::WalkerLimits,
    control: &crate::control::WalkerControl,
) -> ViewsRead {
    let mut out = ViewsRead::default();
    match read_records(rf, &mut out) {
        Ok(()) => {}
        Err(error) => out
            .warnings
            .push(format!("the view records could not be read: {error:#}")),
    }
    // The walk the exporter made is memoised on the handle: this reads it back.
    if let Ok(elements) = crate::walker::walk_shared(
        rf,
        crate::walker::PRODUCTION_ELEMENT_MIN_SCORE,
        limits,
        control,
    ) {
        for element in elements.iter() {
            let (Some(id), Some(category)) = (
                element.id,
                element.fields.iter().find_map(|(name, value)| match value {
                    crate::walker::InstanceField::Integer { value, .. }
                        if name == "m_builtinCategory" && *value < 0 =>
                    {
                        Some(*value)
                    }
                    _ => None,
                }),
            ) else {
                continue;
            };
            out.categories.entry(u64::from(id)).or_insert(category);
        }
    }
    out
}

fn read_records(rf: &mut RevitFile, out: &mut ViewsRead) -> anyhow::Result<()> {
    let selected = classes(rf)?;
    let options = Options {
        selected_classes: selected,
        channels: BTreeSet::from([101, 102, 103]),
        releases: NATIVE_RELEASES,
        index_records: false,
        ..Options::default()
    };
    let mut publish: Option<Result<Vec<u64>, String>> = None;
    let summary = extract_graphs(rf, &options, |record| {
        let id = record.identity.element_id;
        let class = record.class_name.as_deref().unwrap_or_default();
        let Some(graph) = record.graph.as_ref() else {
            if class == "DBView3d" {
                out.undecoded += 1;
            }
            if class == "ProjectInfo" {
                publish = Some(Err("the ProjectInfo record did not decode".to_string()));
            }
            return Ok(());
        };
        let Some(root) = graph.objects.first() else {
            return Ok(());
        };
        let fields = &root.fields;
        match class {
            "DBView3d" => {
                let objects = graph
                    .objects
                    .iter()
                    .map(|object| (object.class_name.as_str(), &object.fields));
                let Some(view) = hidden_in_view::view_from_objects(id, objects) else {
                    out.undecoded += 1;
                    return Ok(());
                };
                let mut categories_off = None;
                let mut models_off = false;
                for object in &graph.objects {
                    if object.class_name == "IckyExcludedCategoriesSetPtrWrapper" {
                        let ids: Vec<i64> = object
                            .fields
                            .get("m_categoryIds")
                            .and_then(Fv::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(signed_id)
                            .filter(|id| *id != -1)
                            .collect();
                        categories_off = Some(ids);
                        models_off = object
                            .fields
                            .get("m_modelsExcluded")
                            .and_then(Fv::as_bool)
                            .unwrap_or(false);
                    }
                }
                out.views.push(ViewRecord {
                    drawing: positive_id(fields.get("m_dbDrawingId")),
                    template_id: positive_id(fields.get("m_viewTemplateId")),
                    viewer_id: positive_id(fields.get("m_viewerId")),
                    categories_off,
                    models_off,
                    root: fields.to_json(),
                    view,
                });
            }
            "Viewer" | "Viewer3d" => {
                out.viewers.insert(id, fields.to_json());
            }
            "ViewSheetSet" => {
                let name = fields
                    .get("m_name")
                    .and_then(Fv::as_str)
                    .unwrap_or_default()
                    .to_string();
                let drawings = fields
                    .get("m_orderedViewSheetList")
                    .and_then(|list| list.get("m_dbDrawingIds"))
                    .and_then(Fv::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|item| positive_id(Some(item)))
                    .collect();
                out.sets.push((id, name, drawings));
            }
            "InitialViewSettings" => {
                out.starting = positive_id(fields.get("m_initialViewId"));
            }
            "ProjectInfo" => {
                let mut entities = 0;
                for object in &graph.objects {
                    if object.class_name != "ExtensibleStorageEntity" {
                        continue;
                    }
                    entities += 1;
                    let entity = object.fields.to_json();
                    if is_publish_entity(&entity) {
                        publish = Some(publish_list(&entity).ok_or_else(|| {
                            format!("the {PUBLISH_SCHEMA_NAME} entity holds no {PUBLISH_FIELD}")
                        }));
                    }
                }
                if publish.is_none() && entities > 0 {
                    // Entities whose schema the catalog did not name: the
                    // Publish Settings may be among them.
                    let unnamed = graph.objects.iter().any(|object| {
                        object.class_name == "ExtensibleStorageEntity"
                            && object
                                .fields
                                .get("schema_name")
                                .and_then(Fv::as_str)
                                .is_none()
                    });
                    if unnamed {
                        publish = Some(Err(
                            "the Extensible Storage schemas of ProjectInfo were not read"
                                .to_string(),
                        ));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    out.revit_version = Some(summary.revit_version);
    if publish.is_none() && summary.extensible_storage_catalog.is_none() {
        let why = summary
            .extensible_storage_catalog_diagnostic
            .clone()
            .unwrap_or_else(|| "no catalog".to_string());
        publish = Some(Err(format!(
            "the Extensible Storage catalog was not read ({why})"
        )));
    }
    out.publish = publish;
    out.views.sort_by_key(|view| view.view.id);
    out.sets.sort_by_key(|set| set.0);
    Ok(())
}

/// `BuiltInCategory` by its English name, and each sub-category's parent
/// (`Stairs: Runs` → Stairs).
struct CategoryNames {
    by_name: HashMap<&'static str, i64>,
    parent: HashMap<i64, i64>,
}

impl CategoryNames {
    fn new() -> Self {
        let by_name: HashMap<&'static str, i64> = BUILTIN_CATEGORY_NAMES
            .iter()
            .map(|(id, name)| (*name, *id))
            .collect();
        let parent = BUILTIN_CATEGORY_NAMES
            .iter()
            .filter_map(|(id, name)| {
                let (parent, _) = name.split_once(": ")?;
                Some((*id, *by_name.get(parent)?))
            })
            .collect();
        Self { by_name, parent }
    }
}

/// The element's ElementId, written as its `Tag`.
fn tag(entity: &IfcEntity) -> Option<u64> {
    match entity {
        IfcEntity::BuildingElement { type_guid, .. } => type_guid.as_deref()?.parse().ok(),
        _ => None,
    }
}

/// The camera of a view, in metres.
fn camera(record: &ViewRecord, viewers: &BTreeMap<u64, serde_json::Value>) -> Option<ViewCamera> {
    let viewer = viewers.get(&record.viewer_id?)?;
    let camera = crate::research::views::Camera::from(viewer, &record.root)?;
    let metres = |v: [f64; 3]| [v[0] * FOOT, v[1] * FOOT, v[2] * FOOT];
    Some(ViewCamera {
        eye: metres(camera.eye),
        direction: camera.look,
        up: camera.up,
        target: camera.target.map(metres),
        perspective: camera.projection_method == PERSPECTIVE,
    })
}

/// The views of `read` against the final `model`: what each one hides, as
/// GlobalIds the written IFC carries, and the one to open.
pub(crate) fn build(read: ViewsRead, model: &IfcModel) -> RevitViews {
    let ViewsRead {
        revit_version,
        views,
        undecoded,
        viewers,
        sets,
        publish,
        starting,
        categories,
        mut warnings,
    } = read;

    let global_ids = super::step_writer::element_global_ids(model);
    // Building elements, their Tag and their category.
    let names = CategoryNames::new();
    let mut category_of: HashMap<usize, i64> = HashMap::new();
    for entity in &model.entities {
        let IfcEntity::ElementPropertySet { element, set } = entity else {
            continue;
        };
        if set.name != REVIT_OTHER_SET {
            continue;
        }
        let label = set
            .properties
            .iter()
            .find_map(|p| match (&*p.name, &p.value) {
                ("Category", PropertyValue::Label(name) | PropertyValue::Text(name)) => Some(name),
                _ => None,
            });
        if let Some(id) = label.and_then(|name| names.by_name.get(name.as_str())) {
            category_of.insert(*element, *id);
        }
    }
    let mut elements: Vec<(usize, Option<u64>)> = Vec::new();
    for (index, entity) in model.entities.iter().enumerate() {
        if matches!(entity, IfcEntity::BuildingElement { .. }) {
            let id = tag(entity);
            if let Some(category) = id.and_then(|id| categories.get(&id)) {
                category_of.entry(index).or_insert(*category);
            }
            elements.push((index, id));
        }
    }
    let mut parts_of: HashMap<usize, Vec<usize>> = HashMap::new();
    for entity in &model.entities {
        if let IfcEntity::Aggregate { whole, parts } = entity {
            parts_of
                .entry(*whole)
                .or_default()
                .extend(parts.iter().copied());
        }
    }

    // Templates are listed only by name.
    let by_id: HashMap<u64, &ViewRecord> = views.iter().map(|v| (v.view.id, v)).collect();
    let by_drawing: HashMap<u64, u64> = views
        .iter()
        .filter_map(|v| Some((v.drawing?, v.view.id)))
        .collect();

    // The Publish Settings.
    let publish = match publish {
        None => PublishSettings {
            status: PublishStatus::None,
            sets: Vec::new(),
            reason: None,
        },
        Some(Err(reason)) => {
            warnings.push(format!("Publish Settings not read: {reason}"));
            PublishSettings {
                status: PublishStatus::NotRead,
                sets: Vec::new(),
                reason: Some(reason),
            }
        }
        Some(Ok(ids)) => PublishSettings {
            status: PublishStatus::Read,
            sets: ids
                .iter()
                .map(|id| {
                    let set = sets.iter().find(|set| set.0 == *id);
                    let views_3d = set
                        .map(|set| {
                            set.2
                                .iter()
                                .filter_map(|drawing| by_drawing.get(drawing))
                                .filter(|view| by_id.get(view).is_some_and(|v| !v.view.template))
                                .copied()
                                .collect()
                        })
                        .unwrap_or_default();
                    PublishedSet {
                        id: *id,
                        name: set.map(|set| set.1.clone()).unwrap_or_default(),
                        items: set.map_or(0, |set| set.2.len()),
                        views_3d,
                    }
                })
                .collect(),
            reason: None,
        },
    };

    let listed: Vec<&ViewRecord> = views.iter().filter(|v| !v.view.template).collect();
    let starting_is_3d = starting.is_some_and(|id| listed.iter().any(|v| v.view.id == id));
    let first_published = publish
        .sets
        .iter()
        .flat_map(|set| set.views_3d.iter())
        .copied()
        .next();
    let default_3d = {
        let views3d = hidden_in_view::Views3d {
            views: views.iter().map(|v| v.view.clone()).collect(),
            undecoded,
        };
        hidden_in_view::find(&views3d, DEFAULT_3D_VIEW)
            .ok()
            .map(|v| v.id)
    };
    let (default_view, default_source) = if let Some(id) = first_published {
        (Some(id), Some(DefaultViewSource::Publish))
    } else if let (Some(id), true) = (starting, starting_is_3d) {
        (Some(id), Some(DefaultViewSource::Starting))
    } else if let Some(id) = default_3d {
        (Some(id), Some(DefaultViewSource::Default3d))
    } else {
        (None, None)
    };

    // Published views first, in the order of their sets, then the Starting
    // View, then the rest by name.
    let mut order: Vec<u64> = Vec::new();
    for set in &publish.sets {
        for id in &set.views_3d {
            if !order.contains(id) {
                order.push(*id);
            }
        }
    }
    if let (Some(id), true) = (starting, starting_is_3d) {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    let mut rest: Vec<&&ViewRecord> = listed
        .iter()
        .filter(|v| !order.contains(&v.view.id))
        .collect();
    rest.sort_by(|a, b| {
        a.view
            .name
            .cmp(&b.view.name)
            .then(a.view.id.cmp(&b.view.id))
    });
    order.extend(rest.iter().map(|v| v.view.id));

    let mut out_views = Vec::new();
    for id in order {
        let Some(record) = by_id.get(&id) else {
            continue;
        };
        let element_hidden: BTreeSet<u64> = record.view.hidden.clone().unwrap_or_default();
        let off: BTreeSet<i64> = record
            .categories_off
            .clone()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut by_element: BTreeSet<usize> = elements
            .iter()
            .filter(|(_, tag)| tag.is_some_and(|tag| element_hidden.contains(&tag)))
            .map(|(index, _)| *index)
            .collect();
        // The parts of a hidden whole, and theirs in turn.
        let mut stack: Vec<usize> = by_element.iter().copied().collect();
        while let Some(whole) = stack.pop() {
            for part in parts_of.get(&whole).into_iter().flatten() {
                if by_element.insert(*part) {
                    stack.push(*part);
                }
            }
        }
        let by_category: BTreeSet<usize> = elements
            .iter()
            .filter(|(index, _)| {
                record.models_off
                    || category_of.get(index).is_some_and(|category| {
                        off.contains(category)
                            || names.parent.get(category).is_some_and(|p| off.contains(p))
                    })
            })
            .map(|(index, _)| *index)
            .collect();
        let hidden: BTreeSet<String> = by_element
            .union(&by_category)
            .filter_map(|index| global_ids.get(*index).cloned().flatten())
            .collect();
        let template = record.template_id.map(|template_id| {
            let template = by_id.get(&template_id);
            TemplateRef {
                id: template_id,
                name: template.map(|t| t.view.name.clone()).unwrap_or_default(),
                same_categories: template.map(|t| {
                    let a: BTreeSet<i64> = t
                        .categories_off
                        .clone()
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                    a == off
                }),
            }
        });
        let publish_sets: Vec<String> = publish
            .sets
            .iter()
            .filter(|set| set.views_3d.contains(&id))
            .map(|set| set.name.clone())
            .collect();
        out_views.push(RevitView {
            id,
            name: record.view.name.clone(),
            default: Some(id) == default_view,
            published: !publish_sets.is_empty(),
            publish_sets,
            starting: Some(id) == starting,
            template,
            camera: camera(record, &viewers),
            hidden_elements_listed: record.view.hidden.as_ref().map(BTreeSet::len),
            categories_off: off.into_iter().collect(),
            model_categories_off: record.models_off,
            hidden: hidden.into_iter().collect(),
            hidden_by_element: by_element.len(),
            hidden_by_category: by_category.len(),
            not_applied: NOT_APPLIED.iter().map(|s| s.to_string()).collect(),
        });
    }
    if undecoded > 0 {
        warnings.push(format!("{undecoded} 3D view records did not decode"));
    }

    RevitViews {
        schema: VIEWS_SCHEMA.to_string(),
        revit_version,
        default_view,
        default_source,
        publish,
        starting_view: starting,
        starting_view_is_3d: starting_is_3d,
        elements_with_category: category_of.len(),
        elements: elements.len(),
        undecoded_views: undecoded,
        views: out_views,
        warnings,
    }
}
