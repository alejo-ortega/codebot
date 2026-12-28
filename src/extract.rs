use crate::languages::{self, Language};
use crate::lexical::evidence_lexical_tokens;
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use tree_sitter::{Node, Parser};

#[derive(Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: &'static str,
    pub parent: Option<String>,
    pub start: usize,
    pub end: usize,
    pub terms: String,
}

fn child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).find(|n| n.kind() == kind)
}

fn text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    src.get(node.byte_range()).unwrap_or_default().trim()
}

fn comment_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("//")
        || line.starts_with("/*")
        || line.starts_with('*')
        || line.starts_with('#')
        || line.starts_with("--")
        || line.starts_with(";;")
        || line.starts_with("<!--")
}

fn rust_join(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        segment.to_owned()
    } else if segment.is_empty() {
        prefix.to_owned()
    } else {
        format!("{prefix}::{segment}")
    }
}

fn rust_compact_path(node: Node<'_>, src: &str) -> String {
    text(node, src).split_whitespace().collect()
}

fn rust_import_path(prefix: &str, path: String, leaf_allowed: bool, out: &mut Vec<String>) {
    let full = rust_join(prefix, &path);
    if full.is_empty() || full == "self" {
        return;
    }
    if leaf_allowed
        && let Some((module, leaf)) = full.rsplit_once("::")
        && !matches!(leaf, "self" | "super" | "crate")
    {
        if !module.is_empty() {
            out.push(module.to_owned());
        }
        out.push(format!("{module}#{leaf}"));
        return;
    }
    out.push(full);
}

// Expand Rust's nested use syntax into deterministic module rows plus explicit
// `module#leaf` rows. The leaf encoding is deliberately language-neutral in
// the stored import column: TypeScript named imports use the same form, and the
// ask resolver can therefore distinguish `use crate::a::Type` from a mere
// module dependency without a compiler or a schema migration.
fn collect_rust_use(node: Node<'_>, src: &str, prefix: &str, in_list: bool, out: &mut Vec<String>) {
    match node.kind() {
        "use_as_clause" => {
            if let Some(path) = node.child_by_field_name("path") {
                collect_rust_use(path, src, prefix, in_list, out);
            }
        }
        "scoped_use_list" => {
            let base = node
                .child_by_field_name("path")
                .map(|path| rust_compact_path(path, src))
                .unwrap_or_default();
            let base = rust_join(prefix, &base);
            if !base.is_empty() && base != "self" {
                out.push(base.clone());
            }
            if let Some(list) = node.child_by_field_name("list") {
                let mut cursor = list.walk();
                for child in list.named_children(&mut cursor) {
                    collect_rust_use(child, src, &base, true, out);
                }
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                collect_rust_use(child, src, prefix, true, out);
            }
        }
        "use_wildcard" => {
            let raw = rust_compact_path(node, src);
            let raw = raw
                .strip_suffix("::*")
                .or_else(|| raw.strip_suffix('*'))
                .unwrap_or(&raw);
            let full = rust_join(prefix, raw);
            if !full.is_empty() {
                out.push(full);
            }
        }
        "scoped_identifier" | "identifier" | "crate" | "self" | "super" => {
            let raw = rust_compact_path(node, src);
            if node.kind() == "self" && !prefix.is_empty() {
                out.push(prefix.to_owned());
            } else {
                rust_import_path(
                    prefix,
                    raw,
                    in_list || node.kind() == "scoped_identifier",
                    out,
                );
            }
        }
        _ => (),
    }
}

fn typescript_import_leaves(node: Node<'_>, src: &str, module: &str, out: &mut Vec<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "import_clause" | "named_imports" | "export_clause" => {
                typescript_import_leaves(child, src, module, out);
            }
            "import_specifier" | "export_specifier" => {
                if let Some(name) = child.child_by_field_name("name") {
                    let name = text(name, src).trim_matches(['\'', '"']);
                    if !name.is_empty() && name != "*" {
                        out.push(format!("{module}#{name}"));
                    }
                }
            }
            _ => (),
        }
    }
}

fn ordered_evidence_tokens(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    evidence_lexical_tokens(text)
        .into_iter()
        .filter(|token| seen.insert(token.clone()))
        .collect()
}

