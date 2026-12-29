- **Revit 2023 to 2027 elements whose saved graphics hold a
  `FacetedTopology8` mesh are drawn from it instead of their record's box.**
  The class is `FacetedTopology0` plus one array that is not read; it is read
  under normal binding 2 only and only where every stored normal follows the
  winding, as `FacetedTopology9` is on the pre-2023 route. On a Revit 2027
  structural model of 3,179 elements the boxes go from 1,116 to 33 (sloped
  slabs, ramps, stairs, columns, footings and beams), every body inside the
  box it replaces.
- **A beam drawn along its line as a rectangle that its own saved mesh fills
  edge for edge says so (`SectionShape` `Rectangle`).** 745 of the 911 such
  beams of the same model, all 106 of Autodesk's 2027 `rstbasicsampleproject`.
- **An element whose record names no Level (a DirectShape) is contained in a
  storey by the lowest point of its box**, as Revit's own IFC export places
  it (`StoreyBindSource` `record_box_base_storey_range`): the 690 elements of
  the same model that were in no storey.
