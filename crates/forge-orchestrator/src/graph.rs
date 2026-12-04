//! Modélisation d'un pipeline avec `petgraph`.
//!
//! * Arêtes `delegation` / `parallel` : dépendances de données (B reçoit la sortie de A).
//!   Elles doivent former un DAG ; les nœuds d'un même niveau s'exécutent en parallèle.
//! * Arêtes `review` : A -> R signifie « R relit la sortie de A » ; la boucle A <-> R est
//!   volontairement cyclique et bornée par `max_iterations`, donc exclue du test de cycle.

use std::collections::{HashMap, HashSet};

use forge_core::models::{EdgeKind, PipelineEdge};
use petgraph::algo::toposort;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::Direction;

use crate::error::{OrchestratorError, OrchestratorResult};

/// Évalue une condition de lien sur la sortie de l'agent amont (insensible à la casse).
/// `contains:texte`, `not_contains:texte` ; sans préfixe, équivaut à `contains:`.
pub fn condition_holds(condition: &str, output: &str) -> bool {
    let (negate, needle) = match condition.split_once(':') {
        Some(("not_contains", v)) => (true, v),
        Some(("contains", v)) => (false, v),
        _ => (false, condition),
    };
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    output.to_lowercase().contains(&needle) != negate
}

#[derive(Debug, Clone)]
pub struct ReviewLink {
    pub reviewer_id: String,
    pub max_iterations: usize,
}

#[derive(Debug)]
pub struct PipelineGraph {
    dep: DiGraph<String, ()>,
    index: HashMap<String, NodeIndex>,
    /// Ordre d'insertion, pour des niveaux déterministes.
    order: Vec<String>,
    reviews: HashMap<String, ReviewLink>,
    reviewers: HashSet<String>,
    /// Liens « validation humaine » : (amont, aval).
    approvals: HashSet<(String, String)>,
    /// Conditions des liens : (amont, aval) -> condition.
    conditions: HashMap<(String, String), String>,
}

impl PipelineGraph {
    pub fn build(agent_ids: &[String], edges: &[PipelineEdge]) -> OrchestratorResult<Self> {
        let mut g = Self {
            dep: DiGraph::new(),
            index: HashMap::new(),
            order: Vec::new(),
            reviews: HashMap::new(),
            reviewers: HashSet::new(),
            approvals: HashSet::new(),
            conditions: HashMap::new(),
        };
        for id in agent_ids {
            g.node(id);
        }
        for e in edges {
            if e.from_agent_id == e.to_agent_id {
                return Err(OrchestratorError::InvalidGraph(format!("self-edge on agent {}", e.from_agent_id)));
            }
            let (from, to) = (g.node(&e.from_agent_id), g.node(&e.to_agent_id));
            if let Some(c) = e.condition.as_deref().map(str::trim).filter(|c| !c.is_empty() && e.kind != EdgeKind::Review) {
                g.conditions.insert((e.from_agent_id.clone(), e.to_agent_id.clone()), c.to_owned());
            }
            match e.kind {
                EdgeKind::Review => {
                    let link = ReviewLink {
                        reviewer_id: e.to_agent_id.clone(),
                        max_iterations: usize::try_from(e.max_iterations).unwrap_or(1).max(1),
                    };
                    if g.reviews.insert(e.from_agent_id.clone(), link).is_some() {
                        return Err(OrchestratorError::InvalidGraph(format!(
                            "agent {} has several reviewers",
                            e.from_agent_id
                        )));
                    }
                    g.reviewers.insert(e.to_agent_id.clone());
                }
                EdgeKind::Delegation | EdgeKind::Parallel => {
                    g.dep.add_edge(from, to, ());
                }
                // Dépendance de données comme une délégation, avec pause pour validation humaine.
                EdgeKind::Approval => {
                    g.dep.add_edge(from, to, ());
                    g.approvals.insert((e.from_agent_id.clone(), e.to_agent_id.clone()));
                }
            }
        }
        toposort(&g.dep, None).map_err(|c| {
            let id = g.dep.node_weight(c.node_id()).cloned().unwrap_or_default();
            OrchestratorError::InvalidGraph(format!("dependency cycle through agent {id}"))
        })?;
        Ok(g)
    }

    fn node(&mut self, id: &str) -> NodeIndex {
        if let Some(i) = self.index.get(id) {
            return *i;
        }
        let i = self.dep.add_node(id.to_owned());
        self.index.insert(id.to_owned(), i);
        self.order.push(id.to_owned());
        i
    }

    /// Un relecteur qui n'a aucune dépendance de données n'est exécuté que dans les boucles de revue.
    fn is_standalone_reviewer(&self, id: &str) -> bool {
        self.reviewers.contains(id)
            && self.index.get(id).is_some_and(|i| {
                self.dep.neighbors_directed(*i, Direction::Incoming).next().is_none()
                    && self.dep.neighbors_directed(*i, Direction::Outgoing).next().is_none()
            })
    }

