//! Directed-acyclic graph implementation.
#![no_std]
#![warn(missing_docs)]

extern crate alloc;

use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet, VecDeque, btree_map, btree_set},
    string::String,
    vec,
    vec::Vec,
};
use core::{
    borrow::Borrow,
    cmp::Ordering,
    fmt,
    fmt::Write,
    iter,
    ops::{ControlFlow, Deref, Index},
    option,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Neighbors<K> {
    #[default]
    None,
    One(K),
    /// Always contains at least two distinct keys. Empty sets and
    /// singletons are represented by `None` and `One`, respectively.
    Many(BTreeSet<K>),
}

impl<K> Neighbors<K> {
    fn new() -> Self {
        Self::None
    }

    fn debug_assert_invariants(&self) {
        if matches!(self, Self::Many(_)) {
            debug_assert!(self.len() >= 2, "Many requires at least two neighbors");
        }
    }

    #[must_use]
    fn len(&self) -> usize {
        match self {
            Self::None => 0,
            Self::One(_) => 1,
            Self::Many(keys) => keys.len(),
        }
    }

    #[must_use]
    fn is_empty(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Iterate over neighbors in ascending key order.
    fn iter(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.into_iter()
    }
}

impl<K: Ord> Neighbors<K> {
    #[must_use]
    fn contains(&self, key: &K) -> bool {
        match self {
            Self::None => false,
            Self::One(k) => k == key,
            Self::Many(keys) => keys.contains(key),
        }
    }

    fn insert(&mut self, key: K) -> bool
    where
        K: Copy,
    {
        let inserted = match self {
            Self::None => {
                *self = Self::One(key);
                true
            }
            Self::One(k) if *k == key => false,
            Self::One(k) => {
                *self = Self::Many(BTreeSet::from([*k, key]));
                true
            }
            Self::Many(keys) => keys.insert(key),
        };
        self.debug_assert_invariants();
        inserted
    }

    fn remove(&mut self, key: &K) {
        match self {
            Self::None => {}
            Self::One(k) => {
                if k == key {
                    *self = Self::None;
                }
            }
            Self::Many(keys) => {
                if keys.remove(key)
                    && keys.len() == 1
                    && let Some(last) = keys.pop_first()
                {
                    *self = Self::One(last);
                }
            }
        }
        self.debug_assert_invariants();
    }
}

impl<K> IntoIterator for Neighbors<K> {
    type Item = K;
    type IntoIter = iter::Chain<option::IntoIter<K>, btree_set::IntoIter<K>>;

    fn into_iter(self) -> Self::IntoIter {
        match self {
            Self::None => None.into_iter().chain(BTreeSet::new()),
            Self::One(k) => Some(k).into_iter().chain(BTreeSet::new()),
            Self::Many(keys) => None.into_iter().chain(keys),
        }
    }
}

impl<'a, K> IntoIterator for &'a Neighbors<K> {
    type Item = &'a K;
    type IntoIter = iter::Chain<option::IntoIter<&'a K>, btree_set::Iter<'a, K>>;

    fn into_iter(self) -> Self::IntoIter {
        match self {
            Neighbors::None => None.into_iter().chain(btree_set::Iter::default()),
            Neighbors::One(k) => Some(k).into_iter().chain(btree_set::Iter::default()),
            Neighbors::Many(keys) => None.into_iter().chain(keys),
        }
    }
}

/// A node in the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node<K, V> {
    value: V,
    outgoing: Neighbors<K>,
    incoming: Neighbors<K>,
}

impl<K, V> Node<K, V> {
    fn new(value: V) -> Self {
        Self {
            value,
            outgoing: Neighbors::new(),
            incoming: Neighbors::new(),
        }
    }

    /// Borrow the value stored in this node.
    #[must_use]
    pub fn value(&self) -> &V {
        &self.value
    }

    /// Consume the node and return its value.
    #[must_use]
    pub fn into_value(self) -> V {
        self.value
    }

    /// Iterate over the keys of the outgoing neighbors, in ascending order.
    pub fn outgoing(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.outgoing.iter()
    }

    /// Iterate over the keys of the incoming neighbors, in ascending order.
    pub fn incoming(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.incoming.iter()
    }
}

impl<K, V> Borrow<V> for &Node<K, V> {
    fn borrow(&self) -> &V {
        &self.value
    }
}

impl<K, V> Deref for Node<K, V> {
    type Target = V;

    fn deref(&self) -> &Self::Target {
        &self.value
    }
}

/// A directed acyclic graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dag<K, V> {
    graph: BTreeMap<K, Box<Node<K, V>>>,
    // Count each edge at its origin, including during merges and pruning.
    edges: usize,
    sources: Neighbors<K>,
    sinks: Neighbors<K>,
}

/// Nodes incomparable with the current node during [`Dag::prune_by`],
/// in ascending key order.
///
/// On a path this iterator is empty. Otherwise, the first call to
/// [`Iterator::next`] computes reachability in both directions from the
/// current node.
pub struct Incomparable<'a, K, V> {
    /// The current node and its graph, held until the first call to `next`.
    pending_reachability: Option<Reachability<'a, K, V>>,
    comparable: BTreeSet<K>,
    nodes: btree_map::Iter<'a, K, Box<Node<K, V>>>,
}

