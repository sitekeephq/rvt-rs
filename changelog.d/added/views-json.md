- **`rvt-ifc --views-json PATH` lists the project's 3D views and the one it
  opens with.** Every 3D view that is not a template, with its camera (in the
  IFC's metres, perspective or orthographic) and the GlobalIds of the
  exported elements it hides: those hidden one by one, the parts of a hidden
  whole, and those whose category the view turns off in Visibility/Graphics.
  The view to open is the first 3D view of the project's Publish Settings
  (the `ExportViewSheetSetListSchema` entity on `ProjectInfo` and its
  `ViewSheetSet`s), else the Starting View where it is 3D, else `{3D}`. The
  IFC is the same bytes as without the option; the view's phase filter, view
  filters and section box are not applied and each view says so. Measured on
  Autodesk's Snowdon Towers 2024 samples (HVAC, Structural, Architectural:
  the first published 3D view each), about 5% more export time. The library
  takes it as `ExportOptions::with_views` and returns `ExportRun::views`
  (`rvt::ifc::publish_set`).
