//! Présence sur un espace d'équipe : qui est connecté, sur quelle vue, quel pipeline, quel élément ouvert, et où
//! pointe sa souris sur le canevas. Tout vit en mémoire le temps des connexions ; rien n'est enregistré.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use tokio::sync::broadcast;

/// Longueur maximale d'une valeur annoncée par un client.
const MAX_TEXT: usize = 100;

/// Message à relayer aux connexions d'un espace.
#[derive(Debug, Clone)]
pub struct Signal {
    /// Connexion d'origine, à qui le message n'est pas renvoyé ; `0` : pour tout le monde.
    pub from: u64,
    /// Réservé aux personnes qui ont ce pipeline ouvert ; `None` : pour tous.
    pub pipeline: Option<String>,
    pub message: Value,
}

#[derive(Debug, Clone, PartialEq)]
struct Peer {
    user_id: Option<String>,
    name: String,
    view: String,
    pipeline: Option<String>,
    selected: Option<String>,
}

pub struct PresenceHub {
    peers: Mutex<BTreeMap<u64, Peer>>,
    next: AtomicU64,
    tx: broadcast::Sender<Signal>,
}

impl Default for PresenceHub {
    fn default() -> Self {
        Self { peers: Mutex::default(), next: AtomicU64::new(1), tx: broadcast::channel(512).0 }
    }
}

fn clip(s: String) -> String {
    s.chars().take(MAX_TEXT).collect()
}