struct Reachability<'a, K, V> {
    dag: &'a Dag<K, V>,
    key: K,
    current: &'a Node<K, V>,
}

impl<K, V> Incomparable<'_, K, V> {
    fn empty() -> Self {
        Self {
            pending_reachability: None,
            comparable: BTreeSet::new(),
            nodes: btree_map::Iter::default(),
        }
    }
}

impl<'a, K: Ord + Copy, V> Iterator for Incomparable<'a, K, V> {
    type Item = (&'a K, &'a Node<K, V>);

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(Reachability { dag, key, current }) = self.pending_reachability.take() {
            self.comparable.insert(key);
            let mut pending = Vec::new();
            dag.collect_reachable(current, |n| &n.outgoing, &mut self.comparable, &mut pending);
            dag.collect_reachable(current, |n| &n.incoming, &mut self.comparable, &mut pending);
            if self.comparable.len() != dag.len() {
                self.nodes = dag.graph.iter();
            }
        }
        self.nodes
            .find_map(|(k, node)| (!self.comparable.contains(k)).then_some((k, node.as_ref())))
    }
}

impl<K: Ord + Copy, V> Dag<K, V> {
    /// Create a new empty DAG.
    #[must_use]
    pub fn new() -> Self {
        Self {
            graph: BTreeMap::new(),
            edges: 0,
            sources: Neighbors::new(),
            sinks: Neighbors::new(),
        }
    }

    /// Create a DAG with a single node, initially both a source and a sink.
    pub fn singleton(key: K, value: V) -> Self {
        let mut dag = Self::new();
        dag.node(key, value);
        dag
    }

