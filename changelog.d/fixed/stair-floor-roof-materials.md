- **Stair flights, landings, sloped roofs and floors whose layers do not
  lie on their body get a material.** A stair run or landing takes the
  material its type names for its body (`StairsRunType.m_runMaterialId`,
  `StairsLandingType.m_landingMaterialId`, or the tread material of a
  non-monolithic type), and `<Unnamed>` where the type names none, as
  Revit's export gives every flight of the R2025 stair models. A floor, pad,
  roof or ceiling whose box is not its layers (sloped, shape-edited, a roof
  along its slope, a body from the saved mesh) takes its type's
  structure-layer material, "Default Roof" on every roof of the R2025
  models, as Revit's export writes; and a layered one with no extruded body
  for a layer set takes its layers as a wall does. All were written with no
  material, so a viewer drew them in its default colour. On a Revit 2027
  project with 80 cast-in-place flights, 62 landings and 6 sloped floors,
  the elements without a material fall from 215 to 67.
