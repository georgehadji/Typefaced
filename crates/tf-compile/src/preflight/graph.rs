//! Measures what a set of things that use each other expands to: glyphs and their components,
//! feature files and their includes. It walks with its own stack, so neither a loop nor a very
//! long chain can overflow the thread's stack, and it visits every node once, so a structure
//! that doubles at every level costs no more than its size.

/// How many nodes of a loop [`Loop::nodes`] names.
const LOOP_NODES: usize = 6;

/// One thing and the things it uses, each with how often it uses it.
#[derive(Clone, Debug, Default)]
pub(super) struct Node {
    /// Its own size (points, bytes), without the things it uses.
    pub own: u64,
    pub uses: Vec<(usize, u64)>,
}

/// What [`measure`] finds out about one node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Extent {
    /// The node is part of a loop or uses one: `depth` and `total` then mean nothing.
    pub looped: bool,
    /// The longest chain of uses below the node; 0 when it uses nothing.
    pub depth: usize,
    /// Its size with everything it uses written out, each use counting one more.
    pub total: u64,
}

/// A chain of uses that comes back to its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Loop {
    /// The first nodes of the loop, in order.
    pub nodes: Vec<usize>,
    /// How many nodes the loop has.
    pub len: usize,
}

impl Loop {
    /// The loop as `a → b → a`; a long one is cut.
    pub fn text(&self, name: impl Fn(usize) -> String) -> String {
        let mut steps: Vec<String> = self.nodes.iter().map(|&node| name(node)).collect();
        let first = steps.first().cloned().unwrap_or_default();
        if self.len > self.nodes.len() {
            steps.push("…".to_owned());
        }
        steps.push(first);
        steps.join(" → ")
    }
}

#[derive(Clone, Debug)]
pub(super) struct Measured {
    pub nodes: Vec<Node>,
    /// Every node, after all the nodes it uses (except around a loop).
    pub order: Vec<usize>,
    pub extents: Vec<Extent>,
    /// At most one loop per node.
    pub loops: Vec<Loop>,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    New,
    /// On the stack, at this position.
    Open(usize),
    Done,
}

impl Measured {
    /// The nodes that are larger than `limit` while nothing they use is: where to fix it.
    pub fn first_over(&self, limit: u64) -> impl Iterator<Item = usize> {
        let over = move |node: usize| {
            let extent = self.extents[node];
            !extent.looped && extent.total > limit
        };
        (0..self.nodes.len()).filter(move |&node| {
            over(node) && !self.nodes[node].uses.iter().any(|&(used, _)| over(used))
        })
    }
}

pub(super) fn measure(nodes: Vec<Node>) -> Measured {
    let mut state = vec![State::New; nodes.len()];
    let mut measured = Measured {
        order: Vec::with_capacity(nodes.len()),
        extents: vec![Extent::default(); nodes.len()],
        loops: Vec::new(),
        nodes,
    };
    // The open nodes, each with the number of uses already followed.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in 0..measured.nodes.len() {
        if state[root] != State::New {
            continue;
        }
        state[root] = State::Open(0);
        stack.push((root, 0));
        while let Some(top) = stack.last_mut() {
            let (node, next) = *top;
            if let Some(&(used, _)) = measured.nodes[node].uses.get(next) {
                top.1 += 1;
                match state[used] {
                    State::New => {
                        state[used] = State::Open(stack.len());
                        stack.push((used, 0));
                    }
                    State::Open(start) => {
                        if !measured.extents[node].looped {
                            let open = &stack[start..];
                            measured.loops.push(Loop {
                                nodes: open.iter().take(LOOP_NODES).map(|&(n, _)| n).collect(),
                                len: open.len(),
                            });
                        }
                        measured.extents[node].looped = true;
                    }
                    State::Done => {}
                }
                continue;
            }
            measured.extents[node] = extent(&measured.nodes[node], &measured.extents, node);
            measured.order.push(node);
            state[node] = State::Done;
            stack.pop();
        }
    }
    measured
}