fn add_ordered_tokens(
    weighted: &mut HashMap<String, f64>,
    tokens: &[String],
    weight: f64,
    limit: usize,
) {
    let mut added = 0;
    for token in tokens {
        if let Some(old) = weighted.get_mut(token) {
            *old = (*old).max(weight);
            continue;
        }
        if added == limit {
            break;
        }
        weighted.insert(token.clone(), weight);
        added += 1;
    }
}

fn add_round_robin_tokens(
    weighted: &mut HashMap<String, f64>,
    chunks: &[Vec<String>],
    weight: f64,
    limit: usize,
) {
    let mut positions = vec![0; chunks.len()];
    let mut added = 0;
    while added < limit {
        let mut progressed = false;
        for (index, chunk) in chunks.iter().enumerate() {
            while positions[index] < chunk.len() && weighted.contains_key(&chunk[positions[index]])
            {
                positions[index] += 1;
            }
            if positions[index] == chunk.len() {
                continue;
            }
            weighted.insert(chunk[positions[index]].clone(), weight);
            positions[index] += 1;
            added += 1;
            progressed = true;
            if added == limit {
                break;
            }
        }
        if !progressed {
            break;
        }
    }
}

fn evidence_terms(node: Node, src: &str, kind: &str) -> String {
    let mut comment_lines = Vec::new();
    // A tree-sitter node starts at its first non-whitespace byte. Scan from
    // the beginning of that line so indentation is not mistaken for a blank
    // line separating the declaration from its documentation.
    let before = &src[..node.start_byte()];
    let line_start = before.rfind('\n').map(|index| index + 1).unwrap_or(0);
    for line in before[..line_start].lines().rev() {
        if line.trim().is_empty() || !comment_line(line) {
            break;
        }
        comment_lines.push(line);
    }
    comment_lines.reverse();
    let comments = comment_lines.join("\n");

    let start = node.start_byte();
    // The first few hundred bytes usually contain the signature and the most
    // important setup. Callable behavior can be split across a much larger
    // body, though, so sample bounded windows deeper into the implementation
    // instead of pretending the first 900 bytes describe the whole definition.
    // The fixed quotas below keep the index memory bounded at the same maximum
    // of 48 postings per definition while reserving space for those later
    // behavioral terms.
    let scan_limit = match kind {
        "function" | "method" | "macro" | "mixin" => 4096,
        "class" | "struct" | "trait" | "interface" | "enum" | "impl" | "module" | "component"
        | "contract" => 2048,
        _ => 1200,
    };
    let mut end = (start + scan_limit).min(node.end_byte());
    while end > start && !src.is_char_boundary(end) {
        end -= 1;
    }
    let mut lead_end = (start + 320).min(end);
    while lead_end > start && !src.is_char_boundary(lead_end) {
        lead_end -= 1;
    }
    let mut shallow_end = (start + 1200).min(end);
    while shallow_end > lead_end && !src.is_char_boundary(shallow_end) {
        shallow_end -= 1;
    }
    let leading = &src[start..lead_end];
    let shallow = &src[lead_end..shallow_end];
    let deep = &src[shallow_end..end];

    let scanned = &src[start..end];
    let inline_comment_chunks: Vec<Vec<String>> = scanned
        .lines()
        .filter(|line| comment_line(line))
        .map(ordered_evidence_tokens)
        .filter(|tokens| !tokens.is_empty())
        .collect();
    let comment_tokens = ordered_evidence_tokens(&comments);
    let leading_tokens = ordered_evidence_tokens(leading);
    let shallow_tokens = ordered_evidence_tokens(shallow);
    let mut deep_chunks = Vec::new();
    if !deep.is_empty() {
        let chunk_count = (deep.len() / 1024 + 1).clamp(1, 4);
        let mut chunk_start = 0;
        for index in 1..=chunk_count {
            let mut chunk_end = if index == chunk_count {
                deep.len()
            } else {
                deep.len() * index / chunk_count
            };
            while chunk_end > chunk_start && !deep.is_char_boundary(chunk_end) {
                chunk_end -= 1;
            }
            if chunk_end > chunk_start {
                deep_chunks.push(ordered_evidence_tokens(&deep[chunk_start..chunk_end]));
            }
            chunk_start = chunk_end;
        }
    }

    let mut weighted: HashMap<String, f64> = HashMap::new();
    // Reserve representation for each evidence layer first. Unused capacity is
    // then filled in priority order so small definitions still retain the same
    // maximum lexical detail they had before.
    add_ordered_tokens(&mut weighted, &comment_tokens, 2.0, 10);
    add_ordered_tokens(&mut weighted, &leading_tokens, 1.2, 14);
    add_round_robin_tokens(&mut weighted, &inline_comment_chunks, 1.4, 14);
    add_ordered_tokens(&mut weighted, &shallow_tokens, 0.6, 4);
    let deep_quota = 6usize;
    add_round_robin_tokens(&mut weighted, &deep_chunks, 0.45, deep_quota);
    if weighted.len() < 48 {
        let remaining = 48 - weighted.len();
        add_round_robin_tokens(&mut weighted, &deep_chunks, 0.45, remaining);
    }
    if weighted.len() < 48 {
        let remaining = 48 - weighted.len();
        add_round_robin_tokens(&mut weighted, &inline_comment_chunks, 1.4, remaining);
    }
    for (tokens, weight) in [
        (&comment_tokens, 2.0),
        (&leading_tokens, 1.2),
        (&shallow_tokens, 0.6),
    ] {
        if weighted.len() >= 48 {
            break;
        }
        let remaining = 48 - weighted.len();
        add_ordered_tokens(&mut weighted, tokens, weight, remaining);
    }

    let mut terms: Vec<(String, f64)> = weighted.into_iter().collect();
    terms.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    terms.truncate(48);
    let encoded: Vec<String> = terms
        .into_iter()
        .map(|(token, weight)| format!("{token}:{weight}"))
        .collect();
    encoded.join(" ")
}

