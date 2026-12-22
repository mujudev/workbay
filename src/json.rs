//! `--json` output. Every command prints one object whose first key is `schema_version`,
//! so scripts and agents can tell when a shape changes. Bump `SCHEMA_VERSION` when any
//! output renames or removes a field, or changes what one means; adding a field doesn't
//! need a bump.

use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::{Map, Value};

pub const SCHEMA_VERSION: u32 = 1;

/// Prints `value`, which must serialize to an object, with `schema_version` first.
pub fn print(value: &impl Serialize) -> Result<()> {
    let Value::Object(body) = serde_json::to_value(value)? else {
        bail!("JSON output must be an object");
    };
    let mut out = Map::new();
    out.insert("schema_version".to_owned(), Value::from(SCHEMA_VERSION));
    out.extend(body);
    println!("{}", serde_json::to_string_pretty(&Value::Object(out))?);
    Ok(())
}

/// Prints `items` as the list `key`, after `schema_version`.
pub fn print_list<T: Serialize>(key: &str, items: &[T]) -> Result<()> {
    let mut body = Map::new();
    body.insert(key.to_owned(), serde_json::to_value(items)?);
    print(&body)
}
