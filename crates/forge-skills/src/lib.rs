//! Skills : manifestes SKILL.md, injection dans le prompt système et auto-apprentissage.

pub mod error;
pub mod export;
pub mod import;
pub mod learner;
pub mod manifest;
pub mod prompt;

pub use import::{scan_dir, ImportBundle, ImportedAgent, ImportedPipeline, ImportedSkill};
pub use export::{build_export, ExportAgent, ExportFile, ExportPipeline, ExportTarget};
pub use error::{SkillError, SkillResult};
pub use learner::SkillLearner;
pub use manifest::SkillManifest;
pub use prompt::{allowed_tools, compose_system_prompt};
