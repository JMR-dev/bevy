//! Finds the names of shader defs in the text of shaders and of Rust files.
//!
//! This reads text, not syntax trees. What that costs is written at each function.

use alloc::collections::{BTreeMap, BTreeSet};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The files that each name occurs in.
pub type Occurrences = BTreeMap<String, BTreeSet<String>>;

/// The def names of a source tree, by the side they are on.
#[derive(Default)]
pub struct DefNames {
    /// The names that a shader reads.
    pub read: Occurrences,
    /// The string literals in Rust that look like the name of a def.
    pub set: Occurrences,
}

impl DefNames {
    /// Reads every shader and every Rust file below `root`, except in the
    /// folders named in `skipped`.
    pub fn below(root: &Path, skipped: &[&str]) -> Self {
        let mut names = Self::default();
        for file in files_below(root, skipped) {
            let shown = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .display()
                .to_string();
            let (side, found) = match file.extension().and_then(|extension| extension.to_str()) {
                Some("wesl") => (&mut names.read, names_read_by_shader(&read(&file))),
                Some("rs") => (&mut names.set, def_literals_in_rust(&read(&file))),
                _ => continue,
            };
            for name in found {
                side.entry(name).or_default().insert(shown.clone());
            }
        }
        names
    }
}

fn read(file: &Path) -> String {
    fs::read_to_string(file)
        .unwrap_or_else(|error| panic!("can't read {}: {error}", file.display()))
}

/// Lists the files below `root`. The folders are a checkout's, so the walk ends.
fn files_below(root: &Path, skipped: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder)
            .unwrap_or_else(|error| panic!("can't list {}: {error}", folder.display()));
        for entry in entries {
            let path = entry.expect("a listed entry can be read").path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if skipped.contains(&name) {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// The names in the conditions of `@if` and `@elif`, and those taken from the
/// `constants` module, which Bevy fills with the defs that have a number.
pub fn names_read_by_shader(source: &str) -> BTreeSet<String> {
    let code = without_comments(source);
    let mut names = BTreeSet::new();
    for keyword in ["@if", "@elif"] {
        for (start, _) in code.match_indices(keyword) {
            let after = code[start + keyword.len()..].trim_start();
            let condition = parenthesized(after).unwrap_or("");
            names.extend(identifiers(condition).filter(|name| !is_boolean(name)));
        }
    }
    names.extend(constant_names(&code));
    names.into_iter().map(str::to_owned).collect()
}

fn is_boolean(word: &str) -> bool {
    matches!(word, "true" | "false")
}

/// The names after `constants::`, alone or as a list in braces.
fn constant_names(code: &str) -> Vec<&str> {
    const MODULE: &str = "constants::";
    let mut names = Vec::new();
    for (start, _) in code.match_indices(MODULE) {
        let is_whole_path = !code[..start].ends_with(is_path_character);
        let after = &code[start + MODULE.len()..];
        let list = after
            .strip_prefix('{')
            .and_then(|list| list.split('}').next());
        match (is_whole_path, list) {
            (false, _) => {}
            (true, Some(list)) => names.extend(identifiers(list)),
            (true, None) => names.extend(identifiers(after).next()),
        }
    }
    names
}

fn is_path_character(character: char) -> bool {
    is_identifier_character(character) || character == ':'
}

fn is_identifier_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// The words of `text` that can be identifiers. A word of digits is not one.
fn identifiers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character| !is_identifier_character(character))
        .filter(|word| word.starts_with(|first: char| !first.is_ascii_digit()))
}

/// The text between the parenthesis that `text` starts with and the one that closes it.
fn parenthesized(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('(')?;
    let mut depth = 1;
    for (index, character) in inner.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(&inner[..index]);
        }
    }
    None
}

/// Removes `//` comments and `/* */` comments, which can nest in a shader.
fn without_comments(source: &str) -> String {
    let mut code = String::with_capacity(source.len());
    let mut depth = 0_u32;
    let mut rest = source;
    while let Some(character) = rest.chars().next() {
        let comment = comment_length(rest, &mut depth);
        if comment == 0 {
            code.push(character);
        }
        rest = &rest[comment.max(character.len_utf8())..];
    }
    code
}

/// How many bytes at the start of `rest` belong to a comment. `depth` counts
/// the block comments that are open.
fn comment_length(rest: &str, depth: &mut u32) -> usize {
    if rest.starts_with("/*") {
        *depth += 1;
        return 2;
    }
    if *depth > 0 {
        let closes = rest.starts_with("*/");
        *depth -= u32::from(closes);
        return if closes { 2 } else { 1 };
    }
    if rest.starts_with("//") {
        return rest.find('\n').unwrap_or(rest.len());
    }
    0
}

