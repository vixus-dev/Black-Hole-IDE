use super::jdtls::JdtlsToolProvider;
use super::types::{ToolId, ToolProvider, ToolSpec};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Catálogo extensível de provedores de ferramentas gerenciadas pela IDE.
#[derive(Clone, Default)]
pub struct ToolRegistry {
    providers: BTreeMap<ToolId, Arc<dyn ToolProvider>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            providers: BTreeMap::new(),
        }
    }

    /// Cria o registro padrão com os provedores embutidos da IDE (atualmente `jdtls`).
    pub fn with_defaults() -> Self {
        let mut registry = Self::new();
        registry.register(Arc::new(JdtlsToolProvider::new()));
        registry
    }

    /// Registra ou substitui um provedor de ferramenta por `ToolId`.
    pub fn register(&mut self, provider: Arc<dyn ToolProvider>) {
        self.providers.insert(provider.id().clone(), provider);
    }

    pub fn get(&self, id: &ToolId) -> Option<Arc<dyn ToolProvider>> {
        self.providers.get(id).cloned()
    }

    pub fn list_specs(&self) -> Vec<&ToolSpec> {
        self.providers.values().map(|p| p.spec()).collect()
    }
}
