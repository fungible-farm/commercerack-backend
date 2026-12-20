//! Pure multi-location stock allocation (no I/O): which locations an order line draws from, and which
//! locations a cancel / fulfillment gives back to. DB code in `lib.rs` feeds it locked rows.

use uuid::Uuid;

/// Split `qty` over `levels` (`(location, available)`, in preference order: default location first).
/// Each location gives at most its positive `available`. When stock runs short, `oversell` (untracked
/// or backorderable item) puts the remainder on the first level, else `None` (insufficient inventory).
/// Zero-quantity parts are omitted; `qty <= 0` allocates nothing.
#[must_use]
pub fn allocate(levels: &[(Uuid, i32)], qty: i32, oversell: bool) -> Option<Vec<(Uuid, i32)>> {
    let mut out: Vec<(Uuid, i32)> = Vec::new();
    let mut left = qty.max(0);
    for &(loc, avail) in levels {
        if left == 0 {
            break;
        }
        let take = avail.clamp(0, left);
        if take > 0 {
            out.push((loc, take));
            left -= take;
        }
    }
    if left > 0 {
        if !oversell {
            return None;
        }
        let first = levels.first()?.0;
        match out.iter_mut().find(|(l, _)| *l == first) {
            Some(part) => part.1 += left,
            None => out.insert(0, (first, left)),
        }
    }
    Some(out)
}

/// Give back up to `qty` from what a reference still holds per location (`(location, held)`), in
/// order. Returns the parts and the remainder no location holds (orders placed before multi-location
/// allocation was recorded: the caller puts it on the default location).
#[must_use]
pub fn take_back(held: &[(Uuid, i32)], qty: i32) -> (Vec<(Uuid, i32)>, i32) {
    let mut out = Vec::new();
    let mut left = qty.max(0);
    for &(loc, h) in held {
        if left == 0 {
            break;
        }
        let take = h.clamp(0, left);
        if take > 0 {
            out.push((loc, take));
            left -= take;
        }
    }
    (out, left)
}

#[cfg(test)]
mod tests {
    use super::{allocate, take_back};
    use uuid::Uuid;

    fn ids() -> (Uuid, Uuid, Uuid) {
        (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3))
    }

    #[test]
    fn default_first_then_spills_to_other_locations() {
        let (a, b, c) = ids();
        let levels = [(a, 2), (b, 0), (c, 5)];
        assert_eq!(allocate(&levels, 1, false), Some(vec![(a, 1)]));
        assert_eq!(allocate(&levels, 2, false), Some(vec![(a, 2)]));
        assert_eq!(allocate(&levels, 4, false), Some(vec![(a, 2), (c, 2)]));
        assert_eq!(allocate(&levels, 7, false), Some(vec![(a, 2), (c, 5)]));
        assert_eq!(allocate(&levels, 8, false), None, "short by one");
        assert_eq!(allocate(&levels, 0, false), Some(vec![]));
        assert_eq!(allocate(&levels, -3, false), Some(vec![]));
    }

    #[test]
    fn negative_available_gives_nothing() {
        let (a, b, _) = ids();
        assert_eq!(allocate(&[(a, -4), (b, 3)], 3, false), Some(vec![(b, 3)]));
        assert_eq!(allocate(&[(a, -4), (b, 3)], 4, false), None);
    }

    #[test]
    fn oversell_puts_remainder_on_first_level() {
        let (a, b, _) = ids();
        assert_eq!(
            allocate(&[(a, 1), (b, 2)], 5, true),
            Some(vec![(a, 3), (b, 2)])
        );
        assert_eq!(
            allocate(&[(a, 0), (b, 2)], 5, true),
            Some(vec![(a, 3), (b, 2)]),
            "first level gets the remainder even with nothing on hand"
        );
        assert_eq!(allocate(&[(a, -1)], 2, true), Some(vec![(a, 2)]));
        assert_eq!(allocate(&[], 2, true), None, "no level to oversell on");
        assert_eq!(allocate(&[], 0, true), Some(vec![]));
    }

    #[test]
    fn take_back_in_order_with_remainder() {
        let (a, b, c) = ids();
        let held = [(a, 2), (b, 0), (c, 3)];
        assert_eq!(take_back(&held, 1), (vec![(a, 1)], 0));
        assert_eq!(take_back(&held, 4), (vec![(a, 2), (c, 2)], 0));
        assert_eq!(take_back(&held, 5), (vec![(a, 2), (c, 3)], 0));
        assert_eq!(take_back(&held, 7), (vec![(a, 2), (c, 3)], 2));
        assert_eq!(take_back(&[(a, -1)], 2), (vec![], 2));
        assert_eq!(take_back(&held, 0), (vec![], 0));
        assert_eq!(take_back(&held, -1), (vec![], 0));
    }
}