/// The extent of a node whose uses are all measured (or open, when it closes a loop).
fn extent(node: &Node, extents: &[Extent], index: usize) -> Extent {
    let mut extent = Extent {
        looped: extents[index].looped,
        depth: 0,
        total: node.own,
    };
    for &(used, count) in &node.uses {
        let used = extents[used];
        extent.looped |= used.looped;
        extent.depth = extent.depth.max(used.depth.saturating_add(1));
        let each = used.total.saturating_add(1);
        extent.total = extent.total.saturating_add(each.saturating_mul(count));
    }
    extent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(own: u64, uses: &[(usize, u64)]) -> Node {
        Node {
            own,
            uses: uses.to_vec(),
        }
    }

    #[test]
    fn a_node_counts_what_it_uses_as_often_as_it_uses_it() {
        // 2 uses 1 twice and 0 once; 1 uses 0 three times.
        let measured = measure(vec![
            node(10, &[]),
            node(1, &[(0, 3)]),
            node(0, &[(1, 2), (0, 1)]),
        ]);

        let totals: Vec<u64> = measured.extents.iter().map(|e| e.total).collect();
        let depths: Vec<usize> = measured.extents.iter().map(|e| e.depth).collect();
        assert_eq!(totals, [10, 1 + 3 * 11, 2 * (34 + 1) + 11]);
        assert_eq!(depths, [0, 1, 2]);
        assert_eq!(measured.order, [0, 1, 2]);
        assert!(measured.loops.is_empty());
    }

    #[test]
    fn a_loop_is_reported_once_and_marks_everything_that_reaches_it() {
        // 0 → 1 → 2 → 1, and 3 uses nothing.
        let measured = measure(vec![
            node(0, &[(1, 1)]),
            node(0, &[(2, 1)]),
            node(0, &[(1, 5), (3, 1)]),
            node(7, &[]),
        ]);

        assert_eq!(
            measured.loops,
            [Loop {
                nodes: vec![1, 2],
                len: 2
            }]
        );
        let looped: Vec<bool> = measured.extents.iter().map(|e| e.looped).collect();
        assert_eq!(looped, [true, true, true, false]);
    }

    #[test]
    fn a_node_that_uses_itself_is_a_loop_of_one() {
        let measured = measure(vec![node(0, &[(0, 1)])]);

        assert_eq!(
            measured.loops,
            [Loop {
                nodes: vec![0],
                len: 1
            }]
        );
        assert_eq!(measured.loops[0].text(|_| "A".to_owned()), "A → A");
    }

    #[test]
    fn a_chain_far_longer_than_the_stack_allows_is_measured() {
        let last = 200_000;
        let mut nodes: Vec<Node> = (0..last).map(|i| node(0, &[(i + 1, 1)])).collect();
        nodes.push(node(1, &[]));

        let measured = measure(nodes);

        assert_eq!(measured.extents[0].depth, last);
        assert_eq!(measured.order.first(), Some(&last));
    }

    #[test]
    fn a_node_that_doubles_at_every_level_saturates() {
        let mut nodes = vec![node(3, &[])];
        nodes.extend((0..100).map(|i| node(0, &[(i, 2)])));

        let measured = measure(nodes);

        assert_eq!(measured.extents[100].total, u64::MAX);
        // 3, 8, 18, 38: the third one is the first over 10.
        assert_eq!(measured.first_over(10).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_long_loop_names_only_its_first_nodes() {
        let nodes: Vec<Node> = (0..1000).map(|i| node(0, &[((i + 1) % 1000, 1)])).collect();

        let measured = measure(nodes);

        assert_eq!(measured.loops.len(), 1);
        assert_eq!(measured.loops[0].nodes, [0, 1, 2, 3, 4, 5]);
        assert_eq!(measured.loops[0].len, 1000);
        let text = measured.loops[0].text(|node| node.to_string());
        assert_eq!(text, "0 → 1 → 2 → 3 → 4 → 5 → … → 0");
    }
}
