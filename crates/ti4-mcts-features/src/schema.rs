//! The schema of the features and the shards, as JSON (read by `tools/mcts/ti4mcts/schema.py`, which refuses a mismatch).

use crate::encode::{Layout, ADJ_BYTES, KIND_BUCKETS, MAX_OBJ, MAX_SYS, PTRS, SEATS};
use crate::shard::META;

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| quote(s)).collect::<Vec<_>>().join(", "))
}

/// The schema text. `names` are the column names of the five blocks (system, seat, objective, global, option), if known.
#[must_use]
pub fn json(names: Option<&[Vec<String>; 5]>, layout: Layout) -> String {
    let Layout { version: feature_version, fs, fp, fo, fg, fa, kinds } = layout;
    // Written only for a layout with the new kinds (docs/MCTS_NEWKINDS.md): the schema of an old layout stays byte for byte.
    let kinds_line = if kinds == crate::kind::BASE_KINDS { String::new() } else { format!("  \"kinds\": {kinds},\n") };
    let empty: [Vec<String>; 5] = Default::default();
    let n = names.unwrap_or(&empty);
    let meta: Vec<String> = META.iter().map(|s| (*s).to_owned()).collect();
    format!(
        "{{\n  \"feature_version\": {feature_version},\n  \"max_sys\": {MAX_SYS},\n  \"seats\": {SEATS},\n  \"max_obj\": {MAX_OBJ},\n  \"ptrs\": {PTRS},\n  \"adj_bytes\": {ADJ_BYTES},\n  \"kind_buckets\": {KIND_BUCKETS},\n  \"fs\": {fs},\n  \"fp\": {fp},\n  \"fo\": {fo},\n  \"fg\": {fg},\n  \"fa\": {fa},\n{kinds_line}  \"meta\": {},\n  \"names\": {{\n    \"sys\": {},\n    \"seat\": {},\n    \"obj\": {},\n    \"glob\": {},\n    \"opt\": {}\n  }}\n}}\n",
        list(&meta),
        list(&n[0]),
        list(&n[1]),
        list(&n[2]),
        list(&n[3]),
        list(&n[4]),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_schema_names_the_dimensions() {
        let text = super::json(None, crate::encode::Layout::of(3).unwrap());
        for key in ["feature_version", "fs", "fp", "fo", "fg", "fa", "meta", "max_sys"] {
            assert!(text.contains(&format!("\"{key}\"")), "{key}");
        }
        assert_eq!(super::quote("a\"b\\"), "\"a\\\"b\\\\\"");
    }
}
