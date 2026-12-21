//! Entity ids are uuid v7 (time-ordered → btree-friendly). Aliases document intent only.

pub type Id = uuid::Uuid;

/// New time-ordered id. Example: `new_id().get_version_num()` → 7.
#[must_use]
pub fn new_id() -> Id {
    uuid::Uuid::now_v7()
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids_are_v7_and_ordered() {
        let a = super::new_id();
        let b = super::new_id();
        assert_eq!(a.get_version_num(), 7);
        assert!(a < b);
    }
}