fn declarator(mut node: Node) -> Option<Node> {
    node = node.child_by_field_name("declarator")?;
    while let Some(next) = node.child_by_field_name("declarator") {
        node = next
    }
    Some(node)
}

fn is_vue_property(node: Node, src: &str) -> bool {
    let Some(container) = node.parent().and_then(|n| n.parent()) else {
        return false;
    };
    if container.kind() == "pair" {
        return container
            .child_by_field_name("key")
            .is_some_and(|key| text(key, src) == "props");
    }
    container
        .parent()
        .and_then(|n| n.child_by_field_name("function"))
        .is_some_and(|f| text(f, src) == "defineProps")
}

fn inside_function(mut node: Node) -> bool {
    while let Some(parent) = node.parent() {
        if matches!(
            parent.kind(),
            "function"
                | "function_declaration"
                | "function_definition"
                | "function_expression"
                | "generator_function"
                | "generator_function_declaration"
                | "arrow_function"
                | "method"
                | "method_definition"
                | "method_declaration"
                | "constructor_declaration"
        ) {
            return true;
        }
        node = parent;
    }
    false
}

// Return only declarations. Identifier uses and anonymous expressions are intentionally absent.
fn definition<'a>(
    id: &str,
    n: Node,
    src: &'a str,
    owner: Option<&str>,
) -> Option<(&'static str, &'a str)> {
    let k = n.kind();
    let field = |key: &str| n.child_by_field_name(key);
    let name = || field("name");
    let first = || n.named_child(0);
    let direct = |kind| child(n, kind);
    let label = |node| text(node, src);
    let method = if matches!(
        owner,
        Some("class" | "struct" | "trait" | "interface" | "contract" | "enum" | "impl" | "object")
    ) {
        "method"
    } else {
        "function"
    };
    let (kind, node) = match (id, k) {
        ("r", "function" | "function_definition") => return None,
        ("dart", "function_signature") if matches!(owner, Some("method" | "function")) => {
            return None;
        }
        ("javascript" | "typescript" | "tsx", "call_expression")
            if label(field("function")?) == "customElements.define" =>
        {
            let element = field("arguments")?.named_child(0)?;
            if element.kind() != "string" {
                return None;
            }
            ("component", element)
        }
        ("javascript" | "typescript" | "tsx", "pair" | "property_signature")
            if is_vue_property(n, src) =>
        {
            ("property", field("key").or_else(name)?)
        }
        ("javascript" | "typescript" | "tsx", "variable_declarator")
            if n.parent()?.parent()?.kind() == "export_statement"
                && n.parent()?.child(0)?.kind() == "let" =>
        {
            ("variable", name()?)
        }
        ("rust", "impl_item") => ("impl", field("type")?),
        ("rust", "mod_item") => ("module", name()?),
        ("rust", "const_item" | "static_item") => ("constant", name()?),
        ("rust", "macro_definition") => ("macro", name()?),
        ("javascript" | "typescript" | "tsx", "variable_declarator") => {
            let value = field("value")?;
            let kind = match value.kind() {
                "arrow_function" | "function_expression" | "generator_function" => "function",
                "class" => "class",
                // Local constants are implementation details, but local
                // callables and classes are navigable definitions.
                _ if inside_function(n) => return None,
                _ if owner.is_none() && n.parent()?.child(0)?.kind() == "const" => "constant",
                _ => return None,
            };
            let node = name()?;
            if node.kind() != "identifier" {
                return None;
            }
            (kind, node)
        }
        ("javascript" | "typescript" | "tsx", "function_signature") => (
            if method == "method" {
                "method_signature"
            } else {
                "function_signature"
            },
            name()?,
        ),
        ("javascript" | "typescript" | "tsx", "public_field_definition" | "field_definition")
            if matches!(
                field("value")?.kind(),
                "arrow_function" | "function_expression"
            ) =>
        {
            ("method", name().or_else(|| field("property"))?)
        }
        ("go", "type_spec") => (
            match field("type")?.kind() {
                "struct_type" => "struct",
                "interface_type" => "interface",
                _ => "type_alias",
            },
            name()?,
        ),
        ("c" | "cpp" | "objc", "function_definition") => (method, declarator(n)?),
        ("c" | "cpp" | "objc", "declaration" | "field_declaration")
            if direct("function_declarator").is_some() =>
        {
            (method, declarator(n)?)
        }
        ("c" | "cpp" | "objc", "type_definition") => ("type_alias", declarator(n)?),
        (_, "preproc_def" | "preproc_function_def") => ("macro", name()?),
        ("swift", "class_declaration") => (
            match field("declaration_kind")
                .map(label)
                .or_else(|| n.child(0).map(label))
            {
                Some("struct") => "struct",
                Some("enum") => "enum",
                Some("extension") => "impl",
                _ => "class",
            },
            name()?,
        ),
        ("dart", "method_declaration" | "function_declaration") => {
            let sig = field("signature")?;
            (
                method,
                sig.child_by_field_name("name")
                    .or_else(|| child(sig, "function_signature")?.child_by_field_name("name"))?,
            )
        }
        ("zig", "variable_declaration") if owner != Some("function") && owner != Some("method") => {
            let kind = if direct("struct_declaration").is_some() {
                "struct"
            } else if direct("enum_declaration").is_some() {
                "enum"
            } else if direct("union_declaration").is_some() {
                "union"
            } else {
                "constant"
            };
            (kind, direct("identifier")?)
        }
        ("elixir", "call") => {
            let a = direct("arguments")?.named_child(0)?;
            match label(field("target")?) {
                "defmodule" | "defprotocol" => ("module", a),
                "def" | "defp" | "defmacro" | "defmacrop" => {
                    let a = if a.kind() == "binary_operator" {
                        a.named_child(0)?
                    } else {
                        a
                    };
                    ("function", a.child_by_field_name("target").unwrap_or(a))
                }
                _ => return None,
            }
        }
        ("haskell", "header") => ("module", field("module")?),
        ("haskell", "data_type" | "newtype") => ("type", name()?),
        ("ocaml" | "ocaml-interface", "module_binding") => ("module", direct("module_name")?),
        ("ocaml", "let_binding")
            if direct("parameter").is_some() || owner.is_none() || owner == Some("module") =>
        {
            (
                if direct("parameter").is_some() {
                    "function"
                } else {
                    "constant"
                },
                field("pattern")?,
            )
        }
        ("ocaml-interface", "value_specification") => ("function", direct("value_name")?),
        ("erlang", "module_attribute") => ("module", name()?),
        ("erlang", "fun_decl") => ("function", field("clause")?.child_by_field_name("name")?),
        ("julia", "struct_definition") => ("struct", direct("type_head")?.named_child(0)?),
        ("julia", "function_definition") => (
            "function",
            direct("signature")?.named_child(0)?.named_child(0)?,
        ),
        ("julia", "assignment") if first()?.kind() == "call_expression" => {
            ("function", first()?.named_child(0)?)
        }
        ("r", "binary_operator") if field("rhs")?.kind() == "function_definition" => {
            ("function", field("lhs")?)
        }
        ("objc", "class_interface" | "class_implementation") => ("class", direct("identifier")?),
        ("objc", "method_definition" | "method_declaration") => ("method", direct("identifier")?),
        ("powershell", "function_statement") => ("function", direct("function_name")?),
        ("solidity", "contract_declaration" | "library_declaration") => ("contract", name()?),
        ("clojure", "list_lit") => {
            let kind = match label(first()?) {
                "defn" | "defn-" => "function",
                "defmacro" => "macro",
                "def" => "constant",
                "ns" => "namespace",
                "defrecord" => "struct",
                _ => return None,
            };
            (kind, n.named_child(1)?)
        }
        ("fsharp", "function_or_value_defn") => (
            "function",
            direct("function_declaration_left")?.named_child(0)?,
        ),
        ("perl", "package_statement") => ("module", direct("package_name")?),
        ("gleam", "type_definition") => ("type", direct("type_name")?),
        ("css" | "scss", "rule_set") => ("selector", direct("selectors")?),
        ("css" | "scss", "declaration")
            if label(first()?).starts_with('$') || label(first()?).starts_with("--") =>
        {
            ("variable", first()?)
        }
        ("scss", "mixin_statement") => ("mixin", name()?),
        ("scss", "function_statement") => ("function", name()?),
        ("css" | "scss", "keyframes_statement") => ("keyframes", direct("keyframes_name")?),
        ("graphql", "operation_definition") => (
            match label(first()?) {
                "mutation" => "mutation",
                "subscription" => "subscription",
                _ => "query",
            },
            direct("name")?,
        ),
        ("graphql", "fragment_definition") => ("fragment", direct("fragment_name")?),
        ("graphql", kind) if kind.ends_with("_type_definition") => ("type", direct("name")?),
        (
            "sql",
            "create_table"
            | "create_view"
            | "create_function"
            | "create_procedure"
            | "create_materialized_view",
        ) => (
            match k {
                "create_table" => "table",
                "create_function" => "function",
                "create_procedure" => "procedure",
                _ => "view",
            },
            direct("object_reference")?,
        ),
        ("prisma", "model_declaration" | "enum_declaration" | "type_declaration") => (
            match k {
                "model_declaration" => "model",
                "enum_declaration" => "enum",
                _ => "type",
            },
            direct("identifier")?,
        ),
        ("protobuf", "message" | "enum" | "service" | "rpc") => (
            match k {
                "message" => "message",
                "enum" => "enum",
                "service" => "service",
                _ => "method",
            },
            first()?,
        ),
        ("hcl", "block") => {
            let kind = match label(first()?) {
                "resource" => "resource",
                "module" => "module",
                "variable" => "variable",
                "output" => "output",
                "data" => "data",
                "provider" => "provider",
                _ => return None,
            };
            (kind, child(n, "block_start")?.prev_named_sibling()?)
        }
        ("dockerfile", "from_instruction") => ("stage", field("as")?),
        ("dockerfile", "arg_pair") => ("variable", name()?),
        ("make", "rule") => ("target", direct("targets")?),
        ("yaml", "block_mapping_pair" | "flow_pair") if owner.is_none() => ("key", field("key")?),
        ("json", "pair") if n.parent()?.parent()?.kind() == "document" => ("key", field("key")?),
        ("toml", "table" | "table_array_element") => ("table", first()?),
        ("toml", "pair") if owner.is_none() => ("key", first()?),
        ("nix", "binding") if owner.is_none() => (
            if field("expression")?.kind() == "function_expression" {
                "function"
            } else {
                "key"
            },
            field("attrpath")?,
        ),
        ("cmake", "function_def" | "macro_def") => (
            if k == "function_def" {
                "function"
            } else {
                "macro"
            },
            child(first()?, "argument_list")?.named_child(0)?,
        ),
        ("markdown" | "mdx", "atx_heading" | "setext_heading") => (
            "heading",
            field("heading_content").or_else(|| direct("paragraph"))?,
        ),
        (
            _,
            "function_item"
            | "function_signature_item"
            | "function_declaration"
            | "function_definition"
            | "function"
            | "generator_function_declaration"
            | "function_signature",
        ) => (method, name()?),
        (
            _,
            "method_definition" | "method_declaration" | "method_signature" | "method"
            | "singleton_method" | "method_elem",
        ) => ("method", name()?),
        (_, "constructor_declaration") => ("constructor", name()?),
        (_, "property_declaration") => ("property", name()?),
        (
            _,
            "class" | "class_declaration" | "class_definition" | "class_specifier"
            | "record_declaration",
        ) => ("class", name()?),
        (_, "struct_item" | "struct_specifier" | "struct_declaration" | "struct_definition") => {
            ("struct", name()?)
        }
        (_, "union_item" | "union_specifier") => ("union", name()?),
        (_, "interface_declaration" | "protocol_declaration") => ("interface", name()?),
        (_, "trait_item" | "trait_declaration" | "trait_definition") => ("trait", name()?),
        (_, "enum_item" | "enum_specifier" | "enum_declaration" | "enum_definition") => {
            ("enum", name()?)
        }
        (_, "type_item" | "type_alias_declaration" | "type_alias" | "alias_declaration") => {
            ("type_alias", name()?)
        }
        (
            _,
            "namespace_definition"
            | "namespace_declaration"
            | "internal_module"
            | "file_scoped_namespace_declaration",
        ) => ("namespace", name()?),
        (_, "module" | "named_module" | "module_definition") => ("module", name()?),
        (_, "object_definition" | "object_declaration") => ("object", name()?),
        _ => return None,
    };
    let name = label(node).trim_matches(['\'', '"']);
    (!name.is_empty() && name.len() <= 512 && !name.contains('\n')).then_some((kind, name))
}

