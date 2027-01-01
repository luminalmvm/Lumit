use uuid::Uuid;

pub const MOST_NESTED: usize = 200;

#[must_use]
pub fn depth(path: &[Uuid]) -> usize {
    path.iter()
        .filter(|id| !id.is_nil() && !id.is_max())
        .count()
}

#[must_use]
pub fn stops(path: &[Uuid], comp: &Uuid) -> bool {
    path.contains(comp) || (path.len() >= MOST_NESTED && depth(path) >= MOST_NESTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_stops_at_a_repeat_and_at_two_hundred_comps() {
        let mut path: Vec<Uuid> = (1..200).map(Uuid::from_u128).collect();
        let next = Uuid::from_u128(1000);
        path.extend([Uuid::nil(), Uuid::max()]);
        assert_eq!(depth(&path), MOST_NESTED - 1);
        assert!(!stops(&path, &next));
        assert!(stops(&path, &Uuid::from_u128(7)));
        path.push(Uuid::from_u128(500));
        assert!(stops(&path, &next));
    }
}