impl PresenceHub {
    fn with<T>(&self, f: impl FnOnce(&mut BTreeMap<u64, Peer>) -> T) -> T {
        f(&mut self.peers.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    fn tell(&self, from: u64, pipeline: Option<String>, message: Value) {
        // Personne à l'écoute n'est pas une erreur.
        let _ = self.tx.send(Signal { from, pipeline, message });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Signal> {
        self.tx.subscribe()
    }

    /// Liste des personnes connectées, telle qu'envoyée aux clients.
    pub fn peers(&self) -> Value {
        let peers: Vec<Value> = self.with(|m| m.iter().map(|(conn, p)| json!({ "conn": conn, "user_id": p.user_id, "name": p.name, "view": p.view, "pipeline": p.pipeline, "selected": p.selected })).collect());
        json!({ "t": "peers", "peers": peers })
    }

    /// Une connexion s'ouvre ; renvoie son numéro.
    pub fn join(&self, user_id: Option<String>, name: String) -> u64 {
        let conn = self.next.fetch_add(1, Ordering::Relaxed);
        self.with(|m| m.insert(conn, Peer { user_id, name: clip(name), view: String::new(), pipeline: None, selected: None }));
        self.tell(0, None, self.peers());
        conn
    }

    pub fn leave(&self, conn: u64) {
        if self.with(|m| m.remove(&conn)).is_some() {
            self.tell(0, None, self.peers());
        }
    }

    /// La personne a changé de vue, de pipeline ou d'élément ouvert.
    pub fn update(&self, conn: u64, view: String, pipeline: Option<String>, selected: Option<String>) {
        let changed = self.with(|m| {
            let Some(p) = m.get_mut(&conn) else { return false };
            let next = Peer { view: clip(view), pipeline: pipeline.map(clip), selected: selected.map(clip), ..p.clone() };
            let changed = *p != next;
            *p = next;
            changed
        });
        if changed {
            self.tell(0, None, self.peers());
        }
    }

    fn pipeline_of(&self, conn: u64) -> Option<String> {
        self.with(|m| m.get(&conn).and_then(|p| p.pipeline.clone()))
    }

    /// Pointeur sur le canevas, en coordonnées du canevas : vu des personnes sur le même pipeline.
    pub fn cursor(&self, conn: u64, x: f64, y: f64) {
        if let (Some(pipeline), true) = (self.pipeline_of(conn), x.is_finite() && y.is_finite()) {
            self.tell(conn, Some(pipeline), json!({ "t": "cursor", "conn": conn, "x": x, "y": y }));
        }
    }

    /// Agent en cours de glissement : sa position suit chez les personnes sur le même pipeline.
    pub fn drag(&self, conn: u64, agent: String, x: f64, y: f64) {
        if let (Some(pipeline), true) = (self.pipeline_of(conn), x.is_finite() && y.is_finite()) {
            self.tell(conn, Some(pipeline), json!({ "t": "drag", "conn": conn, "agent": clip(agent), "x": x, "y": y }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(hub: &PresenceHub) -> Vec<String> {
        hub.peers()["peers"].as_array().into_iter().flatten().map(|p| p["name"].as_str().unwrap_or_default().to_owned()).collect()
    }

    #[test]
    fn peers_follow_joins_updates_and_leaves() {
        let hub = PresenceHub::default();
        let mut rx = hub.subscribe();
        let sara = hub.join(Some("u1".into()), "Sara".into());
        let amine = hub.join(Some("u2".into()), "Amine".into());
        assert_eq!(names(&hub), ["Sara", "Amine"]);
        hub.update(amine, "studio".into(), Some("p1".into()), Some("agent:a1".into()));
        let amine_seen = hub.peers()["peers"][1].clone();
        assert_eq!((amine_seen["view"].as_str(), amine_seen["pipeline"].as_str(), amine_seen["selected"].as_str()), (Some("studio"), Some("p1"), Some("agent:a1")));
        // Trois changements, trois annonces à tout le monde ; redire la même chose n'annonce rien.
        hub.update(amine, "studio".into(), Some("p1".into()), Some("agent:a1".into()));
        let mut told = 0;
        while let Ok(s) = rx.try_recv() {
            assert_eq!((s.from, s.pipeline.as_deref(), s.message["t"].as_str()), (0, None, Some("peers")));
            told += 1;
        }
        assert_eq!(told, 3);
        hub.leave(sara);
        assert_eq!(names(&hub), ["Amine"]);
        assert_eq!(rx.try_recv().map(|s| s.message["peers"].as_array().map(Vec::len)).ok().flatten(), Some(1));
        // Une connexion déjà partie ne réannonce rien.
        hub.leave(sara);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_pointer_only_reaches_people_on_the_same_pipeline() -> Result<(), broadcast::error::TryRecvError> {
        let hub = PresenceHub::default();
        let sara = hub.join(None, "Sara".into());
        let mut rx = hub.subscribe();
        // Sans pipeline ouvert, le pointeur ne va nulle part.
        hub.cursor(sara, 1.0, 2.0);
        assert!(rx.try_recv().is_err());
        hub.update(sara, "studio".into(), Some("p1".into()), None);
        let _ = rx.try_recv();
        hub.cursor(sara, 10.5, -3.0);
        hub.drag(sara, "a1".into(), 4.0, 5.0);
        let cursor = rx.try_recv()?;
        assert_eq!((cursor.from, cursor.pipeline.as_deref()), (sara, Some("p1")));
        assert_eq!(cursor.message, json!({ "t": "cursor", "conn": sara, "x": 10.5, "y": -3.0 }));
        let drag = rx.try_recv()?;
        assert_eq!((drag.pipeline.as_deref(), drag.message["agent"].as_str()), (Some("p1"), Some("a1")));
        Ok(())
    }

    #[test]
    fn long_or_odd_values_are_bounded() {
        let hub = PresenceHub::default();
        let conn = hub.join(None, "N".repeat(500));
        hub.update(conn, "v".repeat(500), Some("p".repeat(500)), Some("é".repeat(500)));
        let me = hub.peers()["peers"][0].clone();
        for field in ["name", "view", "pipeline", "selected"] {
            assert_eq!(me[field].as_str().map(|s| s.chars().count()), Some(100), "{field}");
        }
        let mut rx = hub.subscribe();
        hub.cursor(conn, f64::NAN, 1.0);
        hub.drag(conn, "a".into(), 1.0, f64::INFINITY);
        assert!(rx.try_recv().is_err());
    }
}
