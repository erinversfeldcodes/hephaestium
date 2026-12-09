//! The runtime contracts as Rust types, generated from `proto/` and read and
//! written in the Protobuf JSON mapping, which is their wire form.

pub mod v1alpha1 {
    #![allow(clippy::pedantic, clippy::all, missing_docs)]
    include!(concat!(env!("OUT_DIR"), "/hephaestium.v1alpha1.rs"));
    include!(concat!(env!("OUT_DIR"), "/hephaestium.v1alpha1.serde.rs"));
}

pub mod change_paths;
pub mod repository;

/// The kinds of work that only read: each is named by the field of a workload that asks for it.
pub const READ_ONLY_KINDS: [&str; 3] = ["review", "completeness", "gap"];

impl v1alpha1::Workload {
    /// Whether this work changes nothing: it reads under a lens, judges a goal or takes a step
    /// of a questioning.
    #[must_use]
    pub fn reads_only(&self) -> bool {
        READ_ONLY_KINDS.iter().any(|kind| self.asks_for(kind))
    }

    /// Whether the workload asks for the kind of work with this name. A name that is no kind
    /// is asked for by none.
    #[must_use]
    pub fn asks_for(&self, kind: &str) -> bool {
        match kind {
            "review" => self.review.is_some(),
            "completeness" => self.completeness.is_some(),
            "gap" => self.gap.is_some(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod read_only_kinds {
    use super::READ_ONLY_KINDS;
    use super::v1alpha1::{Completeness, Gap, Review, Workload};

    /// Each kind named is one a workload can ask for and so is read only; a workload that asks
    /// for none is not. So the list and the check can never name different kinds.
    #[test]
    fn every_kind_named_is_asked_for_by_the_workload_that_sets_it() {
        let none = Workload::default();
        assert!(!none.reads_only());
        for kind in READ_ONLY_KINDS {
            let mut workload = Workload::default();
            match kind {
                "review" => workload.review = Some(Review::default()),
                "completeness" => workload.completeness = Some(Completeness::default()),
                "gap" => workload.gap = Some(Gap::default()),
                other => panic!("{other} is named but no field of a workload is known for it"),
            }
            assert!(workload.asks_for(kind), "{kind}");
            assert!(workload.reads_only(), "{kind}");
        }
    }
}
