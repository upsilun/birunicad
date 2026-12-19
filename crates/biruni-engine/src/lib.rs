pub mod command;
pub mod engine;
pub mod geom;
pub mod library;
pub mod pcb;
pub mod project;
pub mod sch;
pub mod sexpr;
pub mod sym;

pub use command::{
    AgentProposal, Applied, Author, Command, CommandSpec, DiffSummary, Rejected, Transaction,
    command_registry,
};
pub use engine::{DesignDigest, Engine};
pub use geom::{BBox, Nm, V2};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