#[derive(Default)]
pub struct Parsers {
    languages: HashMap<&'static str, Parser>,
    pub imports: Vec<String>,
}

impl Parsers {
    pub fn extract(&mut self, lang: &'static Language, source: &str) -> Result<Vec<Symbol>> {
        self.imports.clear();
        let mut out = Vec::new();
        let mut body = source;
        let mut offset = 0;
        if lang.id == "astro" && source.lines().next() == Some("---") {
            let mut lines = source.split_inclusive('\n');
            let start = lines.next().unwrap().len();
            let mut pos = start;
            for line in lines {
                if line.trim() == "---" {
                    self.walk(
                        languages::get("typescript").unwrap(),
                        &source[start..pos],
                        1,
                        &mut out,
                    )?;
                    pos += line.len();
                    offset = source[..pos].lines().count();
                    body = &source[pos..];
                    break;
                }
                pos += line.len();
            }
        }
        self.walk(lang, body, offset, &mut out)?;
        let implementations: Vec<(Option<String>, String, usize)> = out
            .iter()
            .filter(|symbol| matches!(symbol.kind, "function" | "method"))
            .map(|symbol| (symbol.parent.clone(), symbol.name.clone(), symbol.start))
            .collect();
        out.retain(|symbol| {
            if !matches!(symbol.kind, "function_signature" | "method_signature") {
                return true;
            }
            !implementations.iter().any(|(parent, name, start)| {
                *parent == symbol.parent
                    && *name == symbol.name
                    && *start >= symbol.end
                    && start.saturating_sub(symbol.end) <= 12
            })
        });
        for symbol in &mut out {
            symbol.kind = match symbol.kind {
                "function_signature" => "function",
                "method_signature" => "method",
                kind => kind,
            };
        }
        Ok(out)
    }

