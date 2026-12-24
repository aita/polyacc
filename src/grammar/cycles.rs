//! The cycles of a graph (its strongly connected components), in linear time.

/// A number for each node of a graph, given with its edges in both directions: the same for those that
/// reach each other. `from[y]` has x as often as `into[x]` has y.
pub fn cycles(into: &[Vec<usize>], from: &[Vec<usize>]) -> Vec<usize> {
    // The nodes in the order in which a depth-first walk leaves them
    let (mut seen, mut left) = (vec![false; into.len()], Vec::new());
    for root in 0..into.len() {
        let mut path = vec![(root, 0)];
        while let Some((x, next)) = path.last_mut() {
            if *next == 0 && std::mem::replace(&mut seen[*x], true) {
                path.pop();
            } else if let Some(&y) = into[*x].get(*next) {
                *next += 1;
                path.push((y, 0));
            } else {
                left.push(*x);
                path.pop();
            }
        }
    }
    let mut out = vec![usize::MAX; into.len()];
    for &root in left.iter().rev() {
        let mut todo = vec![root];
        while let Some(x) = todo.pop() {
            if out[x] == usize::MAX {
                out[x] = root;
                todo.extend(&from[x]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn against_reachability() {
        let mut seed = 1u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..500 {
            let n = 1 + next(8);
            let (mut into, mut from, mut reach) = (vec![vec![]; n], vec![vec![]; n], vec![vec![false; n]; n]);
            for _ in 0..next(2 * n + 1) {
                let (x, y) = (next(n), next(n));
                into[x].push(y);
                from[y].push(x);
                reach[x][y] = true;
            }
            for k in 0..n {
                for x in 0..n {
                    for y in 0..n {
                        reach[x][y] |= reach[x][k] && reach[k][y];
                    }
                }
            }
            let c = cycles(&into, &from);
            for x in 0..n {
                for y in 0..n {
                    assert_eq!(c[x] == c[y], x == y || reach[x][y] && reach[y][x], "{:?}", into);
                }
            }
        }
    }
}
