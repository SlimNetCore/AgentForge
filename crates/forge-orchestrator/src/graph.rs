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

/// Nombre maximal d'éléments traités par un lien « pour chaque élément ».
pub const MAX_MAP_ITEMS: usize = 50;

/// Découpe une sortie en éléments : tableau JSON, ou liste Markdown (`- `, `* `, `1. `, `1) `) dont
/// les lignes de suite restent avec leur élément. Sans liste reconnaissable, la sortie est un seul élément.
pub fn split_items(output: &str) -> Vec<String> {
    let text = output.trim();
    let json = text.find('[').zip(text.rfind(']')).filter(|(a, b)| a < b).map(|(a, b)| &text[a..=b]);
    if let Some(Ok(serde_json::Value::Array(items))) = json.map(serde_json::from_str::<serde_json::Value>) {
        let parsed: Vec<String> = items
            .iter()
            .map(|v| v.as_str().map_or_else(|| serde_json::to_string_pretty(v).unwrap_or_default(), str::to_owned))
            .filter(|s| !s.trim().is_empty())
            .collect();
        if parsed.len() >= 2 {
            return parsed.into_iter().take(MAX_MAP_ITEMS).collect();
        }
    }
    let marker = |line: &str| -> Option<usize> {
        let t = line.trim_start();
        if t.starts_with("- ") || t.starts_with("* ") {
            return Some(line.len() - t.len() + 2);
        }
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        (digits > 0 && digits <= 3 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))).then_some(line.len() - t.len() + digits + 2)
    };
    let mut items: Vec<String> = Vec::new();
    for line in text.lines() {
        // Seules les puces de premier niveau ouvrent un élément.
        let top_level = !line.starts_with(' ') && !line.starts_with('\t');
        match marker(line).filter(|_| top_level) {
            Some(skip) => items.push(line[skip..].trim().to_owned()),
            None => {
                if let Some(last) = items.last_mut()
                    && !line.trim().is_empty() {
                        last.push('\n');
                        last.push_str(line.trim_end());
                    }
            }
        }
    }
    items.retain(|i| !i.trim().is_empty());
    if items.len() < 2 {
        return vec![text.to_owned()];
    }
    items.into_iter().take(MAX_MAP_ITEMS).collect()
}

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
    pub mode: LoopMode,
    /// Condition d'arrêt (boucle et dialogue) : `contains:texte` sur la réponse du partenaire.
    pub stop: Option<String>,
}

/// Façon dont un auteur et son partenaire travaillent ensemble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    /// Revue : le partenaire rend APPROVED ou REJECTED ; un refus au dernier tour fait échouer la tâche.
    Review,
    /// Boucle : le partenaire travaille sur la production de l'auteur, qui la reprend, jusqu'à la condition ; la limite de tours n'est pas une erreur.
    Loop,
    /// Dialogue : les deux agents s'écrivent à tour de rôle ; la sortie est la conversation entière.
    Dialogue,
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
    /// Liens « pour chaque élément » : (amont, aval).
    maps: HashSet<(String, String)>,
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
            maps: HashSet::new(),
        };
        for id in agent_ids {
            g.node(id);
        }
        for e in edges {
            if e.from_agent_id == e.to_agent_id {
                return Err(OrchestratorError::InvalidGraph(format!("self-edge on agent {}", e.from_agent_id)));
            }
            let (from, to) = (g.node(&e.from_agent_id), g.node(&e.to_agent_id));
            if let Some(c) = e.condition.as_deref().map(str::trim).filter(|c| !c.is_empty() && !e.kind.is_loop_like()) {
                g.conditions.insert((e.from_agent_id.clone(), e.to_agent_id.clone()), c.to_owned());
            }
            match e.kind {
                EdgeKind::Review | EdgeKind::Loop | EdgeKind::Dialogue => {
                    let link = ReviewLink {
                        reviewer_id: e.to_agent_id.clone(),
                        max_iterations: usize::try_from(e.max_iterations).unwrap_or(1).max(1),
                        mode: match e.kind {
                            EdgeKind::Loop => LoopMode::Loop,
                            EdgeKind::Dialogue => LoopMode::Dialogue,
                            _ => LoopMode::Review,
                        },
                        stop: e.condition.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned),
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
                // L'agent aval est exécuté une fois par élément de la sortie amont.
                EdgeKind::Map => {
                    g.dep.add_edge(from, to, ());
                    g.maps.insert((e.from_agent_id.clone(), e.to_agent_id.clone()));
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

    /// Prédécesseur dont la sortie est une liste à traiter élément par élément par `id`.
    pub fn map_pred(&self, id: &str) -> Option<String> {
        self.predecessors(id).into_iter().find(|p| self.maps.contains(&(p.clone(), id.to_owned())))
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
                if let Some(w) = self.dep.node_weight(next)
                    && !out.contains(w) {
                        out.push(w.clone());
                        stack.push(next);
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

#[cfg(test)]
mod item_tests {
    use super::split_items;

    #[test]
    fn splits_markdown_lists_json_arrays_and_falls_back_to_one_item() {
        assert_eq!(split_items("Voici :\n- un\n- deux\n  suite de deux\n- trois"), vec!["un", "deux\n  suite de deux", "trois"]);
        assert_eq!(split_items("1. alpha\n2) beta"), vec!["alpha", "beta"]);
        assert_eq!(split_items("Résultat : [\"a\", \"b\"]"), vec!["a", "b"]);
        assert_eq!(split_items("un seul paragraphe"), vec!["un seul paragraphe"]);
        assert_eq!(split_items("- seul élément"), vec!["- seul élément"]);
    }
}
