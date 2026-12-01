//! The runtime contracts as Rust types, generated from `proto/` and read and
//! written in the Protobuf JSON mapping, which is their wire form.

pub mod v1alpha1 {
    #![allow(clippy::pedantic, clippy::all, missing_docs)]
    include!(concat!(env!("OUT_DIR"), "/hephaestium.v1alpha1.rs"));
    include!(concat!(env!("OUT_DIR"), "/hephaestium.v1alpha1.serde.rs"));
}

/// The kinds of work that only read: each is named by the field of a workload that asks for it.
pub const READ_ONLY_KINDS: [&str; 3] = ["review", "completeness", "gap"];

impl v1alpha1::Workload {
    /// Whether this work changes nothing: it reads under a lens, judges a goal or takes a step
    /// of a questioning.
    #[must_use]
    pub fn reads_only(&self) -> bool {
        self.review.is_some() || self.completeness.is_some() || self.gap.is_some()
    }
}
