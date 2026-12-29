//! `src/shared/contract.ts` has the types of the pages as TypeScript. This test compares it with the
//! types of `backend/pages` and fails without writing when they differ. With `COMSOLQ_REFRESH_CONTRACT=1`
//! the same test writes the file instead, so a renewal is always on purpose.

use comsolq_pages::{Intent, View};
use std::collections::BTreeMap;
use std::{env, fs, path::Path};
use ts_rs::{Config, TS, TypeVisitor};

/// Set to 1 to write `contract.ts` instead of only comparing it.
const REFRESH: &str = "COMSOLQ_REFRESH_CONTRACT";

const HEAD: &str = "\
// What the pages show and what can be done on them, from backend/pages. Do not change this file.
// Renew it with `COMSOLQ_REFRESH_CONTRACT=1 cargo test -p comsol-runner-windows --test contract`.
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

/// The whole text that `contract.ts` should have.
fn wanted() -> String {
    let mut types = Types { config: Config::new(), found: BTreeMap::new() };
    types.visit::<View>();
    types.visit::<Intent>();
    let declarations = types.found.into_values().collect::<Vec<_>>().join("\n");
    let body = declarations.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    format!("{HEAD}\n{body}\n")
}

/// The first line where the two texts differ, counted from 1, with both sides.
fn first_difference(there: &str, wanted: &str) -> String {
    let mut old = there.lines();
    let mut new = wanted.lines();
    for number in 1.. {
        match (old.next(), new.next()) {
            (Some(a), Some(b)) if a == b => continue,
            (None, None) => break,
            (a, b) => {
                let a = a.unwrap_or("(end of file)");
                let b = b.unwrap_or("(end of file)");
                return format!("line {number}\n  file:   {a}\n  wanted: {b}");
            }
        }
    }
    "the last line break".into()
}

#[test]
fn the_page_knows_the_types_of_the_backend() {
    let wanted = wanted();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/shared/contract.ts");
    let refresh = env::var(REFRESH).is_ok_and(|value| value == "1");
    let there = match fs::read_to_string(&file) {
        Ok(text) => Some(text.replace("\r\n", "\n")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("cannot read {}: {error}", file.display()),
    };
    if there.as_deref() == Some(wanted.as_str()) {
        return;
    }
    if refresh {
        fs::write(&file, &wanted).unwrap();
        eprintln!("contract.ts is renewed. Review its diff, then run `npm run check`.");
        return;
    }
    let renew = format!("Renew it with `{REFRESH}=1 cargo test -p comsol-runner-windows --test contract`");
    match there {
        None => panic!("contract.ts is missing. {renew}."),
        Some(there) => panic!(
            "contract.ts does not match backend/pages. Nothing was written. {renew}, review the diff and run \
             `npm run check`.\nFirst difference at {}",
            first_difference(&there, &wanted)
        ),
    }
}
