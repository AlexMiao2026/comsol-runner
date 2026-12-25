//! A sparse update uses field names and array indices. Wrap replacement containers in a
//! one-element array to distinguish them from edits. See shared/runner.ts for the reader.
use serde_json::{Map, Value};

pub(super) fn between(old: &Value, new: &Value) -> Option<Value> {
    let changes: Map<String, Value> = match (old, new) {
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() && a.keys().eq(b.keys()) => a
            .values()
            .zip(b)
            .filter_map(|(before, (key, after))| between(before, after).map(|change| (key.clone(), change)))
            .collect(),
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a
            .iter()
            .zip(b)
            .enumerate()
            .filter_map(|(i, (before, after))| between(before, after).map(|change| (i.to_string(), change)))
            .collect(),
        (_, Value::Object(_) | Value::Array(_)) => return Some(Value::Array(vec![new.clone()])),
        _ => return (old != new).then(|| new.clone()),
    };
    // All empty RAM columns move on every live tick. Send their two strings together
    // so a normal update fits in Tauri's direct channel instead of another fetch.
    if changes.len() == 1
        && let Some(Value::Object(reading)) = changes.get("reading")
        && reading.len() == 2
        && let (Some(Value::String(label)), Some(Value::String(about))) = (reading.get("label"), reading.get("about"))
        && let Some(suffix) = about.strip_prefix(label)
    {
        return Some(serde_json::json!([label, suffix]));
    }
    (!changes.is_empty()).then_some(Value::Object(changes))
}

#[test]
fn changes_retain_indices_and_distinguish_removal_from_replacement() {
    use serde_json::json;
    let a = json!({"rows":[{"id":"a"}, {"n":0}], "marks":[1], "note":null, "was":true});
    let b = json!({"rows":[{"id":"a"}, {"n":1}], "marks":[], "note":{"id":"n"}, "was":null});
    assert_eq!(between(&a, &a), None);
    assert_eq!(between(&a, &b), Some(json!({"rows":{"1":{"n":1}}, "marks":[[]], "note":[{"id":"n"}], "was":null})));
    assert_eq!(between(&json!({"a":1}), &json!({"b":1})), Some(json!([{"b":1}])));
}

#[test]
fn time_only_columns_keep_the_exact_tooltip_and_do_not_mask_new_readings() {
    use serde_json::json;
    let bar = |label: &str, height: f64| json!({"height": height, "reading": {"label": label, "about": format!("{label} · No data")}});
    let old = bar("10:00", 0.);
    assert_eq!(between(&old, &bar("10:02", 0.)), Some(json!(["10:02", " · No data"])));
    assert!(between(&old, &bar("10:02", 0.5)).unwrap().is_object());
}
