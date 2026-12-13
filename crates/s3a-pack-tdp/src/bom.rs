//! Bill of Materials (BOM) Export for Technical Data Packages.

use crate::step::StepAssemblyTree;

/// Exports an assembly tree to standard CSV Bill of Materials.
pub fn export_bom_csv(tree: &StepAssemblyTree) -> String {
    tree.to_bom_csv()
}

/// Exports an assembly tree to JSON Bill of Materials.
pub fn export_bom_json(tree: &StepAssemblyTree) -> Result<String, serde_json::Error> {
    tree.to_bom_json()
}
