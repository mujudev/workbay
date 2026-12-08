//! Three-way JSON merge for `wb upgrade`: apply the template's changes (base to new) to
//! the workspace's copy (current) without losing the workspace's own changes.
//!
//! - A value the template didn't change keeps the workspace's version.
//! - A value only the template changed takes the template's version.
//! - Objects merge key by key.
//! - Arrays of plain values (like permission lists) merge as sets: the template's
//!   additions and removals apply, and entries the workspace added stay.
//! - Anything else both sides changed is a conflict: the workspace's version stays,
//!   and the conflict is reported by JSON pointer.

use serde_json::{Map, Value};

/// The merged document and the JSON pointers of values both sides changed.
#[derive(Debug)]
pub struct Merged {
    pub value: Value,
    pub conflicts: Vec<String>,
}

/// Merges the template's change from `base` to `new` into `current`.
pub fn three_way(current: &Value, base: &Value, new: &Value) -> Merged {
    let mut conflicts = Vec::new();
    let value =
        merge(Some(current), Some(base), Some(new), "", &mut conflicts).unwrap_or(Value::Null);
    Merged { value, conflicts }
}

fn merge(
    current: Option<&Value>,
    base: Option<&Value>,
    new: Option<&Value>,
    pointer: &str,
    conflicts: &mut Vec<String>,
) -> Option<Value> {
    if base == new || current == new {
        return current.cloned();
    }
    if current == base {
        return new.cloned();
    }
    match (current, base, new) {
        (Some(Value::Object(cur)), base, Some(Value::Object(new)))
            if base.is_none_or(Value::is_object) =>
        {
            let empty = Map::new();
            let base = base.and_then(Value::as_object).unwrap_or(&empty);
            Some(Value::Object(merge_objects(
                cur, base, new, pointer, conflicts,
            )))
        }
        (Some(Value::Array(cur)), base, Some(Value::Array(new)))
            if is_plain_list(cur)
                && is_plain_list(new)
                && base.is_none_or(|b| b.as_array().is_some_and(|b| is_plain_list(b))) =>
        {
            let base = base
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            Some(Value::Array(merge_sets(cur, base, new)))
        }
        _ => {
            conflicts.push(if pointer.is_empty() {
                "/".to_owned()
            } else {
                pointer.to_owned()
            });
            current.cloned()
        }
    }
}

fn merge_objects(
    current: &Map<String, Value>,
    base: &Map<String, Value>,
    new: &Map<String, Value>,
    pointer: &str,
    conflicts: &mut Vec<String>,
) -> Map<String, Value> {
    // The workspace's key order first, then keys the template added.
    let mut keys: Vec<&String> = current.keys().collect();
    keys.extend(new.keys().filter(|key| !current.contains_key(*key)));
    let mut out = Map::new();
    for key in keys {
        let child = format!("{pointer}/{}", escape(key));
        if let Some(value) = merge(
            current.get(key),
            base.get(key),
            new.get(key),
            &child,
            conflicts,
        ) {
            out.insert(key.clone(), value);
        }
    }
    out
}

fn merge_sets(current: &[Value], base: &[Value], new: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for item in current {
        let removed_by_template = base.contains(item) && !new.contains(item);
        if !removed_by_template {
            out.push(item.clone());
        }
    }
    for item in new {
        let added_by_template = !base.contains(item);
        if added_by_template && !out.contains(item) {
            out.push(item.clone());
        }
    }
    out
}

fn is_plain_list(items: &[Value]) -> bool {
    items
        .iter()
        .all(|item| !item.is_object() && !item.is_array())
}

/// Escapes a key for use in a JSON pointer (RFC 6901).
fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn permission_lists_merge_as_sets() {
        let base = json!({"permissions": {"allow": ["a", "b", "c"]}});
        let new = json!({"permissions": {"allow": ["a", "c", "d"]}});
        let current = json!({"permissions": {"allow": ["a", "b", "c", "mine"]}});
        let merged = three_way(&current, &base, &new);
        assert_eq!(
            merged.value,
            json!({"permissions": {"allow": ["a", "c", "mine", "d"]}})
        );
        assert_eq!(merged.conflicts, Vec::<String>::new());
    }

    #[test]
    fn untouched_keys_take_the_template_value_and_edited_ones_stay() {
        let base = json!({"env": {"A": "1"}, "model": "x", "hooks": {"h": [1]}});
        let new = json!({"env": {"A": "2"}, "model": "y", "hooks": {"h": [1]}});
        let current =
            json!({"env": {"A": "1"}, "model": "mine", "hooks": {"h": [1], "mine": true}});
        let merged = three_way(&current, &base, &new);
        assert_eq!(merged.value["env"], json!({"A": "2"}));
        assert_eq!(merged.value["model"], json!("mine"));
        assert_eq!(merged.value["hooks"], json!({"h": [1], "mine": true}));
        assert_eq!(merged.conflicts, vec!["/model"]);
    }

    #[test]
    fn template_additions_and_removals_of_keys_apply() {
        let base = json!({"old": 1, "keep": 2});
        let new = json!({"keep": 2, "added": 3});
        let current = json!({"old": 1, "keep": 2, "mine": 4});
        let merged = three_way(&current, &base, &new);
        assert_eq!(merged.value, json!({"keep": 2, "mine": 4, "added": 3}));
        assert_eq!(merged.conflicts, Vec::<String>::new());
    }

    #[test]
    fn arrays_of_objects_conflict_when_both_sides_change() {
        let base = json!({"hooks": [{"a": 1}]});
        let new = json!({"hooks": [{"a": 2}]});
        let current = json!({"hooks": [{"a": 1}, {"b": 1}]});
        let merged = three_way(&current, &base, &new);
        assert_eq!(merged.value, current);
        assert_eq!(merged.conflicts, vec!["/hooks"]);
    }

    #[test]
    fn missing_base_treats_everything_as_template_additions() {
        let new = json!({"permissions": {"allow": ["a"]}, "x": 1});
        let current = json!({"permissions": {"allow": ["mine"]}});
        let merged = three_way(&current, &json!({}), &new);
        assert_eq!(
            merged.value,
            json!({"permissions": {"allow": ["mine", "a"]}, "x": 1})
        );
    }

    #[test]
    fn pointers_escape_special_characters() {
        let merged = three_way(&json!({"a/b": 1}), &json!({"a/b": 0}), &json!({"a/b": 2}));
        assert_eq!(merged.conflicts, vec!["/a~1b"]);
    }
}
