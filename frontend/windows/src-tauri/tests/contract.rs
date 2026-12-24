//! `src/shared/contract.ts` has the types of the pages as TypeScript. This test renews it.

use comsolq_pages::{Intent, View};
use std::collections::BTreeMap;
use std::{fs, path::Path};
use ts_rs::{Config, TS, TypeVisitor};

const HEAD: &str = "\
// What the pages show and what can be done on them, from backend/pages. Do not change this file:
// `cargo test -p comsol-runner-windows` writes it.
";

struct Types {
    config: Config,
    found: BTreeMap<String, String>,
}

impl TypeVisitor for Types {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        let name = T::name(&self.config);
        // Only our own types have a file of their own, numbers and lists have none.
        if T::output_path().is_none() || self.found.contains_key(&name) {
            return;
        }
        let about = T::docs().unwrap_or_default();
        self.found.insert(name, format!("{about}export {}", T::decl(&self.config)));
        T::visit_dependencies(self);
    }
}

#[test]
fn the_page_knows_the_types_of_the_backend() {
    let mut types = Types { config: Config::new(), found: BTreeMap::new() };
    types.visit::<View>();
    types.visit::<Intent>();
    let declarations = types.found.into_values().collect::<Vec<_>>().join("\n");
    let body = declarations.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    let wanted = format!("{HEAD}\n{body}\n");

    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/shared/contract.ts");
    let there = fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n");
    if there != wanted {
        fs::write(&file, wanted).unwrap();
        panic!("contract.ts was out of date and is renewed now. `npm run check` shows whether the pages fit it.");
    }
}
