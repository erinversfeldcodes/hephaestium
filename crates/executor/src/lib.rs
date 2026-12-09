//! The Hephaestium executor: runs one workload in a workspace of its own and
//! says everything it does as events.

pub mod action_judgement;
pub mod adapter;
pub mod agent;
pub mod attempts;
pub mod claude_code;
pub mod cli;
pub mod completeness;
pub mod deliver;
pub mod diagnosis;
pub mod findings;
pub mod gap;
pub(crate) mod git;
pub mod hook;
pub mod observe;
pub mod prepush;
pub mod proof;
pub mod provenance;
pub mod redact;
pub mod review;
pub mod run;
pub mod scan;
pub mod secrets;
pub mod shell;
pub mod skill_judgement;
pub mod stack;
pub mod stream;
pub mod text;
pub mod timing;
pub mod tool;
pub mod toolenv;
pub mod transcript;
pub mod version;
pub mod wait;
pub mod worker_image;
pub mod workload;