    /// Check whether there are any nodes in the graph.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.graph.is_empty()
    }

    /// Return the number of nodes in the graph.
    #[must_use]
    pub fn len(&self) -> usize {
        self.graph.len()
    }

    /// Iterate over all node keys in ascending key order.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.graph.keys()
    }

    /// Return the number of edges in the graph.
    #[must_use]
    pub fn edge_count(&self) -> usize {
        self.edges
    }

    /// Whether the entire DAG is a single directed path.
    #[must_use]
    pub fn is_path(&self) -> bool {
        let sources = self.sources.len();
        let sinks = self.sinks.len();
        let edges = self.edges;
        let nodes = self.len();
        sources == 1 && sinks == 1 && edges == nodes - 1
    }

    /// Insert a new isolated node and return `None`.
    ///
    /// If the key already exists, replace its value and return the previous
    /// value, preserving all incoming and outgoing edges.
    pub fn node(&mut self, key: K, value: V) -> Option<V> {
        match self.graph.entry(key) {
            btree_map::Entry::Occupied(mut entry) => {
                Some(core::mem::replace(&mut entry.get_mut().value, value))
            }
            btree_map::Entry::Vacant(entry) => {
                entry.insert(Box::new(Node::new(value)));
                self.sources.insert(key);
                self.sinks.insert(key);
                None
            }
        }
    }

    /// Add the directed edge `from -> to`.
    pub fn edge(&mut self, from: K, to: K) {
        if let Some(node) = self.graph.get_mut(&from) {
            if node.outgoing.insert(to) {
                self.edges += 1;
            }
            self.sinks.remove(&from);
        }
        if let Some(node) = self.graph.get_mut(&to) {
            node.incoming.insert(from);
            self.sources.remove(&to);
        }
    }

    /// Check if the graph contains a node.
    pub fn contains(&self, key: &K) -> bool {
        self.graph.contains_key(key)
    }

    /// Get a node.
    pub fn get(&self, key: &K) -> Option<&Node<K, V>> {
        self.graph.get(key).map(Box::as_ref)
    }

    fn get_key_value(&self, key: &K) -> Option<(&K, &V)> {
        self.graph
            .get_key_value(key)
            .map(|(k, node)| (k, &node.value))
    }

    /// Check whether the graph contains the edge `from -> to`.
    pub fn has_edge(&self, from: &K, to: &K) -> bool {
        self.get(from).is_some_and(|n| n.outgoing.contains(to))
    }

    /// Iterate over sinks, the nodes with no outgoing edges.
    pub fn sinks(&self) -> impl Iterator<Item = (&K, &Node<K, V>)> + '_ {
        self.sinks
            .iter()
            .filter_map(|k| self.get(k).map(|n| (k, n)))
    }

    /// Iterate over sources, the nodes with no incoming edges.
    pub fn sources(&self) -> impl Iterator<Item = (&K, &Node<K, V>)> + '_ {
        self.sources
            .iter()
            .filter_map(|k| self.get(k).map(|n| (k, n)))
    }

    /// Merge a DAG into this one.
    pub fn merge(&mut self, mut other: Self) {
        let Some((sink, _)) = other.sinks().next() else {
            return;
        };
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::<K>::from([*sink]);

        while let Some(next) = queue.pop_front() {
            if !visited.insert(next) {
                continue;
            }
            if let Some(node) = other.graph.remove(&next) {
                if !self.contains(&next) {
                    self.node(next, node.value);
                }
                for k in &node.incoming {
                    self.edge(*k, next);
                }
                for k in &node.outgoing {
                    self.edge(next, *k);
                }
                queue.extend(node.incoming.iter());
            }
        }
    }

    /// Return a reverse topological ordering of the graph's nodes.
    pub fn sorted(&self) -> VecDeque<K> {
        self.sorted_by(Ord::cmp)
    }

    /// Return a reverse topological ordering of the graph's nodes.
    /// Uses a comparison function to sort partially ordered nodes.
    pub fn sorted_by<F>(&self, mut compare: F) -> VecDeque<K>
    where
        F: FnMut(&K, &K) -> Ordering,
    {
        let mut order = VecDeque::new(); // Stores the reverse topological order.
        let mut visited = BTreeSet::new(); // Nodes that have been visited.
        let mut keys = self.keys().collect::<Vec<_>>();

        // The `visit` function builds the list in reverse order, so we counter-act
        // that here.
        keys.sort_by(|a, b| compare(a, b).reverse());

        for node in keys {
            self.visit(node, &mut visited, &mut order);
        }
        order
    }

    #[cfg(test)]
    fn prune<F>(&mut self, roots: Vec<K>, filter: F)
    where
        F: for<'r> FnMut(&'r K, &'r Node<K, V>, Incomparable<'r, K, V>) -> ControlFlow<()>,
    {
        self.prune_by(roots, filter, |(k1, _), (k2, _)| k1.cmp(k2))
    }

    /// Fold over the graph in reverse topological order, pruning branches along the way.
    /// This depth-first traversal uses `ordering` to sort the starting nodes
    /// and each node's incoming neighbors.
    ///
    /// The filter receives a lazy iterator over the remaining nodes incomparable
    /// with the current node. Neither node can reach the other by a directed path.
    ///
    /// To continue traversing a branch, return [`ControlFlow::Continue`] from the
    /// filter function. To stop traversal of a branch and prune it,
    /// return [`ControlFlow::Break`].
    pub fn prune_by<F, P>(&mut self, mut roots: Vec<K>, mut filter: F, ordering: P)
    where
        F: for<'r> FnMut(&'r K, &'r Node<K, V>, Incomparable<'r, K, V>) -> ControlFlow<()>,
        P: Fn((&K, &V), (&K, &V)) -> Ordering,
    {
        if let [root] = roots.as_slice()
            && self.is_path()
        {
            let mut next = Some(*root);
            while let Some(key) = next
                && let Some(node) = self.get(&key)
            {
                if filter(&key, node, Incomparable::empty()).is_break() {
                    self.remove(&key);
                    break;
                }
                next = node.incoming().next().copied();
            }
            return;
        }

        let mut visited = BTreeSet::new();
        let mut result = VecDeque::new();

        roots.sort_by(|x, y| option_cmp(self.get_key_value(x), self.get_key_value(y), &ordering));

        for root in roots.iter().rev() {
            self.visit_by(root, &mut visited, &mut result, &ordering);
        }

        for next in result {
            if let Some(node) = self.get(&next) {
                match filter(&next, node, self.incomparable_with(next, node)) {
                    ControlFlow::Continue(()) => {}
                    ControlFlow::Break(()) => {
                        // Also remove every node that can reach this one.
                        self.remove(&next);
                    }
                }
            }
        }
    }

    /// Fold over the graph in reverse topological order, skipping certain branches.
    /// This is a depth-first traversal.
    ///
    /// To continue traversing a branch, return [`ControlFlow::Continue`] from the
    /// filter function. To stop traversal of a branch, return [`ControlFlow::Break`].
    pub fn fold<A, F>(&self, roots: &[K], mut acc: A, mut filter: F) -> A
    where
        F: for<'r> FnMut(A, &'r K, &'r Node<K, V>) -> ControlFlow<A, A>,
    {
        let mut visited = BTreeSet::new();
        let mut result = VecDeque::new();
        let mut skip = BTreeSet::new();
        let mut pending = Vec::new();

        assert!(
            roots.is_sorted_by(|a, b| a < b),
            "The roots must be sorted in ascending order"
        );

        for root in roots.iter().rev() {
            self.visit(root, &mut visited, &mut result);
        }

        for next in result {
            if skip.contains(&next) {
                continue;
            }
            if let Some(node) = self.get(&next) {
                match filter(acc, &next, node) {
                    ControlFlow::Continue(a) => {
                        acc = a;
                    }
                    ControlFlow::Break(a) => {
                        self.collect_reachable(node, |n| &n.incoming, &mut skip, &mut pending);
                        acc = a;
                    }
                }
            }
        }
        acc
    }

    /// Remove a node and every node that can reach it.
    pub fn remove(&mut self, key: &K) -> Option<Node<K, V>> {
        let root = self.remove_node(key)?;
        let mut pending = Vec::from_iter(root.incoming.iter().copied());

        while let Some(next) = pending.pop() {
            if let Some(node) = self.remove_node(&next) {
                pending.extend(node.incoming);
            }
        }
        Some(root)
    }

    fn remove_node(&mut self, key: &K) -> Option<Node<K, V>> {
        let node = *self.graph.remove(key)?;
        self.edges -= node.outgoing.len();
        self.sources.remove(key);
        self.sinks.remove(key);

        for k in &node.outgoing {
            if let Some(target) = self.graph.get_mut(k) {
                target.incoming.remove(key);
                if target.incoming.is_empty() {
                    self.sources.insert(*k);
                }
            }
        }
        Some(node)
    }

    /// Keys of nodes that reach `to` by a nonempty path, in key order.
    #[cfg(test)]
    pub fn reached_by(&self, to: &Node<K, V>) -> Vec<K> {
        let mut keys = BTreeSet::new();
        self.collect_reachable(to, |n| &n.incoming, &mut keys, &mut Vec::new());
        keys.into_iter().collect()
    }

    /// Keys of nodes that `from` reaches by a nonempty path, in key order.
    #[cfg(test)]
    pub fn reaches(&self, from: &Node<K, V>) -> Vec<K> {
        let mut keys = BTreeSet::new();
        self.collect_reachable(from, |n| &n.outgoing, &mut keys, &mut Vec::new());
        keys.into_iter().collect()
    }

    fn collect_reachable(
        &self,
        from: &Node<K, V>,
        neighbors: impl Fn(&Node<K, V>) -> &Neighbors<K>,
        visited: &mut BTreeSet<K>,
        pending: &mut Vec<K>,
    ) {
        pending.extend(neighbors(from).iter().copied());
        while let Some(key) = pending.pop() {
            if let Some(node) = self.get(&key)
                && visited.insert(key)
            {
                pending.extend(neighbors(node).iter().copied());
            }
        }
    }

    /// Lazily yield the nodes incomparable with this node under reachability.
    fn incomparable_with<'a>(&'a self, key: K, current: &'a Node<K, V>) -> Incomparable<'a, K, V> {
        Incomparable {
            pending_reachability: (!self.is_path()).then_some(Reachability {
                dag: self,
                key,
                current,
            }),
            ..Incomparable::empty()
        }
    }

    fn visit(&self, key: &K, visited: &mut BTreeSet<K>, order: &mut VecDeque<K>) {
        self.visit_by(key, visited, order, &|(a, _), (b, _)| a.cmp(b));
    }

    fn visit_by(
        &self,
        key: &K,
        visited: &mut BTreeSet<K>,
        order: &mut VecDeque<K>,
        ordering: &impl Fn((&K, &V), (&K, &V)) -> Ordering,
    ) {
        enum Step<K> {
            Visit(K),
            Finish(K),
        }

        let mut stack = vec![Step::Visit(*key)];
        let mut incoming = Vec::new();
        while let Some(step) = stack.pop() {
            match step {
                Step::Visit(key) => {
                    if !visited.insert(key) {
                        continue;
                    }
                    stack.push(Step::Finish(key));
                    if let Some(node) = self.get(&key) {
                        incoming.extend(node.incoming.iter().filter_map(|k| self.get_key_value(k)));
                        incoming.sort_by(|&x, &y| ordering(x, y));
                        stack.extend(incoming.drain(..).map(|(k, _)| Step::Visit(*k)));
                    }
                }
                Step::Finish(key) => order.push_front(key),
            }
        }
    }
}

