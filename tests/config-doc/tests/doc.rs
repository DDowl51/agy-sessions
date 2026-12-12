//! 核对 `docs/configuration.md` 与所有组件代码中的默认值完全一致。

use config_doc_test::{KNOWN_COMPONENTS, LINKED_COMPONENTS};

#[test]
fn configuration_doc_matches_component_defaults() {
    if let Err(e) = config_doc::check(
        include_str!("../../../docs/configuration.md"),
        KNOWN_COMPONENTS,
        LINKED_COMPONENTS,
    ) {
        panic!("{e}");
    }
}