    fn walk(
        &mut self,
        lang: &'static Language,
        src: &str,
        offset: usize,
        out: &mut Vec<Symbol>,
    ) -> Result<()> {
        if !self.languages.contains_key(lang.id) {
            let mut parser = Parser::default();
            parser.set_language(&lang.grammar.into())?;
            self.languages.insert(lang.id, parser);
        }
        let parser = self.languages.get_mut(lang.id).unwrap();
        let tree = parser.parse(src, None).context("Parse cancelled")?;
        let mut cursor = tree.walk();
        let mut scopes: Vec<(usize, &str, String)> = Vec::new();
        'walk: loop {
            let n = cursor.node();
            if matches!(lang.id, "typescript" | "tsx" | "javascript")
                && matches!(n.kind(), "import_statement" | "export_statement")
                && let Some(source) = n.child_by_field_name("source")
            {
                let module = text(source, src).trim_matches(['\'', '"']).to_owned();
                if !module.is_empty() {
                    typescript_import_leaves(n, src, &module, &mut self.imports);
                    self.imports.push(module);
                }
            }
            if lang.id == "rust"
                && n.kind() == "use_declaration"
                && let Some(argument) = n.child_by_field_name("argument")
            {
                collect_rust_use(argument, src, "", false, &mut self.imports);
            }
            if lang.id == "python" {
                match n.kind() {
                    "import_statement" => {
                        let mut import_cursor = n.walk();
                        for imported in n.children_by_field_name("name", &mut import_cursor) {
                            let module = if imported.kind() == "aliased_import" {
                                imported.child_by_field_name("name")
                            } else {
                                Some(imported)
                            };
                            if let Some(module) = module {
                                let module = text(module, src);
                                if !module.is_empty() {
                                    self.imports.push(module.to_owned());
                                }
                            }
                        }
                    }
                    "import_from_statement" => {
                        if let Some(module_node) = n.child_by_field_name("module_name") {
                            let module = text(module_node, src);
                            if !module.is_empty() {
                                self.imports.push(module.to_owned());
                                let mut import_cursor = n.walk();
                                for imported in n.children_by_field_name("name", &mut import_cursor)
                                {
                                    let imported = if imported.kind() == "aliased_import" {
                                        imported.child_by_field_name("name")
                                    } else {
                                        Some(imported)
                                    };
                                    if let Some(imported) = imported {
                                        let name = text(imported, src);
                                        if !name.is_empty() && name != "*" {
                                            let separator =
                                                if module.ends_with('.') { "" } else { "." };
                                            self.imports.push(format!("{module}{separator}{name}"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            let depth = cursor.depth() as usize;
            while scopes.last().is_some_and(|(d, _, _)| *d >= depth) {
                scopes.pop();
            }
            if matches!(n.kind(), "script_element" | "style_element")
                && let Some(raw) = child(n, "raw_text")
            {
                let tag = text(n.named_child(0).unwrap(), src);
                let mode = if n.kind() == "style_element" {
                    if tag.contains("scss") { "scss" } else { "css" }
                } else if tag.contains("tsx") {
                    "tsx"
                } else if tag.contains("typescript")
                    || tag.contains("\"ts\"")
                    || tag.contains("'ts'")
                {
                    "typescript"
                } else if tag.contains("json") {
                    ""
                } else {
                    "javascript"
                };
                if let Some(embedded) = languages::get(mode) {
                    self.walk(
                        embedded,
                        &src[raw.byte_range()],
                        offset + raw.start_position().row,
                        out,
                    )?;
                }
            }
            if let Some((kind, name)) = definition(lang.id, n, src, scopes.last().map(|s| s.1)) {
                let mut parent = scopes.last().map(|s| s.2.clone());
                if lang.id == "go"
                    && let Some(receiver) = n.child_by_field_name("receiver")
                    && let Some(ty) = receiver
                        .named_child(0)
                        .and_then(|p| p.child_by_field_name("type"))
                {
                    parent = Some(text(ty, src).trim_start_matches('*').to_owned());
                }
                let qualified = parent
                    .as_ref()
                    .map_or_else(|| name.to_owned(), |p| format!("{p}.{name}"));
                if kind != "impl" {
                    out.push(Symbol {
                        name: name.to_owned(),
                        kind,
                        parent,
                        start: offset + n.start_position().row + 1,
                        end: offset + n.end_position().row + 1,
                        terms: evidence_terms(n, src, kind),
                    });
                }
                if qualified.len() < 1024 && kind != "type_alias" {
                    scopes.push((depth, kind, qualified));
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'walk;
                }
            }
        }
        Ok(())
    }
}