impl<K: Ord + Copy + fmt::Display, V> Dag<K, V> {
    /// Return the graph in "dot" format.
    #[must_use]
    pub fn to_dot(&self) -> String {
        let mut output = String::new();

        writeln!(output, "digraph G {{").ok();
        for (k, v) in self.graph.iter() {
            for d in &v.outgoing {
                writeln!(output, "\t\"{k}\" -> \"{d}\";").ok();
            }
        }
        writeln!(output, "}}").ok();

        output
    }
}

impl<K: Ord + Copy + fmt::Debug, V> Index<&K> for Dag<K, V> {
    type Output = Node<K, V>;

    fn index(&self, key: &K) -> &Self::Output {
        self.get(key)
            .unwrap_or_else(|| panic!("Dag::index: node {key:?} not found in graph"))
    }
}

fn option_cmp<T, F: Fn(T, T) -> Ordering>(a: Option<T>, b: Option<T>, ordering: F) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => ordering(x, y),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn representation_tracks_neighbor_count() {
        let mut keys = Neighbors::new();
        keys.remove(&1);
        assert!(matches!(keys, Neighbors::None));
        assert!(!keys.contains(&1));
        assert_eq!(keys.len(), 0);

        keys.insert(2);
        keys.insert(2);
        keys.remove(&1);
        assert!(matches!(keys, Neighbors::One(2)));

        keys.insert(3);
        assert!(matches!(&keys, Neighbors::Many(set) if set.len() == 2));
        keys.insert(1);
        keys.insert(3);
        assert!(keys.iter().copied().eq([1, 2, 3]));
        assert!(keys.clone().into_iter().eq([1, 2, 3]));

        keys.remove(&2);
        keys.remove(&3);
        assert!(matches!(keys, Neighbors::One(1)));
        assert!(keys.iter().copied().eq([1]));
        assert!(keys.clone().into_iter().eq([1]));

        keys.remove(&1);
        assert!(matches!(keys, Neighbors::None));
        assert!(keys.is_empty());
        assert_eq!(keys.iter().next(), None);
        assert_eq!(keys.clone().into_iter().next(), None);
        assert_eq!(keys, Neighbors::new());
    }

    #[test]
    fn len() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());
        dag.node(2, ());

        assert_eq!(dag.len(), 3);
    }

    #[test]
    fn is_empty() {
        let mut dag = Dag::new();
        assert!(dag.is_empty());

        dag.node(0, ());
        assert!(!dag.is_empty());
    }

    #[test]
    fn replace_node_value() {
        let mut dag = Dag::new();
        assert_eq!(dag.node(0, "source"), None);
        dag.node(1, "middle");
        dag.node(2, "sink");
        dag.edge(0, 1);
        dag.edge(1, 2);

        assert_eq!(dag.node(1, "updated"), Some("middle"));
        assert_eq!(*dag[&1].value(), "updated");
        assert!(dag[&1].incoming().copied().eq([0]));
        assert!(dag[&1].outgoing().copied().eq([2]));
        assert_eq!(dag.edge_count(), 2);
        assert!(dag.is_path());

        assert_eq!(dag.node(0, "start"), Some("source"));
        dag.edge(0, 2);
        assert_eq!(dag.edge_count(), 3);
        assert!(!dag.is_path());
        let mut visited = Vec::new();
        dag.prune(vec![2], |&key, _, _| {
            visited.push(key);
            ControlFlow::Continue(())
        });
        assert_eq!(visited, [2, 1, 0]);
    }

    #[test]
    fn path_after_pruning() {
        let mut dag = Dag::new();
        assert!(!dag.is_path());
        dag.node(0, ());
        assert!(dag.is_path());
        dag.node(1, ());
        assert!(!dag.is_path());
        dag.edge(1, 0);
        dag.edge(1, 0);
        assert_eq!(dag.edge_count(), 1);
        assert!(dag.is_path());

        dag.node(2, ());
        dag.edge(2, 0);
        assert!(!dag.is_path());
        dag.node(3, ());
        dag.edge(3, 1);
        dag.edge(3, 2);
        dag.edge(3, 1);
        assert_eq!(dag.edge_count(), 4);
        assert!(!dag.is_path());

        dag.remove(&1);
        assert_eq!(dag.edge_count(), 1);
        assert!(dag.is_path());
        dag.remove(&0);
        assert_eq!(dag.edge_count(), 0);
        assert!(!dag.is_path());
    }

    #[test]
    fn edges() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());
        dag.edge(0, 1);

        assert!(dag.has_edge(&0, &1));
        assert!(!dag.has_edge(&1, &0));
    }

    #[test]
    fn get() {
        let mut dag = Dag::new();

        dag.node(0, "rad");
        dag.node(1, "dar");

        assert_eq!(*dag[&0].value(), "rad");
        assert_eq!(*dag[&1].value(), "dar");
        assert!(dag.get(&2).is_none());
    }

    #[test]
    fn cycle() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());

        dag.edge(0, 1);
        dag.edge(1, 0);

        let mut sorted = dag.sorted();
        let expected: &[&[i32]] = &[&[0, 1], &[1, 0]];

        assert!(expected.contains(&&*sorted.make_contiguous()));
    }

    #[test]
    fn merge_1() {
        let mut a = Dag::new();
        let mut b = Dag::new();
        let mut c = Dag::new();

        a.node(0, ());
        a.node(1, ());
        a.edge(1, 0);

        b.node(0, ());
        b.node(2, ());
        b.edge(2, 0);

        c.merge(a);
        c.merge(b);

        assert!(c.get(&0).is_some());
        assert!(c.get(&1).is_some());
        assert!(c.get(&2).is_some());
        assert!(c.has_edge(&1, &0));
        assert!(c.has_edge(&2, &0));
    }

    #[test]
    fn merge_2() {
        let mut a = Dag::new();
        let mut b = Dag::new();

        a.node(0, ());
        a.node(1, ());
        a.node(2, ());
        a.edge(1, 0);
        a.edge(2, 0);

        b.node(0, ());
        b.node(1, ());
        b.node(2, ());
        b.node(3, ());
        b.node(4, ());
        b.edge(1, 0);
        b.edge(2, 0);
        b.edge(3, 0);
        b.edge(4, 2);

        assert!(a.sources.contains(&2));

        a.merge(b);

        assert_eq!(a.edge_count(), 4);
        assert!(a.get(&0).is_some());
        assert!(a.get(&1).is_some());
        assert!(a.get(&2).is_some());
        assert!(a.get(&3).is_some());
        assert!(a.get(&4).is_some());
        assert!(a.has_edge(&4, &2));
        assert!(a.get(&2).unwrap().incoming.contains(&4));
        assert!(a.get(&0).unwrap().incoming.contains(&3));
        assert!(a.sources.contains(&1));
        assert!(!a.sources.contains(&2));
        assert!(a.sources.contains(&3));
        assert!(a.sources.contains(&4));
        assert!(a.sinks.contains(&0));
    }

    #[test]
    fn diamond() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());
        dag.node(2, ());
        dag.node(3, ());

        dag.edge(1, 0);
        dag.edge(2, 0);
        dag.edge(3, 1);
        dag.edge(3, 2);

        assert_eq!(dag.sources().map(|(k, _)| *k).collect::<Vec<_>>(), vec![3]);
        assert_eq!(dag.sinks().map(|(k, _)| *k).collect::<Vec<_>>(), vec![0]);

        // All of the possible sort orders for the above graph.
        let expected: &[&[i32]] = &[&[0, 1, 2, 3], &[0, 2, 1, 3]];
        let mut actual = dag.sorted();

        assert!(expected.contains(&&*actual.make_contiguous()), "{actual:?}");
    }

    #[test]
    fn complex() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());
        dag.node(2, ());
        dag.node(3, ());
        dag.node(4, ());
        dag.node(5, ());

        dag.edge(3, 2);
        dag.edge(1, 3);
        dag.edge(2, 5);
        dag.edge(0, 5);
        dag.edge(0, 4);
        dag.edge(1, 4);

        assert!(dag.sources().map(|(k, _)| *k).eq([0, 1]));
        assert!(dag.sinks().map(|(k, _)| *k).eq([4, 5]));

        // All of the possible sort orders for the above graph.
        let expected = &[
            [4, 5, 0, 2, 3, 1],
            [4, 5, 2, 0, 3, 1],
            [4, 5, 2, 3, 0, 1],
            [4, 5, 2, 3, 1, 0],
            [5, 2, 3, 4, 0, 1],
            [5, 2, 3, 4, 1, 0],
            [5, 2, 4, 0, 3, 1],
            [5, 2, 4, 3, 0, 1],
            [5, 2, 4, 3, 1, 0],
            [5, 4, 0, 2, 3, 1],
            [5, 4, 2, 0, 3, 1],
            [5, 4, 2, 3, 0, 1],
            [5, 4, 2, 3, 1, 0],
        ];
        let mut sorts = BTreeSet::new();
        let mut rng = fastrand::Rng::new();

        while sorts.len() < expected.len() {
            sorts.insert(
                dag.sorted_by(|a, b| if rng.bool() { a.cmp(b) } else { b.cmp(a) })
                    .make_contiguous()
                    .to_vec(),
            );
        }
        for e in expected {
            assert!(sorts.remove(e.to_vec().as_slice()));
        }
        assert!(sorts.is_empty());
    }

    #[test]
    fn fold_sorting_1() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("A3", ());
        dag.node("B1", ());
        dag.node("B2", ());
        dag.node("B3", ());
        dag.node("C1", ());

        dag.edge("A1", "R");
        dag.edge("A2", "R");
        dag.edge("A3", "R");

        dag.edge("B1", "A1");
        dag.edge("B2", "A1");
        dag.edge("B3", "A2");
        dag.edge("B3", "A3");

        dag.edge("C1", "B1");
        dag.edge("C1", "B2");
        dag.edge("C1", "B3");

        let acc = dag.fold(&["R"], Vec::new(), |mut acc, key, _| {
            acc.push(*key);
            ControlFlow::Continue(acc)
        });
        assert_eq!(acc, vec!["R", "A1", "B1", "B2", "A2", "A3", "B3", "C1"]);
    }

    #[test]
    fn fold_sorting_2() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("A3", ());
        dag.node("B1", ());
        dag.node("C1", ());
        dag.node("C2", ());
        dag.node("C3", ());

        dag.edge("A1", "R");
        dag.edge("A2", "A1");
        dag.edge("A3", "A2");

        dag.edge("B1", "R");

        dag.edge("C1", "B1");
        dag.edge("C1", "A3");
        dag.edge("C2", "B1");
        dag.edge("C2", "A3");
        dag.edge("C3", "B1");
        dag.edge("C3", "A3");

        let acc = dag.fold(&["R"], Vec::new(), |mut acc, key, _| {
            acc.push(*key);
            ControlFlow::Continue(acc)
        });

        assert_eq!(acc, vec!["R", "A1", "A2", "A3", "B1", "C1", "C2", "C3"]);
        assert_eq!(dag.sorted(), acc);
    }

    #[test]
    fn fold_diamond() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("B", ());

        dag.edge("A1", "R");
        dag.edge("A2", "R");
        dag.edge("B", "A1");
        dag.edge("B", "A2");

        let acc = dag.fold(&["R"], Vec::new(), |mut acc, key, _| {
            acc.push(*key);
            ControlFlow::Continue(acc)
        });
        assert_eq!(acc, vec!["R", "A1", "A2", "B"]);

        let sorted = dag.sorted();
        assert_eq!(sorted, acc);
    }

    #[test]
    fn fold_multiple_roots() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());

        dag.edge("A1", "R");
        dag.edge("A2", "R");

        let acc = dag.fold(&["A1", "A2"], Vec::new(), |mut acc, key, _| {
            acc.push(*key);
            ControlFlow::Continue(acc)
        });
        assert_eq!(acc, &["A1", "A2"]);
    }

    #[test]
    fn fold_reject() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("B1", ());
        dag.node("C1", ());
        dag.node("D1", ());

        dag.edge("A1", "R");
        dag.edge("A2", "R");
        dag.edge("B1", "A1");
        dag.edge("C1", "B1");
        dag.edge("D1", "C1");
        dag.edge("D1", "A2");

        let a1 = dag.get(&"A1").unwrap();
        assert_eq!(dag.reached_by(a1), vec!["B1", "C1", "D1"]);

        let acc = dag.fold(&["R"], Vec::new(), |mut acc, key, _| {
            if *key == "A1" {
                ControlFlow::Break(acc)
            } else {
                acc.push(*key);
                ControlFlow::Continue(acc)
            }
        });
        assert_eq!(acc, vec!["R", "A2"]);

        let acc = dag.fold(&["R"], Vec::new(), |mut acc, key, _| {
            if *key == "A2" {
                ControlFlow::Break(acc)
            } else {
                acc.push(*key);
                ControlFlow::Continue(acc)
            }
        });
        assert_eq!(acc, vec!["R", "A1", "B1", "C1"]);
    }

    #[test]
    fn remove() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("A3", ());
        dag.node("B1", ());
        dag.node("C1", ());
        dag.node("D1", ());

        dag.edge("A1", "R");
        dag.edge("A2", "R");
        dag.edge("A3", "A2");
        dag.edge("B1", "A1");
        dag.edge("B1", "A2");
        dag.edge("C1", "B1");
        dag.edge("C1", "A3");
        dag.edge("D1", "C1");
        dag.edge("D1", "A2");

        dag.remove(&"C1");
        assert!(dag.get(&"C1").is_none());
        assert!(dag.get(&"D1").is_none());
        assert!(!dag.sources.contains(&"D1"));
        assert_eq!(dag.sources.iter().collect::<Vec<_>>(), vec![&"A3", &"B1"]);

        dag.remove(&"A3");
        assert_eq!(dag.sources.iter().collect::<Vec<_>>(), vec![&"B1"]);

        dag.remove(&"A1");
        assert!(dag.get(&"A1").is_none());
        assert!(dag.get(&"B1").is_none());
        assert!(dag.get(&"A2").is_some());
        assert_eq!(dag.sources.iter().collect::<Vec<_>>(), vec![&"A2"]);

        dag.remove(&"R");
        assert!(dag.is_empty());
        assert!(dag.sources.is_empty());
        assert!(dag.sinks.is_empty());
    }

    #[test]
    fn prune_1() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("B1", ());
        dag.node("C1", ());
        dag.node("D1", ());

        dag.edge("A1", "R");
        dag.edge("A2", "R");
        dag.edge("B1", "A1");
        dag.edge("C1", "B1");
        dag.edge("D1", "C1");
        dag.edge("D1", "A2");

        let a1 = dag.get(&"A1").unwrap();
        assert_eq!(dag.reached_by(a1), vec!["B1", "C1", "D1"]);

        dag.prune(vec!["R"], |key, _, _| {
            if key == &"B1" {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        assert_eq!(dag.sorted(), vec!["R", "A1", "A2"]);
    }

    #[test]
    fn prune_from_middle_of_path() {
        let mut dag = Dag::singleton(0, ());
        for i in 1..5 {
            dag.node(i, ());
            dag.edge(i, i - 1);
        }

        let mut visited = Vec::new();
        dag.prune(vec![1], |&key, _, mut incomparable| {
            assert!(incomparable.next().is_none());
            visited.push(key);
            if key == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        assert_eq!(visited, [1, 2, 3]);
        assert_eq!(dag.sorted(), [0, 1, 2]);
        assert!(dag.is_path());
    }

    #[test]
    fn incomparable_nodes() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("A3", ());
        dag.node("A4", ());
        dag.node("B1", ());
        dag.node("C1", ());
        dag.node("C2", ());
        dag.node("C3", ());

        dag.edge("A1", "R");
        dag.edge("A2", "A1");
        dag.edge("A3", "A2");

        dag.edge("B1", "A2");

        dag.edge("C1", "R");
        dag.edge("C2", "C1");
        dag.edge("C3", "C2");

        dag.edge("A4", "B1");
        dag.edge("A4", "C3");
        dag.edge("A4", "A3");

        let incomparable = |key| {
            dag.incomparable_with(key, &dag[&key])
                .map(|(k, _)| *k)
                .collect::<Vec<_>>()
        };
        assert_eq!(incomparable("A3"), ["B1", "C1", "C2", "C3"]);
        assert!(incomparable("A4").is_empty());
        assert_eq!(incomparable("C1"), ["A1", "A2", "A3", "B1"]);
        assert_eq!(incomparable("C2"), ["A1", "A2", "A3", "B1"]);
        assert_eq!(incomparable("B1"), ["A3", "C1", "C2", "C3"]);
        assert!(incomparable("R").is_empty());
    }

    /// Walking both directions from every node would make pruning
    /// quadratic in the length of the history.
    #[test]
    fn prune_avoids_quadratic_reachability_walks() {
        use core::cell::Cell;

        std::thread_local!(static COMPARISONS: Cell<usize> = const { Cell::new(0) });

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct Key(usize);

        impl Ord for Key {
            fn cmp(&self, other: &Self) -> Ordering {
                COMPARISONS.set(COMPARISONS.get() + 1);
                self.0.cmp(&other.0)
            }
        }

        impl PartialOrd for Key {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        const LEN: usize = 1_000;

        let mut dag = Dag::singleton(Key(0), ());
        for i in 1..LEN {
            dag.node(Key(i), ());
            dag.edge(Key(i), Key(i - 1));
        }

        // A direct query on a path needs no key comparisons.
        let key = Key(LEN / 2);
        let node = &dag[&key];
        COMPARISONS.set(0);
        assert!(dag.incomparable_with(key, node).next().is_none());
        assert_eq!(COMPARISONS.get(), 0);

        // Even when the caller asks for incomparable nodes, a path has none.
        COMPARISONS.set(0);
        dag.prune(vec![Key(0)], |_, _, mut incomparable| {
            assert!(incomparable.next().is_none());
            ControlFlow::Continue(())
        });
        assert!(COMPARISONS.get() < LEN * LEN);

        // Off the fast path, ignoring the iterator must still be cheap.
        dag.node(Key(LEN), ());
        assert!(!dag.is_path());
        let node = &dag[&key];
        COMPARISONS.set(0);
        let mut incomparable = dag.incomparable_with(key, node);
        assert_eq!(COMPARISONS.get(), 0);
        assert_eq!(incomparable.next().map(|(k, _)| *k), Some(Key(LEN)));
        COMPARISONS.set(0);
        assert!(incomparable.next().is_none());
        assert_eq!(COMPARISONS.get(), 0);

        COMPARISONS.set(0);
        let mut visited = 0;
        dag.prune(vec![Key(0)], |_, _, _| {
            visited += 1;
            ControlFlow::Continue(())
        });

        assert_eq!(visited, LEN);
        let comparisons = COMPARISONS.get();
        assert!(comparisons < LEN * LEN, "{comparisons} comparisons");
    }

    #[test]
    fn prune_2() {
        let mut dag = Dag::new();

        dag.node("R", ());
        dag.node("A1", ());
        dag.node("A2", ());
        dag.node("A3", ());
        dag.node("B1", ());
        dag.node("C1", ());
        dag.node("C2", ());
        dag.node("C3", ());

        dag.edge("A1", "R");
        dag.edge("A2", "A1");
        dag.edge("A3", "A2");

        dag.edge("B1", "R");

        dag.edge("C1", "B1");
        dag.edge("C1", "A3");
        dag.edge("C2", "B1");
        dag.edge("C2", "A3");
        dag.edge("C3", "B1");
        dag.edge("C3", "A3");

        let mut order = VecDeque::new();

        dag.prune(vec!["R"], |key, _, _| {
            order.push_back(*key);
            ControlFlow::Continue(())
        });
        assert_eq!(order, dag.sorted());
    }

    #[test]
    fn prune_by_sorting() {
        let mut dag = Dag::new();

        dag.node("R", 0);
        dag.node("A1", 1);
        dag.node("A2", 2);
        dag.node("A3", 3);
        dag.node("B1", 1);
        dag.node("B2", 2);
        dag.node("B3", 3);
        dag.node("C1", 1);

        dag.edge("A1", "R");
        dag.edge("A2", "R");
        dag.edge("A3", "R");

        dag.edge("B1", "A1");
        dag.edge("B2", "A1");
        dag.edge("B3", "A2");
        dag.edge("B3", "A3");

        dag.edge("C1", "B1");
        dag.edge("C1", "B2");
        dag.edge("C1", "B3");

        let mut order = Vec::new();
        dag.prune_by(
            vec!["R"],
            |key, _, _| {
                order.push(*key);
                ControlFlow::Continue(())
            },
            |(a, _), (b, _)| a.cmp(b),
        );
        assert_eq!(order, vec!["R", "A1", "B1", "B2", "A2", "A3", "B3", "C1"]);

        let mut order = Vec::new();
        dag.prune_by(
            vec!["R"],
            |key, _, _| {
                order.push(*key);
                ControlFlow::Continue(())
            },
            |(a, _), (b, _)| a.cmp(b).reverse(),
        );
        assert_eq!(order, vec!["R", "A3", "A2", "B3", "A1", "B2", "B1", "C1"]);

        let mut order = Vec::new();
        dag.prune_by(
            vec!["R"],
            |key, _, _| {
                order.push(*key);
                ControlFlow::Continue(())
            },
            |(_, a), (_, b)| a.cmp(b).reverse(),
        );
        assert_eq!(order, vec!["R", "A3", "A2", "B3", "A1", "B2", "B1", "C1"]);
    }

    #[test]
    fn prune_by_multiple_roots() {
        let mut dag = Dag::new();

        dag.node("R", 0);
        // "888eb19" has an earlier timestamp (100), while "f10f66a" has a later timestamp (999)
        // and a larger key.
        dag.node("888eb19", 100);
        dag.node("f10f66a", 999);

        dag.edge("888eb19", "R");
        dag.edge("f10f66a", "R");

        let mut order = Vec::new();
        dag.prune(vec!["888eb19", "f10f66a"], |key, _, _| {
            order.push(*key);
            ControlFlow::Continue(())
        });
        assert_eq!(order, vec!["888eb19", "f10f66a"]);

        let mut order = Vec::new();
        dag.prune_by(
            vec!["888eb19", "f10f66a"],
            |key, _, _| {
                order.push(*key);
                ControlFlow::Continue(())
            },
            |(k1, v1), (k2, v2)| v1.cmp(v2).then(k1.cmp(k2)),
        );
        assert_eq!(order, vec!["888eb19", "f10f66a"]);

        let mut order = Vec::new();
        dag.prune_by(
            vec!["888eb19", "f10f66a"],
            |key, _, _| {
                order.push(*key);
                ControlFlow::Continue(())
            },
            |(k1, v1), (k2, v2)| v2.cmp(v1).then(k2.cmp(k1)),
        );
        assert_eq!(order, vec!["f10f66a", "888eb19"]);
    }

    #[test]
    fn contains() {
        let mut dag = Dag::<u8, ()>::new();

        assert!(!dag.contains(&0));

        dag.node(0, ());
        dag.node(1, ());
        dag.edge(0, 1);
        dag.node(2, ());
        dag.edge(2, 1);
        dag.edge(2, 0);
        dag.node(3, ());

        for i in 0..4 {
            assert!(dag.contains(&i));
        }
        assert!(!dag.contains(&4));
    }
}
