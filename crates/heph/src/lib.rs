//! What the `heph` binary does, as a library, so that the binary and its
//! tests exercise the same code.

#[cfg(not(unix))]
compile_error!(
    "heph runs each gate in a process group of its own so that it can stop everything the gate \
     started, and so supports only Unix"
);

pub mod action_judge;
pub mod agent;
pub mod apply;
pub mod apply_settings;
pub mod args;
pub mod attach;
pub mod baseline;
pub mod build_sizes;
pub mod caches;
pub mod civil;
pub mod container;
pub mod container_database;
pub mod eval;
pub mod forms;
pub mod gate;
pub mod git;
pub mod github;
pub mod io;
pub mod layout;
pub mod lenses;
pub mod link;
pub mod load;
pub mod lock;
pub mod lockfile;
pub mod manifest;
pub mod process;
pub mod random;
pub mod redteam;
pub mod refine;
pub mod run;
pub mod run_database;
pub mod run_lock;
pub mod schema;
pub mod session_report;
pub mod sync;
pub mod text;
pub mod watch;
pub mod worker;
pub mod workload;
pub mod workspaces;

/// What this build is made of, fixed when it was compiled.
pub mod build {
    /// The commit the binary was built from; empty where the build could not tell.
    pub const COMMIT: &str = env!("HEPH_BUILD_COMMIT");
    /// When that commit was made, as RFC 3339; empty where the build could not tell.
    pub const COMMIT_TIME: &str = env!("HEPH_BUILD_COMMIT_TIME");
    /// The Athenaeum release the binary is linked against, as its tag.
    pub const ATHENAEUM_TAG: &str = env!("HEPH_ATHENAEUM_TAG");
    /// The commit that tag named when the lock resolved it; empty where it is not known.
    pub const ATHENAEUM_COMMIT: &str = env!("HEPH_ATHENAEUM_COMMIT");
}