/// The string literals that look like a def's name, in a file that deals with
/// shader defs at all.
///
/// Rust sets a def in too many ways to list: pushed to a list, returned from a
/// `match`, built with `format!`. So every literal in capitals counts, which
/// also takes in a few names that are no def. A name that Rust keeps in a file
/// without the words `shader_def` or `ShaderDefVal` is missed.
pub fn def_literals_in_rust(source: &str) -> BTreeSet<String> {
    if !source.contains("shader_def") && !source.contains("ShaderDefVal") {
        return BTreeSet::new();
    }
    source
        .lines()
        .flat_map(string_literals)
        .filter(|literal| is_def_shaped(literal))
        .map(str::to_owned)
        .collect()
}

/// Whether `literal` is in capitals, as def names are. `{}` may stand for a
/// part that `format!` fills in.
fn is_def_shaped(literal: &str) -> bool {
    let name = literal.replace("{}", "");
    let is_capital = |character: char| character.is_ascii_uppercase();
    name.len() > 1
        && name.starts_with(is_capital)
        && name.chars().all(|character| {
            is_capital(character) || character.is_ascii_digit() || character == '_'
        })
}

/// The string literals of one line of Rust, without those in a `//` comment.
/// A literal that goes over several lines is not seen.
fn string_literals(line: &str) -> Vec<&str> {
    let mut literals = Vec::new();
    let mut rest = line;
    while let Some(quote) = rest.find('"') {
        let (before, after) = (&rest[..quote], &rest[quote + 1..]);
        if before.contains("//") {
            break;
        }
        let is_character = before.ends_with('\'') && after.starts_with('\'');
        let end = if is_character {
            Some(0)
        } else {
            closing_quote(after)
        };
        let Some(end) = end else { break };
        if !is_character {
            literals.push(&after[..end]);
        }
        rest = &after[end + 1..];
    }
    literals
}

/// The place of the first quote in `text` that no backslash escapes.
fn closing_quote(text: &str) -> Option<usize> {
    let mut is_escaped = false;
    for (index, character) in text.char_indices() {
        if !is_escaped && character == '"' {
            return Some(index);
        }
        is_escaped = !is_escaped && character == '\\';
    }
    None
}

#[test]
fn a_shader_reads_the_names_in_its_conditions_and_from_the_constants_module() {
    let shader = "
        @if(SKINNED && !(MORPH_TARGETS || true)) fn a() {}
        @elif (VERTEX_UVS_A) fn a() {}
        @else fn a() {}
        @group(constants::MATERIAL_BIND_GROUP) @binding(0) var x: f32;
        import constants::{ONE, TWO};
        const C: u32 = other_constants::NOT_A_DEF + package::constants::NOR_THIS;
    ";
    let names = names_read_by_shader(shader);
    let expected = [
        "MATERIAL_BIND_GROUP",
        "MORPH_TARGETS",
        "ONE",
        "SKINNED",
        "TWO",
        "VERTEX_UVS_A",
    ];
    assert_eq!(names.into_iter().collect::<Vec<_>>(), expected);
}

#[test]
fn a_shader_does_not_read_what_is_in_a_comment() {
    let shader = "
        // @if(LINE)
        /* @if(BLOCK) /* @if(NESTED) */ @if(STILL_BLOCK) */
        @if(CODE) // constants::TRAILING
        fn a() {}
    ";
    let names = names_read_by_shader(shader);
    assert_eq!(names.into_iter().collect::<Vec<_>>(), ["CODE"]);
}

#[test]
fn rust_sets_the_capital_literals_of_a_file_about_shader_defs() {
    let rust = r#"
        shader_defs.push("MULTISAMPLED".into()); // "IN_A_COMMENT"
        let quote = '"'; shader_defs.push(ShaderDefVal::UInt("TAPS".into(), 4));
        defs.push(format!("EDGE_THRESH_{}", level).into());
        let other = ["lowercase", "Mixed", "X", "a \" QUOTED", "TAIL"];
    "#;
    let names = def_literals_in_rust(rust);
    let expected = ["EDGE_THRESH_{}", "MULTISAMPLED", "TAIL", "TAPS"];
    assert_eq!(names.into_iter().collect::<Vec<_>>(), expected);
}

#[test]
fn rust_sets_nothing_in_a_file_that_is_not_about_shader_defs() {
    assert!(def_literals_in_rust(r#"let name = "NOT_A_DEF";"#).is_empty());
}
