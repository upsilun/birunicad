pub mod mcp;
pub mod plugins;

pub use mcp::{execute_unified_search, run_mcp_stdio_server};
pub use plugins::{
    PluginReport, run_blender_bridge, run_fab_bundle_plugin, run_lcsc_import, run_panelizer,
    run_via_stitching,
};
