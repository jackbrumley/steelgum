//! Which pieces still reach an anchor through intact glue.
//!
//! The check is a plain graph search, so it is exact and deterministic. A
//! piece is supported when a chain of intact bonds joins it to an anchor,
//! such as the floor. Every other piece has nothing holding it up.

/// One intact bond: a piece and either another piece or an anchor (`None`).
pub(crate) type Link = (usize, Option<usize>);

/// Whether each of `pieces` pieces is supported by the intact `links`.
pub(crate) fn supported(pieces: usize, links: impl IntoIterator<Item = Link>) -> Vec<bool> {
    let mut neighbours = vec![Vec::new(); pieces];
    let mut pending = Vec::new();
    for (piece, other) in links {
        match other {
            Some(other) => {
                neighbours[piece].push(other);
                neighbours[other].push(piece);
            }
            None => pending.push(piece),
        }
    }
    let mut supported = vec![false; pieces];
    while let Some(piece) = pending.pop() {
        if !std::mem::replace(&mut supported[piece], true) {
            pending.extend(neighbours[piece].iter().copied());
        }
    }
    supported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_follows_intact_links_to_an_anchor() {
        // 0 is anchored; 0-1-2 form a chain; 3-4 hang together on nothing.
        let links = [(0, None), (0, Some(1)), (1, Some(2)), (3, Some(4))];
        assert_eq!(supported(5, links), [true, true, true, false, false]);
        // Cutting the middle link drops the end of the chain.
        let cut = [(0, None), (0, Some(1)), (3, Some(4))];
        assert_eq!(supported(5, cut), [true, true, false, false, false]);
    }

    #[test]
    fn a_piece_held_from_either_side_stays_supported() {
        // A beam (2) between two anchored posts loses one post and stays up.
        let links = [(0, None), (1, None), (0, Some(2))];
        assert_eq!(supported(3, links), [true, true, true]);
    }
}
