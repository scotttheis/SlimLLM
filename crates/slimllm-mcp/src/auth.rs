//! Remote MCP authorization identities and named tool grants.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slimllm_core::keys::{self, KeyAuthorization};

#[derive(Clone, Debug)]
pub(crate) struct AuthorizedKey {
    pub principal: String,
    pub allowed_tools: Arc<HashSet<String>>,
}

#[derive(Clone)]
pub(crate) enum KeySource {
    File(PathBuf),
    Static(Arc<Vec<String>>),
}

#[derive(Clone)]
pub(crate) struct KeyPolicy {
    source: KeySource,
    grants: Arc<BTreeMap<String, Vec<String>>>,
    sessions: Arc<Mutex<HashMap<String, String>>>,
}

impl KeyPolicy {
    pub fn from_file(path: PathBuf, grants: BTreeMap<String, Vec<String>>) -> Self {
        Self {
            source: KeySource::File(path),
            grants: Arc::new(grants),
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn from_static(keys: Arc<Vec<String>>) -> Self {
        Self {
            source: KeySource::Static(keys),
            grants: Arc::new(BTreeMap::new()),
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn authenticate(&self, presented: &str) -> Result<Option<AuthorizedKey>, String> {
        let (fingerprint, name) = match &self.source {
            KeySource::File(path) => {
                let Some(KeyAuthorization { name, fingerprint }) =
                    keys::authenticate_key(path, presented).map_err(|error| error.to_string())?
                else {
                    return Ok(None);
                };
                (fingerprint, name)
            }
            KeySource::Static(keys) => {
                let Some(index) = keys.iter().position(|key| keys::same_key(key, presented)) else {
                    return Ok(None);
                };
                (format!("static:{index}"), None)
            }
        };
        let allowed_tools = name
            .as_ref()
            .and_then(|name| self.grants.get(name))
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect();
        // Grants follow the key's editable name, but session ownership follows the key
        // itself. Recreating a revoked key under the same name must not inherit its sessions.
        let principal = fingerprint;
        Ok(Some(AuthorizedKey {
            principal,
            allowed_tools: Arc::new(allowed_tools),
        }))
    }

    pub fn session_matches(&self, session_id: &str, principal: &str) -> bool {
        self.sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(session_id).cloned())
            .is_some_and(|bound| bound == principal)
    }

    /// Binds a newly-created session, refusing to replace an existing binding.
    pub fn bind_session(&self, session_id: String, principal: String) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        match sessions.get(&session_id) {
            Some(bound) => bound == &principal,
            None => {
                sessions.insert(session_id, principal);
                true
            }
        }
    }

    pub fn remove_session(&self, session_id: &str, principal: &str) {
        if let Ok(mut sessions) = self.sessions.lock()
            && sessions
                .get(session_id)
                .is_some_and(|bound| bound == principal)
        {
            sessions.remove(session_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use slimllm_core::keys::{create_key, revoke_key};

    use super::KeyPolicy;

    #[test]
    fn replacement_key_with_same_name_cannot_reuse_old_session() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("api_keys.txt");
        let old_key = create_key(&path, "game-pc", "2026-11-18").unwrap();
        let policy = KeyPolicy::from_file(path.clone(), Default::default());
        let old_identity = policy.authenticate(&old_key).unwrap().unwrap();
        assert!(policy.bind_session("mcp-session".into(), old_identity.principal.clone()));

        revoke_key(&path, "game-pc").unwrap();
        let replacement = create_key(&path, "game-pc", "2026-11-18").unwrap();
        let new_identity = policy.authenticate(&replacement).unwrap().unwrap();

        assert_ne!(old_identity.principal, new_identity.principal);
        assert!(!policy.session_matches("mcp-session", &new_identity.principal));
    }
}
