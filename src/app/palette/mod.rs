mod index;
mod preview;
mod render;
mod scope;
mod search;
mod symbol_vars;
mod symbols;
mod types;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use types::SearchScope;
pub(super) use types::{PaletteState, SearchScopeMode};
