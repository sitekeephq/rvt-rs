- **`rvt-ifc --hidden-in-view [VIEW]` leaves out the bodies of the elements
  a 3D view hides.** The elements a view hides one by one ("Hide in View >
  Elements", the `HiddenElementsViewSettings.m_hiddenElements` of its
  `DBView3d` record) keep their entity, properties and relations, lose their
  body, and carry `HiddenInView` (the view's name) in
  `RvtElementRecordGeometry`; the parts of a hidden stair, curtain wall or
  ramp go with it. With no value the view is Revit's default 3D view `{3D}`,
  found by its name or, where no view has it, as the one 3D view Revit named
  itself (`m_named` false). The diagnostics' `hidden_in_view` gives the view,
  how many ElementIds it lists, how many exported elements lost their body
  and their ElementIds; a view that is missing or whose record holds no list
  changes nothing and says why there, and the conversion never fails on it.
  Hidden categories, view filters, the view's phase and section box are not
  applied. Measured on a Revit 2027 and a Revit 2022 project; one more pass
  over the 3D view records, well under a second on a 70 MB model. Off by
  default; without it the export is unchanged, byte for byte. The library
  takes it as `ExportOptions::with_hidden_in_view`.
