//! Allocate terminal cells after the caller reserves fixed borders and padding.
//! The caller decides how to degrade when even the minimums cannot fit.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Track {
    pub min: usize,
    pub preferred: usize,
    pub max: usize,
    pub weight: usize,
}

fn minimums(tracks: &[Track], budget: usize) -> Option<(Vec<usize>, usize)> {
    let mut remaining = budget;
    let mut widths = Vec::with_capacity(tracks.len());
    for t in tracks {
        if t.min > t.preferred || t.preferred > t.max {
            return None;
        }
        remaining = remaining.checked_sub(t.min)?;
        widths.push(t.min);
    }
    Some((widths, remaining))
}

/// First grow to preferred widths, then let elastic tracks take spare space.
/// Ties go to the earlier track. Zero weight means no proportional growth.
pub(crate) fn allocate(tracks: &[Track], budget: usize) -> Option<Vec<usize>> {
    let (mut widths, room) = minimums(tracks, budget)?;
    let room = grow(tracks, &mut widths, room, |t| t.preferred);
    grow(tracks, &mut widths, room, |t| t.max);
    Some(widths)
}

fn grow(
    tracks: &[Track],
    widths: &mut [usize],
    mut room: usize,
    cap: impl Fn(&Track) -> usize,
) -> usize {
    while room > 0 {
        let mut weight: u128 = tracks
            .iter()
            .zip(widths.iter())
            .filter(|(t, w)| **w < cap(t))
            .map(|(t, _)| t.weight as u128)
            .sum();
        if weight == 0 {
            break;
        }
        // Recompute the fraction from the remaining budget. If a later
        // track saturates, the next pass redistributes its excess.
        for (t, width) in tracks.iter().zip(widths.iter_mut()) {
            if t.weight == 0 || *width >= cap(t) {
                continue;
            }
            let part = (room as u128 * t.weight as u128).div_ceil(weight) as usize;
            let add = part.min(cap(t) - *width);
            *width += add;
            room -= add;
            weight -= t.weight as u128;
        }
    }
    room
}

/// A measured track can have a discontinuous cost (e.g. the number of
/// wrapped lines). Re-measure only the winning track after each cell.
/// The score replaces static weights up to preferred widths.
pub(crate) fn allocate_measured<S: Ord>(
    tracks: &[Track],
    budget: usize,
    mut score: impl FnMut(usize, usize) -> S,
) -> Option<Vec<usize>> {
    let (mut widths, mut room) = minimums(tracks, budget)?;
    let mut scores: Vec<_> = widths
        .iter()
        .enumerate()
        .map(|(i, &w)| score(i, w))
        .collect();
    while room > 0 {
        let Some(i) = (0..tracks.len())
            .filter(|&i| widths[i] < tracks[i].preferred)
            .max_by_key(|&i| &scores[i])
        else {
            break;
        };
        widths[i] += 1;
        room -= 1;
        scores[i] = score(i, widths[i]);
    }
    grow(tracks, &mut widths, room, |t| t.max);
    Some(widths)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(min: usize, preferred: usize, max: usize, weight: usize) -> Track {
        Track {
            min,
            preferred,
            max,
            weight,
        }
    }

    #[test]
    fn bounded_proportional_growth_and_redistribution() {
        let tracks = [track(1, 4, 6, 1), track(2, 5, 6, 2)];
        assert_eq!(allocate(&tracks, 2), None);
        assert_eq!(allocate(&tracks, 6), Some(vec![2, 4]));
        assert_eq!(allocate(&tracks, 8), Some(vec![3, 5]));
        assert_eq!(allocate(&tracks, 9), Some(vec![4, 5]));
        assert_eq!(allocate(&tracks, 12), Some(vec![6, 6]));
        assert_eq!(allocate(&tracks, usize::MAX), Some(vec![6, 6]));
        assert_eq!(allocate(&[track(1, 2, 4, 0)], 4), Some(vec![1]));
        assert_eq!(allocate(&[track(2, 1, 3, 1)], 3), None);
        let tracks = [track(0, 9, 9, 1), track(0, 1, 1, usize::MAX)];
        assert_eq!(allocate(&tracks, 7), Some(vec![6, 1]));
    }

    #[test]
    fn measured_score_is_updated_after_each_cell() {
        let tracks = [track(1, 5, 6, 1), track(1, 5, 6, 1)];
        let mut costs = Vec::new();
        let result = allocate_measured(&tracks, 5, |i, w| {
            costs.push((i, w));
            [9, 6][i] / w
        });
        assert_eq!(result, Some(vec![3, 2]));
        assert_eq!(costs, [(0, 1), (1, 1), (0, 2), (1, 2), (0, 3)]);
    }
}
