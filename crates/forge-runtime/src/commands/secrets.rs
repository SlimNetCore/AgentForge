//! Les secrets sont écrits depuis l'UI mais ne sont jamais relus par elle :
//! seul le backend les lit (pour appeler les LLM / connecteurs).


use crate::commands::error::CommandResult;
use crate::Runtime;

pub async fn secret_set(state: &Runtime, key: String, value: String) -> CommandResult<()> {
    Ok(state.secrets.set(&key, &value).await?)
}

pub async fn secret_exists(state: &Runtime, key: String) -> CommandResult<bool> {
    Ok(state.secrets.exists(&key).await?)
}

pub async fn secret_delete(state: &Runtime, key: String) -> CommandResult<()> {
    Ok(state.secrets.delete(&key).await?)
}
