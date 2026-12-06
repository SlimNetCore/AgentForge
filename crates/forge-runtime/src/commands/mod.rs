//! Commandes de l'application : le même code sert l'application de bureau et le serveur d'équipe.

pub mod access;
pub mod activity;
pub mod agents;
pub mod assistant;
pub mod backup;
pub mod cleanup;
pub mod deploy;
pub mod kb_chat;
pub mod knowledge;
pub mod lab;
pub mod library;
pub mod members;
pub mod package;
pub mod pipelines;
pub mod secrets;
pub mod settings;
pub mod skills;
pub mod system;
pub mod tasks;
pub mod users;
pub mod caller;
pub mod dispatch;
pub mod error;
mod table;

pub use caller::{Caller, Permission, Role};
pub use dispatch::{dispatch, permission_of, Sink};
