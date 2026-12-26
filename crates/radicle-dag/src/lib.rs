//! Directed-acyclic graph implementation.
#![warn(missing_docs)]
use std::{
    borrow::Borrow,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, VecDeque, btree_set},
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
    dependencies: Neighbors<K>,
    dependents: Neighbors<K>,
}

impl<K, V> Node<K, V> {
    fn new(value: V) -> Self {
        Self {
            value,
            dependencies: Neighbors::new(),
            dependents: Neighbors::new(),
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

    /// Iterate over the keys of nodes this node depends on, in ascending order.
    pub fn dependencies(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.dependencies.iter()
    }

    /// Iterate over the keys of nodes that depend on this node, in ascending order.
    pub fn dependents(&self) -> impl DoubleEndedIterator<Item = &K> + Clone {
        self.dependents.iter()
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
    tips: Neighbors<K>,
    roots: Neighbors<K>,
}

impl<K: Ord + Copy, V> Dag<K, V> {
    /// Create a new empty DAG.
    #[must_use]
    pub fn new() -> Self {
        Self {
            graph: BTreeMap::new(),
            tips: Neighbors::new(),
            roots: Neighbors::new(),
        }
    }

    /// Create a DAG with a root node.
    pub fn root(key: K, value: V) -> Self {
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

    /// Add a node to the graph.
    pub fn node(&mut self, key: K, value: V) -> Option<Node<K, V>> {
        self.tips.insert(key);
        self.roots.insert(key);
        self.graph
            .insert(key, Box::new(Node::new(value)))
            .map(|node| *node)
    }

    /// Add a dependency from one node to the other.
    pub fn dependency(&mut self, from: K, to: K) {
        if let Some(node) = self.graph.get_mut(&from) {
            node.dependencies.insert(to);
            self.roots.remove(&from);
        }
        if let Some(node) = self.graph.get_mut(&to) {
            node.dependents.insert(from);
            self.tips.remove(&to);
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

    /// Check whether there is a dependency between two nodes.
    pub fn has_dependency(&self, from: &K, to: &K) -> bool {
        self.get(from).is_some_and(|n| n.dependencies.contains(to))
    }

    /// Get the graph's root nodes, ie. nodes which don't depend on other nodes.
    pub fn roots(&self) -> impl Iterator<Item = (&K, &Node<K, V>)> + '_ {
        self.roots
            .iter()
            .filter_map(|k| self.get(k).map(|n| (k, n)))
    }

    /// Get the graph's tip nodes, ie. nodes which aren't depended on by other nodes.
    pub fn tips(&self) -> impl Iterator<Item = (&K, &Node<K, V>)> + '_ {
        self.tips.iter().filter_map(|k| self.get(k).map(|n| (k, n)))
    }

    /// Merge a DAG into this one.
    pub fn merge(&mut self, mut other: Self) {
        let Some((root, _)) = other.roots().next() else {
            return;
        };
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::<K>::from([*root]);

        while let Some(next) = queue.pop_front() {
            if !visited.insert(next) {
                continue;
            }
            if let Some(node) = other.graph.remove(&next) {
                if !self.contains(&next) {
                    self.node(next, node.value);
                }
                for k in &node.dependents {
                    self.dependency(*k, next);
                }
                for k in &node.dependencies {
                    self.dependency(next, *k);
                }
                queue.extend(node.dependents.iter());
            }
        }
    }

    /// Return a topological ordering of the graph's nodes.
    pub fn sorted(&self) -> VecDeque<K> {
        self.sorted_by(Ord::cmp)
    }

    /// Return a topological ordering of the graph's nodes.
    /// Uses a comparison function to sort partially ordered nodes.
    pub fn sorted_by<F>(&self, mut compare: F) -> VecDeque<K>
    where
        F: FnMut(&K, &K) -> Ordering,
    {
        let mut order = VecDeque::new(); // Stores the topological order.
        let mut visited = BTreeSet::new(); // Nodes that have been visited.
        let mut keys = self.graph.keys().collect::<Vec<_>>();

        // The `visit` function builds the list in reverse order, so we counter-act
        // that here.
        keys.sort_by(|a, b| compare(a, b).reverse());

        for node in keys {
            self.visit(node, &mut visited, &mut order);
        }
        order
    }

    /// Fold over the graph in topological order, pruning branches along the way.
    /// This is a depth-first traversal.
    ///
    /// To continue traversing a branch, return [`ControlFlow::Continue`] from the
    /// filter function. To stop traversal of a branch and prune it,
    /// return [`ControlFlow::Break`].
    pub fn prune<F>(&mut self, roots: Vec<K>, filter: F)
    where
        F: for<'r> FnMut(
            &'r K,
            &'r Node<K, V>,
            Box<dyn Iterator<Item = (&'r K, &'r Node<K, V>)> + 'r>,
        ) -> ControlFlow<()>,
    {
        self.prune_by(roots, filter, |(k1, _), (k2, _)| k1.cmp(k2))
    }

    /// Fold over the graph in the order provided by `order`, pruning branches
    /// along the way.
    /// This is a depth-first traversal.
    ///
    /// To continue traversing a branch, return [`ControlFlow::Continue`] from the
    /// filter function. To stop traversal of a branch and prune it,
    /// return [`ControlFlow::Break`].
    pub fn prune_by<F, P>(&mut self, mut roots: Vec<K>, mut filter: F, ordering: P)
    where
        F: for<'r> FnMut(
            &'r K,
            &'r Node<K, V>,
            Box<dyn Iterator<Item = (&'r K, &'r Node<K, V>)> + 'r>,
        ) -> ControlFlow<()>,
        P: Fn((&K, &V), (&K, &V)) -> Ordering,
    {
        let mut visited = BTreeSet::new();
        let mut result = VecDeque::new();

        roots.sort_by(|x, y| option_cmp(self.get_key_value(x), self.get_key_value(y), &ordering));

        for root in roots.iter().rev() {
            self.visit_by(root, &mut visited, &mut result, &ordering);
        }

        for next in result {
            if let Some(node) = self.get(&next) {
                let siblings = self.siblings_of(next, node);

                match filter(&next, node, Box::new(siblings)) {
                    ControlFlow::Continue(()) => {}
                    ControlFlow::Break(()) => {
                        // When pruning a node, we remove all transitive dependents on
                        // that node.
                        self.remove(&next);
                    }
                }
            }
        }
    }

    /// Fold over the graph in topological order, skipping certain branches.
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
                        // When filtering out a node, we filter out all transitive dependents on
                        // that node by adding them to the already visited list.
                        skip.extend(self.descendants_of(node));

                        acc = a;
                    }
                }
            }
        }
        acc
    }

    /// Remove a node from the graph, and all its dependents.
    pub fn remove(&mut self, key: &K) -> Option<Node<K, V>> {
        let root = self.remove_node(key)?;
        let mut pending = Vec::from_iter(root.dependents.iter().copied());

        while let Some(next) = pending.pop() {
            if let Some(node) = self.remove_node(&next) {
                pending.extend(node.dependents);
            }
        }
        Some(root)
    }

    fn remove_node(&mut self, key: &K) -> Option<Node<K, V>> {
        let node = *self.graph.remove(key)?;
        self.tips.remove(key);
        self.roots.remove(key);

        for k in &node.dependencies {
            if let Some(dependency) = self.graph.get_mut(k) {
                dependency.dependents.remove(key);
                if dependency.dependents.is_empty() {
                    self.tips.insert(*k);
                }
            }
        }
        Some(node)
    }

    fn descendants_of(&self, from: &Node<K, V>) -> Vec<K> {
        let mut visited = BTreeSet::new();
        let mut stack = VecDeque::new();
        let mut nodes = Vec::new();

        stack.extend(from.dependents.iter());

        while let Some(key) = stack.pop_front() {
            if let Some(node) = self.get(&key)
                && visited.insert(key)
            {
                nodes.push(key);

                for &neighbour in &node.dependents {
                    stack.push_back(neighbour);
                }
            }
        }
        nodes
    }

    fn ancestors_of(&self, from: &Node<K, V>) -> Vec<K> {
        let mut visited = BTreeSet::new();
        let mut stack = VecDeque::new();
        let mut nodes = Vec::new();

        stack.extend(from.dependencies.iter());

        while let Some(key) = stack.pop_front() {
            if let Some(node) = self.get(&key)
                && visited.insert(key)
            {
                nodes.push(key);

                for &neighbour in &node.dependencies {
                    stack.push_back(neighbour);
                }
            }
        }
        nodes
    }

    /// Get the nodes that are neither an ancestor nor a descendant of the given node.
    fn siblings_of<'a>(
        &'a self,
        key: K,
        node: &'a Node<K, V>,
    ) -> impl Iterator<Item = (&'a K, &'a Node<K, V>)> {
        iter::once_with(move || {
            let mut related = BTreeSet::from([key]);
            related.extend(self.ancestors_of(node));
            related.extend(self.descendants_of(node));

            self.graph
                .iter()
                .filter_map(move |(k, node)| (!related.contains(k)).then_some((k, node.as_ref())))
        })
        .flatten()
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
        let mut dependents = Vec::new();
        while let Some(step) = stack.pop() {
            match step {
                Step::Visit(key) => {
                    if !visited.insert(key) {
                        continue;
                    }
                    stack.push(Step::Finish(key));
                    if let Some(node) = self.get(&key) {
                        dependents
                            .extend(node.dependents.iter().filter_map(|k| self.get_key_value(k)));
                        dependents.sort_by(|&x, &y| ordering(x, y));
                        stack.extend(dependents.drain(..).map(|(k, _)| Step::Visit(*k)));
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
            for d in &v.dependencies {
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
    fn dependencies() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());
        dag.dependency(0, 1);

        assert!(dag.has_dependency(&0, &1));
        assert!(!dag.has_dependency(&1, &0));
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

        dag.dependency(0, 1);
        dag.dependency(1, 0);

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
        a.dependency(1, 0);

        b.node(0, ());
        b.node(2, ());
        b.dependency(2, 0);

        c.merge(a);
        c.merge(b);

        assert!(c.get(&0).is_some());
        assert!(c.get(&1).is_some());
        assert!(c.get(&2).is_some());
        assert!(c.has_dependency(&1, &0));
        assert!(c.has_dependency(&2, &0));
    }

    #[test]
    fn merge_2() {
        let mut a = Dag::new();
        let mut b = Dag::new();

        a.node(0, ());
        a.node(1, ());
        a.node(2, ());
        a.dependency(1, 0);
        a.dependency(2, 0);

        b.node(0, ());
        b.node(1, ());
        b.node(2, ());
        b.node(3, ());
        b.node(4, ());
        b.dependency(1, 0);
        b.dependency(2, 0);
        b.dependency(3, 0);
        b.dependency(4, 2);

        assert!(a.tips.contains(&2));

        a.merge(b);

        assert!(a.get(&0).is_some());
        assert!(a.get(&1).is_some());
        assert!(a.get(&2).is_some());
        assert!(a.get(&3).is_some());
        assert!(a.get(&4).is_some());
        assert!(a.has_dependency(&4, &2));
        assert!(a.get(&2).unwrap().dependents.contains(&4));
        assert!(a.get(&0).unwrap().dependents.contains(&3));
        assert!(a.tips.contains(&1));
        assert!(!a.tips.contains(&2));
        assert!(a.tips.contains(&3));
        assert!(a.tips.contains(&4));
        assert!(a.roots.contains(&0));
    }

    #[test]
    fn diamond() {
        let mut dag = Dag::new();

        dag.node(0, ());
        dag.node(1, ());
        dag.node(2, ());
        dag.node(3, ());

        dag.dependency(1, 0);
        dag.dependency(2, 0);
        dag.dependency(3, 1);
        dag.dependency(3, 2);

        assert_eq!(dag.tips().map(|(k, _)| *k).collect::<Vec<_>>(), vec![3]);
        assert_eq!(dag.roots().map(|(k, _)| *k).collect::<Vec<_>>(), vec![0]);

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

        dag.dependency(3, 2);
        dag.dependency(1, 3);
        dag.dependency(2, 5);
        dag.dependency(0, 5);
        dag.dependency(0, 4);
        dag.dependency(1, 4);

        assert!(dag.tips().map(|(k, _)| *k).eq([0, 1]));
        assert!(dag.roots().map(|(k, _)| *k).eq([4, 5]));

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");
        dag.dependency("A3", "R");

        dag.dependency("B1", "A1");
        dag.dependency("B2", "A1");
        dag.dependency("B3", "A2");
        dag.dependency("B3", "A3");

        dag.dependency("C1", "B1");
        dag.dependency("C1", "B2");
        dag.dependency("C1", "B3");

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "A1");
        dag.dependency("A3", "A2");

        dag.dependency("B1", "R");

        dag.dependency("C1", "B1");
        dag.dependency("C1", "A3");
        dag.dependency("C2", "B1");
        dag.dependency("C2", "A3");
        dag.dependency("C3", "B1");
        dag.dependency("C3", "A3");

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");
        dag.dependency("B", "A1");
        dag.dependency("B", "A2");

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");
        dag.dependency("B1", "A1");
        dag.dependency("C1", "B1");
        dag.dependency("D1", "C1");
        dag.dependency("D1", "A2");

        let a1 = dag.get(&"A1").unwrap();
        assert_eq!(dag.descendants_of(a1), vec!["B1", "C1", "D1"]);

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");
        dag.dependency("A3", "A2");
        dag.dependency("B1", "A1");
        dag.dependency("B1", "A2");
        dag.dependency("C1", "B1");
        dag.dependency("C1", "A3");
        dag.dependency("D1", "C1");
        dag.dependency("D1", "A2");

        dag.remove(&"C1");
        assert!(dag.get(&"C1").is_none());
        assert!(dag.get(&"D1").is_none());
        assert!(!dag.tips.contains(&"D1"));
        assert_eq!(dag.tips.iter().collect::<Vec<_>>(), vec![&"A3", &"B1"]);

        dag.remove(&"A3");
        assert_eq!(dag.tips.iter().collect::<Vec<_>>(), vec![&"B1"]);

        dag.remove(&"A1");
        assert!(dag.get(&"A1").is_none());
        assert!(dag.get(&"B1").is_none());
        assert!(dag.get(&"A2").is_some());
        assert_eq!(dag.tips.iter().collect::<Vec<_>>(), vec![&"A2"]);

        dag.remove(&"R");
        assert!(dag.is_empty());
        assert!(dag.tips.is_empty());
        assert!(dag.roots.is_empty());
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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");
        dag.dependency("B1", "A1");
        dag.dependency("C1", "B1");
        dag.dependency("D1", "C1");
        dag.dependency("D1", "A2");

        let a1 = dag.get(&"A1").unwrap();
        assert_eq!(dag.descendants_of(a1), vec!["B1", "C1", "D1"]);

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
    fn siblings() {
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

        dag.dependency("A1", "R");
        dag.dependency("A2", "A1");
        dag.dependency("A3", "A2");

        dag.dependency("B1", "A2");

        dag.dependency("C1", "R");
        dag.dependency("C2", "C1");
        dag.dependency("C3", "C2");

        dag.dependency("A4", "B1");
        dag.dependency("A4", "C3");
        dag.dependency("A4", "A3");

        let siblings = |key| {
            dag.siblings_of(key, &dag[&key])
                .map(|(k, _)| *k)
                .collect::<Vec<_>>()
        };
        assert_eq!(siblings("A3"), ["B1", "C1", "C2", "C3"]);
        assert!(siblings("A4").is_empty());
        assert_eq!(siblings("C1"), ["A1", "A2", "A3", "B1"]);
        assert_eq!(siblings("C2"), ["A1", "A2", "A3", "B1"]);
        assert_eq!(siblings("B1"), ["A3", "C1", "C2", "C3"]);
        assert!(siblings("R").is_empty());
    }

    /// Traversing the ancestors and descendants of every node would make
    /// pruning quadratic in the length of the history.
    #[test]
    fn prune_without_siblings_is_not_quadratic() {
        use std::cell::Cell;

        thread_local!(static COMPARISONS: Cell<usize> = const { Cell::new(0) });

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

        let mut dag = Dag::root(Key(0), ());
        for i in 1..LEN {
            dag.node(Key(i), ());
            dag.dependency(Key(i), Key(i - 1));
        }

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "A1");
        dag.dependency("A3", "A2");

        dag.dependency("B1", "R");

        dag.dependency("C1", "B1");
        dag.dependency("C1", "A3");
        dag.dependency("C2", "B1");
        dag.dependency("C2", "A3");
        dag.dependency("C3", "B1");
        dag.dependency("C3", "A3");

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

        dag.dependency("A1", "R");
        dag.dependency("A2", "R");
        dag.dependency("A3", "R");

        dag.dependency("B1", "A1");
        dag.dependency("B2", "A1");
        dag.dependency("B3", "A2");
        dag.dependency("B3", "A3");

        dag.dependency("C1", "B1");
        dag.dependency("C1", "B2");
        dag.dependency("C1", "B3");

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

        dag.dependency("888eb19", "R");
        dag.dependency("f10f66a", "R");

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
        dag.dependency(0, 1);
        dag.node(2, ());
        dag.dependency(2, 1);
        dag.dependency(2, 0);
        dag.node(3, ());

        for i in 0..4 {
            assert!(dag.contains(&i));
        }
        assert!(!dag.contains(&4));
    }
}