    /// Niveaux d'exécution : tous les agents d'un niveau peuvent tourner en parallèle.
    pub fn levels(&self) -> OrchestratorResult<Vec<Vec<String>>> {
        let sorted = toposort(&self.dep, None)
            .map_err(|_| OrchestratorError::InvalidGraph("dependency cycle".into()))?;
        let mut level: HashMap<NodeIndex, usize> = HashMap::new();
        for n in sorted {
            let l = self
                .dep
                .neighbors_directed(n, Direction::Incoming)
                .filter_map(|p| level.get(&p))
                .max()
                .map_or(0, |m| m + 1);
            level.insert(n, l);
        }
        let mut out: Vec<Vec<String>> = Vec::new();
        for id in &self.order {
            if self.is_standalone_reviewer(id) {
                continue;
            }
            let Some(l) = self.index.get(id).and_then(|i| level.get(i)) else { continue };
            if out.len() <= *l {
                out.resize(*l + 1, Vec::new());
            }
            out[*l].push(id.clone());
        }
        out.retain(|l| !l.is_empty());
        Ok(out)
    }

    pub fn predecessors(&self, id: &str) -> Vec<String> {
        self.index
            .get(id)
            .map(|i| {
                let mut v: Vec<_> = self.dep.neighbors_directed(*i, Direction::Incoming).collect();
                v.sort_by_key(|n| n.index());
                v.into_iter().filter_map(|n| self.dep.node_weight(n).cloned()).collect()
            })
            .unwrap_or_default()
    }

    /// Condition du lien `from -> to`, s'il en a une.
    pub fn condition(&self, from: &str, to: &str) -> Option<&str> {
        self.conditions.get(&(from.to_owned(), to.to_owned())).map(String::as_str)
    }

    /// Prédécesseurs de `id` dont la sortie doit être validée par un humain avant de lancer `id`.
    pub fn approval_preds(&self, id: &str) -> Vec<String> {
        self.predecessors(id).into_iter().filter(|p| self.approvals.contains(&(p.clone(), id.to_owned()))).collect()
    }

    /// `id` et tous les agents qui dépendent (directement ou non) de sa sortie.
    pub fn descendants(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_owned()];
        let mut stack: Vec<NodeIndex> = self.index.get(id).copied().into_iter().collect();
        while let Some(n) = stack.pop() {
            for next in self.dep.neighbors_directed(n, Direction::Outgoing) {
                if let Some(w) = self.dep.node_weight(next) {
                    if !out.contains(w) {
                        out.push(w.clone());
                        stack.push(next);
                    }
                }
            }
        }
        out
    }

    /// Agents sans successeur : leur sortie constitue le résultat du pipeline.
    pub fn is_sink(&self, id: &str) -> bool {
        self.index.get(id).is_some_and(|i| self.dep.neighbors_directed(*i, Direction::Outgoing).next().is_none())
    }

    /// Tous les agents du graphe (dans l'ordre d'insertion).
    pub fn agent_ids(&self) -> &[String] {
        &self.order
    }

    pub fn review_of(&self, author_id: &str) -> Option<&ReviewLink> {
        self.reviews.get(author_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: &str, to: &str, kind: EdgeKind) -> PipelineEdge {
        PipelineEdge {
            id: String::new(),
            pipeline_id: "p".into(),
            from_agent_id: from.into(),
            to_agent_id: to.into(),
            kind,
            max_iterations: 3,
            condition: None,
        }
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn levels_fan_out_and_join_with_review_loop() -> OrchestratorResult<()> {
        // po -> dev, po -> qa (parallèle) ; dev -> release ; qa -> release ; dev <-> reviewer (revue)
        let g = PipelineGraph::build(
            &ids(&["po", "dev", "qa", "release", "reviewer"]),
            &[
                edge("po", "dev", EdgeKind::Delegation),
                edge("po", "qa", EdgeKind::Parallel),
                edge("dev", "release", EdgeKind::Delegation),
                edge("qa", "release", EdgeKind::Delegation),
                edge("dev", "reviewer", EdgeKind::Review),
            ],
        )?;
        assert_eq!(g.levels()?, vec![ids(&["po"]), ids(&["dev", "qa"]), ids(&["release"])]);
        assert_eq!(g.predecessors("release"), ids(&["dev", "qa"]));
        assert!(g.is_sink("release") && !g.is_sink("po"));
        assert_eq!(g.review_of("dev").map(|r| r.reviewer_id.as_str()), Some("reviewer"));
        Ok(())
    }

    #[test]
    fn rejects_dependency_cycles_but_allows_review_loops() {
        let cyclic = PipelineGraph::build(
            &ids(&["a", "b"]),
            &[edge("a", "b", EdgeKind::Delegation), edge("b", "a", EdgeKind::Delegation)],
        );
        assert!(cyclic.is_err());
        let review_back_and_forth = PipelineGraph::build(
            &ids(&["a", "b"]),
            &[edge("a", "b", EdgeKind::Review), edge("b", "a", EdgeKind::Review)],
        );
        assert!(review_back_and_forth.is_ok());
    }
}
