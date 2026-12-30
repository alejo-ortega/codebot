//! Shared syntactic dependency resolution.
//!
//! Extraction records small language-aware facts. This module resolves those facts
//! against the indexed repository layout once, so `ask` and the browser viewer use
//! the same dependency evidence. It is intentionally deterministic and bounded:
//! it is not a compiler, type checker, or package-manager implementation.

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FileRow {
    pub path: String,
    pub language: String,
}

#[derive(Debug, Clone)]
pub struct FactRow {
    pub path: String,
    pub language: String,
    pub kind: String,
    pub specifier: String,
    pub leaf: String,
    pub alias: String,
    pub qualifier: String,
    pub flags: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub leaf: Option<String>,
    pub weight: f64,
    pub relation: &'static str,
}

#[derive(Default)]
struct EdgeSet {
    edges: BTreeMap<(String, String, Option<String>, &'static str), f64>,
}

impl EdgeSet {
    fn add(
        &mut self,
        from: &str,
        to: &str,
        leaf: Option<String>,
        weight: f64,
        relation: &'static str,
    ) {
        if from == to && leaf.is_none() {
            return;
        }
        let key = (from.to_owned(), to.to_owned(), leaf, relation);
        self.edges
            .entry(key)
            .and_modify(|old| *old = old.max(weight))
            .or_insert(weight);
    }

    fn finish(self) -> Vec<Edge> {
        self.edges
            .into_iter()
            .map(|((from, to, leaf, relation), weight)| Edge {
                from,
                to,
                leaf,
                weight,
                relation,
            })
            .collect()
    }
}

struct Repository {
    paths: HashSet<String>,
    facts: HashMap<String, Vec<FactRow>>,
    file_contexts: HashMap<String, Vec<String>>,
    context_files: HashMap<(String, String), Vec<String>>,
    type_files: HashMap<(String, String, String), Vec<String>>,
    python_modules: HashMap<String, Vec<String>>,
    rust_modules: HashMap<String, Vec<String>>,
}

impl Repository {
    fn new(files: &[FileRow], rows: &[FactRow]) -> Self {
        let mut paths = HashSet::new();
        for file in files {
            paths.insert(file.path.clone());
        }
        let mut facts: HashMap<String, Vec<FactRow>> = HashMap::new();
        let mut file_contexts: HashMap<String, Vec<String>> = HashMap::new();
        let mut context_files: HashMap<(String, String), Vec<String>> = HashMap::new();
        for row in rows {
            if row.kind == "context" {
                file_contexts
                    .entry(row.path.clone())
                    .or_default()
                    .push(row.specifier.clone());
                context_files
                    .entry((row.language.clone(), row.specifier.clone()))
                    .or_default()
                    .push(row.path.clone());
            }
            facts.entry(row.path.clone()).or_default().push(row.clone());
        }
        let mut type_files: HashMap<(String, String, String), Vec<String>> = HashMap::new();
        for row in rows
            .iter()
            .filter(|row| row.kind == "type" && !row.leaf.is_empty())
        {
            for context in file_contexts.get(&row.path).into_iter().flatten() {
                type_files
                    .entry((row.language.clone(), context.clone(), row.leaf.clone()))
                    .or_default()
                    .push(row.path.clone());
            }
        }
        for values in type_files.values_mut() {
            values.sort();
            values.dedup();
        }
        for values in file_contexts.values_mut() {
            values.sort();
            values.dedup();
        }
        for values in context_files.values_mut() {
            values.sort();
            values.dedup();
        }
        let python_modules = python_module_map(paths.iter().map(String::as_str));
        let rust_modules = rust_module_map(paths.iter().map(String::as_str));
        Self {
            paths,
            facts,
            file_contexts,
            context_files,
            type_files,
            python_modules,
            rust_modules,
        }
    }

    fn facts(&self, path: &str) -> &[FactRow] {
        self.facts.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    fn context_files(&self, language: &str, context: &str) -> &[String] {
        self.context_files
            .get(&(language.to_owned(), context.to_owned()))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn type_files(&self, language: &str, context: &str, leaf: &str) -> &[String] {
        self.type_files
            .get(&(language.to_owned(), context.to_owned(), leaf.to_owned()))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

fn file_stem(path: &str) -> &str {
    path.rsplit('/')
        .next()
        .unwrap_or(path)
        .split('.')
        .next()
        .unwrap_or_default()
}

fn named_target_files<'a>(
    repo: &Repository,
    language: &str,
    context: &str,
    targets: &'a [String],
    name: &str,
) -> Vec<&'a String> {
    let indexed = repo.type_files(language, context, name);
    if !indexed.is_empty() {
        let indexed: HashSet<&str> = indexed.iter().map(String::as_str).collect();
        let matched: Vec<_> = targets
            .iter()
            .filter(|target| indexed.contains(target.as_str()))
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }
    let named: Vec<_> = targets
        .iter()
        .filter(|target| file_stem(target) == name)
        .collect();
    if !named.is_empty() {
        return named;
    }
    // Filename/type correspondence is strong in Java, C#, and PSR-style PHP,
    // but nested or multiple types per file are legal. Keep a bounded fallback
    // for small packages rather than multiplying evidence across large ones.
    if targets.len() <= 8 {
        targets.iter().collect()
    } else {
        Vec::new()
    }
}

fn normalize_path(path: &Path) -> Option<String> {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(s) => result.push(s),
            Component::CurDir => (),
            Component::ParentDir if result.pop() => (),
            _ => return None,
        }
    }
    Some(
        result
            .iter()
            .map(|part| part.to_str())
            .collect::<Option<Vec<_>>>()?
            .join("/"),
    )
}

fn normalize_relative(importer: &str, specifier: &str) -> String {
    let mut parts: Vec<&str> = importer.split('/').collect();
    parts.pop();
    for segment in specifier.split('/') {
        match segment {
            "" | "." => (),
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn strip_jsonc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut quote = None;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if let Some(active) = quote {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                out.push(ch);
            }
            '/' if chars.peek() == Some(&'/') => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                let mut previous = '\0';
                for next in chars.by_ref() {
                    if previous == '*' && next == '/' {
                        break;
                    }
                    previous = next;
                }
            }
            _ => out.push(ch),
        }
    }
    // tsconfig permits trailing commas. Remove a comma when the next significant
    // character closes an object or array.
    let mut cleaned = String::with_capacity(out.len());
    let bytes: Vec<char> = out.chars().collect();
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in bytes.iter().enumerate() {
        if let Some(active) = quote {
            cleaned.push(*ch);
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == active {
                quote = None;
            }
            continue;
        }
        if matches!(ch, '"' | '\'') {
            quote = Some(*ch);
            cleaned.push(*ch);
            continue;
        }
        if *ch == ',' {
            let mut lookahead = index + 1;
            while lookahead < bytes.len() && bytes[lookahead].is_whitespace() {
                lookahead += 1;
            }
            if lookahead < bytes.len() && matches!(bytes[lookahead], '}' | ']') {
                continue;
            }
        }
        cleaned.push(*ch);
    }
    cleaned
}

/// Load the root tsconfig compiler options, accepting ordinary JSONC comments.
/// The file is part of the indexed checkout; automatic refresh invalidates the
/// ask cache when its indexed JSON object changes.
pub fn load_tsconfig(root: &str) -> Value {
    let Ok(root_path) = Path::new(root).canonicalize() else {
        return Value::Null;
    };
    let config_path = root_path.join("tsconfig.json");
    if config_path.canonicalize().ok().as_ref() != Some(&config_path) {
        return Value::Null;
    }
    let Ok(source) = std::fs::read_to_string(config_path) else {
        return Value::Null;
    };
    let parsed = serde_json::from_str::<Value>(&source)
        .or_else(|_| serde_json::from_str::<Value>(&strip_jsonc(&source)))
        .unwrap_or(Value::Null);
    parsed
        .get("compilerOptions")
        .cloned()
        .unwrap_or(Value::Null)
}

fn typescript_module_options(config: &Value, from: &str, spec: &str) -> Vec<PathBuf> {
    let mut options = Vec::new();
    if spec.starts_with('.') {
        if let Some(parent) = Path::new(from).parent() {
            options.push(parent.join(spec));
        }
    } else {
        let base = Path::new(config["baseUrl"].as_str().unwrap_or("."));
        if let Some(aliases) = config["paths"].as_object() {
            let mut entries = aliases.iter().collect::<Vec<_>>();
            entries.sort_by_key(|(key, _)| (key.contains('*'), std::cmp::Reverse(key.len())));
            for (pattern, targets) in entries {
                let capture = if let Some((prefix, suffix)) = pattern.split_once('*') {
                    let Some(rest) = spec
                        .strip_prefix(prefix)
                        .and_then(|rest| rest.strip_suffix(suffix))
                    else {
                        continue;
                    };
                    rest
                } else if spec == pattern {
                    ""
                } else {
                    continue;
                };
                if let Some(paths) = targets.as_array() {
                    options.extend(
                        paths
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|path| base.join(path.replace('*', capture))),
                    );
                }
                break;
            }
        }
        if config["baseUrl"].is_string() {
            options.push(base.join(spec));
        }
    }
    options
}

fn typescript_module_files(
    paths: &HashSet<String>,
    config: &Value,
    from: &str,
    spec: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    for option in typescript_module_options(config, from, spec) {
        let Some(normalized) = normalize_path(&option) else {
            continue;
        };
        let mut candidates = vec![normalized.clone()];
        for (ext, replacements) in [
            (".js", &[".ts", ".tsx"][..]),
            (".mjs", &[".mts"][..]),
            (".cjs", &[".cts"][..]),
        ] {
            if let Some(stem) = normalized.strip_suffix(ext) {
                candidates.extend(
                    replacements
                        .iter()
                        .map(|replacement| format!("{stem}{replacement}")),
                );
            }
        }
        if let Some(expanded) = candidates
            .clone()
            .into_iter()
            .find(|candidate| paths.contains(candidate))
        {
            if !out.contains(&expanded) {
                out.push(expanded);
            }
            continue;
        }
        for prefix in [&normalized, &format!("{normalized}/index")] {
            for ext in [
                "ts", "tsx", "js", "jsx", "mts", "cts", "mjs", "cjs", "d.ts", "vue", "svelte",
                "astro",
            ] {
                let candidate = format!("{prefix}.{ext}");
                if paths.contains(&candidate) && !out.contains(&candidate) {
                    out.push(candidate);
                }
            }
        }
    }
    out
}

fn python_module_map<'a>(paths: impl Iterator<Item = &'a str>) -> HashMap<String, Vec<String>> {
    let paths_set: HashSet<String> = paths.map(str::to_owned).collect();
    let has_init = |directory: &str| {
        paths_set.contains(&format!("{directory}/__init__.py"))
            || paths_set.contains(&format!("{directory}/__init__.pyi"))
    };
    let mut modules: HashMap<String, Vec<String>> = HashMap::new();
    for path in paths_set.iter().map(String::as_str) {
        let without_extension = ["py", "pyi", "pyw"]
            .iter()
            .find_map(|extension| path.strip_suffix(&format!(".{extension}")));
        let Some(without_extension) = without_extension else {
            continue;
        };
        let is_init = without_extension.ends_with("/__init__") || without_extension == "__init__";
        let module_path = without_extension
            .strip_suffix("/__init__")
            .unwrap_or(without_extension);
        if module_path.is_empty() {
            continue;
        }
        let mut keys = vec![module_path.to_owned()];
        let parts: Vec<&str> = module_path.split('/').collect();
        // Common source roots are not part of the importable module name in
        // `src`-layout and similarly packaged projects.
        for (index, part) in parts.iter().enumerate() {
            if matches!(*part, "src" | "lib" | "python") && index + 1 < parts.len() {
                keys.push(parts[index + 1..].join("/"));
            }
        }
        // Derive the importable package prefix from contiguous `__init__`
        // files. This handles nested projects without treating every path
        // suffix as an equally plausible absolute module.
        let package_dirs: Vec<&str> = if is_init {
            parts.clone()
        } else {
            parts[..parts.len().saturating_sub(1)].to_vec()
        };
        let mut ascending = package_dirs.clone();
        let mut package_parts = Vec::new();
        while !ascending.is_empty() && has_init(&ascending.join("/")) {
            package_parts.push(ascending.pop().unwrap());
        }
        if !package_parts.is_empty() {
            package_parts.reverse();
            if is_init {
                keys.push(package_parts.join("/"));
            } else {
                keys.push(format!(
                    "{}/{}",
                    package_parts.join("/"),
                    parts.last().unwrap()
                ));
            }
        }
        for key in keys {
            if key.is_empty() {
                continue;
            }
            modules.entry(key).or_default().push(path.to_owned());
        }
    }
    for paths in modules.values_mut() {
        paths.sort();
        paths.dedup();
    }
    modules
}

fn rust_src_prefix_len(path: &str) -> Option<usize> {
    if path.starts_with("src/") {
        Some(4)
    } else {
        path.find("/src/").map(|index| index + 5)
    }
}

fn rust_module_map<'a>(paths: impl Iterator<Item = &'a str>) -> HashMap<String, Vec<String>> {
    let mut modules: HashMap<String, Vec<String>> = HashMap::new();
    for path in paths.filter(|path| path.ends_with(".rs")) {
        let Some(prefix_len) = rust_src_prefix_len(path) else {
            continue;
        };
        let module_path = path[prefix_len..].strip_suffix(".rs").unwrap();
        let module_suffix = if matches!(module_path, "lib" | "main") {
            String::new()
        } else {
            let module_path = module_path.strip_suffix("/mod").unwrap_or(module_path);
            if module_path.is_empty() {
                continue;
            }
            module_path.replace('/', "::")
        };
        let crate_key = if module_suffix.is_empty() {
            "crate".to_owned()
        } else {
            format!("crate::{module_suffix}")
        };
        modules.entry(crate_key).or_default().push(path.to_owned());
        // Workspace members are normally named after the directory containing
        // `src`. Index their public crate namespace as well as the local
        // `crate` spelling so `use member::item` can resolve without parsing
        // Cargo metadata.
        let crate_dir = if path.starts_with("src/") {
            ""
        } else {
            path[..prefix_len.saturating_sub(5)].trim_end_matches('/')
        };
        if let Some(crate_name) = crate_dir.rsplit('/').next().filter(|name| !name.is_empty()) {
            let crate_name = crate_name.replace('-', "_");
            let namespaced = if module_suffix.is_empty() {
                crate_name
            } else {
                format!("{crate_name}::{module_suffix}")
            };
            modules.entry(namespaced).or_default().push(path.to_owned());
        }
    }
    for paths in modules.values_mut() {
        paths.sort();
        paths.dedup();
    }
    modules
}

fn rust_file_module(path: &str) -> Option<String> {
    let prefix_len = rust_src_prefix_len(path)?;
    let module_path = path.get(prefix_len..)?.strip_suffix(".rs")?;
    if matches!(module_path, "lib" | "main") {
        return Some("crate".to_owned());
    }
    let module_path = module_path.strip_suffix("/mod").unwrap_or(module_path);
    if module_path.is_empty() {
        None
    } else {
        Some(format!("crate::{}", module_path.replace('/', "::")))
    }
}

fn rust_module_key(importer: &str, specifier: &str) -> Option<String> {
    if specifier == "crate" || specifier.starts_with("crate::") {
        return Some(specifier.to_owned());
    }
    let current = rust_file_module(importer)?;
    if specifier == "self" || specifier.starts_with("self::") {
        let rest = specifier
            .strip_prefix("self")
            .unwrap()
            .trim_start_matches("::");
        return Some(if rest.is_empty() {
            current
        } else if current == "crate" {
            format!("crate::{rest}")
        } else {
            format!("{current}::{rest}")
        });
    }
    if specifier == "super" || specifier.starts_with("super::") {
        let mut base = current.clone();
        let mut rest = specifier;
        while rest == "super" || rest.starts_with("super::") {
            if let Some((parent, _)) = base.rsplit_once("::") {
                base = parent.to_owned();
            } else {
                base = "crate".to_owned();
            }
            rest = rest.strip_prefix("super").unwrap().trim_start_matches("::");
        }
        return Some(if rest.is_empty() {
            base
        } else if base == "crate" {
            format!("crate::{rest}")
        } else {
            format!("{base}::{rest}")
        });
    }
    // A leading identifier may be a workspace crate. Local resolution is
    // possible only when the module map contains that crate namespace;
    // otherwise this simply produces no edges.
    Some(specifier.to_owned())
}

fn rust_target_files(repo: &Repository, importer: &str, specifier: &str) -> Vec<String> {
    let Some(key) = rust_module_key(importer, specifier) else {
        return Vec::new();
    };
    let Some(paths) = repo.rust_modules.get(&key) else {
        return Vec::new();
    };
    let importer_prefix = rust_src_prefix_len(importer).map(|len| &importer[..len]);
    let same_crate: Vec<String> = paths
        .iter()
        .filter(|path| rust_src_prefix_len(path).map(|len| &path[..len]) == importer_prefix)
        .cloned()
        .collect();
    if same_crate.is_empty() {
        paths.clone()
    } else {
        same_crate
    }
}

fn barrel_module_file(path: &str) -> bool {
    let Some(name) = path.rsplit('/').next() else {
        return false;
    };
    matches!(
        name,
        "__init__.py"
            | "__init__.pyi"
            | "index.ts"
            | "index.tsx"
            | "index.js"
            | "index.jsx"
            | "index.mts"
            | "index.cts"
            | "index.mjs"
            | "index.cjs"
            | "mod.rs"
            | "lib.rs"
    )
}

fn resolve_python_module(repo: &Repository, importer: &str, module: &str) -> Vec<String> {
    let leading_dots = module.chars().take_while(|ch| *ch == '.').count();
    let body = &module[leading_dots..];
    let segments: Vec<&str> = body.split('.').filter(|part| !part.is_empty()).collect();
    let mut prefix = String::new();
    if leading_dots > 0 {
        let mut base: Vec<&str> = importer.split('/').collect();
        base.pop();
        for _ in 1..leading_dots {
            base.pop();
        }
        prefix = base.join("/");
    }
    let mut key = segments.join("/");
    if !prefix.is_empty() {
        key = if key.is_empty() {
            prefix
        } else {
            format!("{prefix}/{key}")
        };
    }
    if key.is_empty() {
        return Vec::new();
    }
    let candidates = repo.python_modules.get(&key).cloned().unwrap_or_default();
    if candidates.len() <= 1 {
        return candidates;
    }
    // Identical module names can occur in examples, tests, or nested projects.
    // Python's sys.path is not visible here, so prefer the strongest local
    // layout affinity deterministically rather than spreading strong evidence
    // across every collision.
    let importer_top = importer.split('/').next().unwrap_or_default();
    let same_tree: Vec<String> = candidates
        .iter()
        .filter(|path| !importer_top.is_empty() && path.starts_with(&format!("{importer_top}/")))
        .cloned()
        .collect();
    if !same_tree.is_empty() {
        return same_tree;
    }
    let src_layout: Vec<String> = candidates
        .iter()
        .filter(|path| path.starts_with("src/") || path.contains("/src/"))
        .cloned()
        .collect();
    if !src_layout.is_empty() {
        return src_layout;
    }
    let production: Vec<String> = candidates
        .iter()
        .filter(|path| {
            !matches!(
                path.split('/').next(),
                Some("test" | "tests" | "testing" | "example" | "examples" | "docs")
            )
        })
        .cloned()
        .collect();
    if production.is_empty() {
        candidates
    } else {
        production
    }
}

struct ResolutionContext<'a> {
    repo: &'a Repository,
    origin: &'a str,
}

struct LeafRequest<'a> {
    module_owner: &'a str,
    module: &'a str,
    leaf: &'a str,
    weight: f64,
    depth: usize,
}

struct PythonLeafRequest<'a> {
    base: LeafRequest<'a>,
    exported_as: &'a str,
}

struct TypescriptResolutionContext<'a> {
    resolution: ResolutionContext<'a>,
    config: &'a Value,
}

fn add_python_leaf(
    context: &ResolutionContext<'_>,
    request: PythonLeafRequest<'_>,
    edges: &mut EdgeSet,
    seen: &mut HashSet<(String, String)>,
) {
    let PythonLeafRequest {
        base:
            LeafRequest {
                module_owner,
                module,
                leaf,
                weight,
                depth,
            },
        exported_as,
    } = request;
    if leaf.is_empty() || depth > 4 || !seen.insert((module.to_owned(), leaf.to_owned())) {
        return;
    }
    for target in resolve_python_module(context.repo, module_owner, module) {
        edges.add(
            context.origin,
            &target,
            Some(leaf.to_owned()),
            weight,
            "import",
        );
        if !barrel_module_file(&target) {
            continue;
        }
        for fact in context.repo.facts(&target) {
            if fact.kind != "import" || fact.leaf.is_empty() {
                continue;
            }
            let public_name = if fact.alias.is_empty() {
                fact.leaf.as_str()
            } else {
                fact.alias.as_str()
            };
            let wildcard = fact.leaf == "*";
            if !wildcard && public_name != exported_as && fact.leaf != leaf {
                continue;
            }
            // A wildcard barrel re-export does not name the leaf, so keep
            // looking for the originally imported name in the backing module.
            let backing_leaf = if wildcard { leaf } else { fact.leaf.as_str() };
            add_python_leaf(
                context,
                PythonLeafRequest {
                    base: LeafRequest {
                        module_owner: &target,
                        module: &fact.specifier,
                        leaf: backing_leaf,
                        weight: weight * 0.7,
                        depth: depth + 1,
                    },
                    exported_as,
                },
                edges,
                seen,
            );
        }
    }
}

fn resolve_python(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    let context = ResolutionContext {
        repo,
        origin: importer,
    };
    for fact in facts.iter().filter(|fact| fact.kind == "import") {
        let targets = resolve_python_module(repo, importer, &fact.specifier);
        if fact.leaf.is_empty() {
            for target in &targets {
                edges.add(importer, target, None, 0.35, "module");
            }
            let qualifier = if fact.alias.is_empty() {
                fact.specifier
                    .trim_start_matches('.')
                    .split('.')
                    .next()
                    .unwrap_or_default()
            } else {
                fact.alias.as_str()
            };
            if qualifier.is_empty() {
                continue;
            }
            for usage in facts.iter().filter(|usage| {
                usage.kind == "usage"
                    && !usage.leaf.is_empty()
                    && (usage.qualifier == qualifier
                        || usage.qualifier.starts_with(&format!("{qualifier}.")))
            }) {
                for target in &targets {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        2.0,
                        "qualified-usage",
                    );
                }
            }
        } else if fact.leaf != "*" {
            let mut seen = HashSet::new();
            add_python_leaf(
                &context,
                PythonLeafRequest {
                    base: LeafRequest {
                        module_owner: importer,
                        module: &fact.specifier,
                        leaf: &fact.leaf,
                        weight: 3.0,
                        depth: 0,
                    },
                    exported_as: &fact.leaf,
                },
                edges,
                &mut seen,
            );
        } else {
            for target in &targets {
                edges.add(importer, target, None, 0.25, "module");
            }
        }
    }
}

fn typescript_exports<'a>(repo: &'a Repository, path: &str) -> Vec<&'a FactRow> {
    repo.facts(path)
        .iter()
        .filter(|fact| fact.kind == "export")
        .collect()
}

fn add_typescript_leaf(
    context: &TypescriptResolutionContext<'_>,
    request: LeafRequest<'_>,
    edges: &mut EdgeSet,
    seen: &mut HashSet<(String, String, String)>,
) {
    let LeafRequest {
        module_owner,
        module,
        leaf,
        weight,
        depth,
    } = request;
    if depth > 4 || !seen.insert((module_owner.to_owned(), module.to_owned(), leaf.to_owned())) {
        return;
    }
    let repo = context.resolution.repo;
    for target in typescript_module_files(&repo.paths, context.config, module_owner, module) {
        let mut resolved_leaf = leaf.to_owned();
        if leaf == "default" {
            let actual = typescript_exports(repo, &target)
                .into_iter()
                .find(|fact| {
                    fact.specifier.is_empty()
                        && fact.leaf == "default"
                        && fact.flags.contains("default")
                })
                .map(|fact| fact.alias.clone())
                .unwrap_or_default();
            if actual.is_empty() {
                edges.add(
                    context.resolution.origin,
                    &target,
                    None,
                    weight * 0.2,
                    "module",
                );
                continue;
            }
            resolved_leaf = actual;
        }
        edges.add(
            context.resolution.origin,
            &target,
            Some(resolved_leaf.clone()),
            weight,
            "import",
        );
        for export in typescript_exports(repo, &target) {
            if export.specifier.is_empty() || export.leaf.is_empty() {
                continue;
            }
            let matches = export.leaf == "*"
                || export.leaf == resolved_leaf
                || (!export.alias.is_empty() && export.alias == resolved_leaf);
            if !matches {
                continue;
            }
            let original = if export.leaf == "*" {
                resolved_leaf.as_str()
            } else {
                export.leaf.as_str()
            };
            add_typescript_leaf(
                context,
                LeafRequest {
                    module_owner: &target,
                    module: &export.specifier,
                    leaf: original,
                    weight: weight * 0.7,
                    depth: depth + 1,
                },
                edges,
                seen,
            );
        }
    }
}

fn resolve_typescript(
    repo: &Repository,
    config: &Value,
    importer: &str,
    facts: &[FactRow],
    edges: &mut EdgeSet,
) {
    let context = TypescriptResolutionContext {
        resolution: ResolutionContext {
            repo,
            origin: importer,
        },
        config,
    };
    for fact in facts
        .iter()
        .filter(|fact| matches!(fact.kind.as_str(), "import" | "export"))
    {
        if fact.specifier.is_empty() {
            continue;
        }
        let targets = typescript_module_files(&repo.paths, config, importer, &fact.specifier);
        if fact.leaf.is_empty() {
            for target in targets {
                edges.add(importer, &target, None, 0.35, "module");
            }
        } else if fact.leaf == "*" {
            for usage in facts.iter().filter(|usage| {
                usage.kind == "usage"
                    && !usage.leaf.is_empty()
                    && !fact.alias.is_empty()
                    && usage.qualifier == fact.alias
            }) {
                let mut seen = HashSet::new();
                add_typescript_leaf(
                    &context,
                    LeafRequest {
                        module_owner: importer,
                        module: &fact.specifier,
                        leaf: &usage.leaf,
                        weight: 2.4,
                        depth: 0,
                    },
                    edges,
                    &mut seen,
                );
            }
            if facts.iter().all(|usage| {
                usage.kind != "usage" || usage.qualifier != fact.alias || fact.alias.is_empty()
            }) {
                for target in targets {
                    edges.add(importer, &target, None, 0.25, "module");
                }
            }
        } else {
            let mut seen = HashSet::new();
            add_typescript_leaf(
                &context,
                LeafRequest {
                    module_owner: importer,
                    module: &fact.specifier,
                    leaf: &fact.leaf,
                    weight: if fact.kind == "export" {
                        2.0
                    } else if fact.flags.contains("type") {
                        2.4
                    } else {
                        3.0
                    },
                    depth: 0,
                },
                edges,
                &mut seen,
            );
        }
    }
}

fn add_rust_leaf(
    context: &ResolutionContext<'_>,
    request: LeafRequest<'_>,
    edges: &mut EdgeSet,
    seen: &mut HashSet<(String, String)>,
) {
    let LeafRequest {
        module_owner,
        module,
        leaf,
        weight,
        depth,
    } = request;
    if leaf.is_empty() || depth > 4 || !seen.insert((module.to_owned(), leaf.to_owned())) {
        return;
    }
    for target in rust_target_files(context.repo, module_owner, module) {
        edges.add(
            context.origin,
            &target,
            Some(leaf.to_owned()),
            weight,
            "import",
        );
        if !barrel_module_file(&target) {
            continue;
        }
        for fact in context.repo.facts(&target) {
            if fact.kind != "export" || fact.specifier.is_empty() || fact.leaf.is_empty() {
                continue;
            }
            let public_name = if fact.alias.is_empty() {
                fact.leaf.as_str()
            } else {
                fact.alias.as_str()
            };
            let wildcard = fact.leaf == "*";
            if !wildcard && public_name != leaf {
                continue;
            }
            let backing_leaf = if wildcard { leaf } else { fact.leaf.as_str() };
            add_rust_leaf(
                context,
                LeafRequest {
                    module_owner: &target,
                    module: &fact.specifier,
                    leaf: backing_leaf,
                    weight: weight * 0.7,
                    depth: depth + 1,
                },
                edges,
                seen,
            );
        }
    }
}

fn resolve_rust(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    let context = ResolutionContext {
        repo,
        origin: importer,
    };
    for fact in facts
        .iter()
        .filter(|fact| matches!(fact.kind.as_str(), "import" | "export"))
    {
        if fact.leaf.is_empty() {
            for target in rust_target_files(repo, importer, &fact.specifier) {
                edges.add(importer, &target, None, 0.35, "module");
            }
        } else if fact.leaf == "*" {
            for target in rust_target_files(repo, importer, &fact.specifier) {
                edges.add(importer, &target, None, 0.25, "module");
            }
        } else {
            let mut seen = HashSet::new();
            add_rust_leaf(
                &context,
                LeafRequest {
                    module_owner: importer,
                    module: &fact.specifier,
                    leaf: &fact.leaf,
                    weight: if fact.kind == "export" { 2.0 } else { 3.0 },
                    depth: 0,
                },
                edges,
                &mut seen,
            );
        }
    }
    for usage in facts.iter().filter(|fact| {
        fact.kind == "usage" && fact.qualifier.starts_with("crate::") && !fact.leaf.is_empty()
    }) {
        for target in rust_target_files(repo, importer, &usage.qualifier) {
            edges.add(
                importer,
                &target,
                Some(usage.leaf.clone()),
                2.2,
                "qualified-usage",
            );
        }
    }
}

#[derive(Debug)]
struct GoPackage {
    dir: String,
    name: String,
    files: Vec<String>,
}

fn go_packages(files: &[FileRow], rows: &[FactRow]) -> Vec<GoPackage> {
    let mut dirs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files.iter().filter(|file| file.language == "go") {
        dirs.entry(dir_of(&file.path).to_owned())
            .or_default()
            .push(file.path.clone());
    }
    let mut packages = Vec::new();
    for (dir, mut files) in dirs {
        files.sort();
        let name = files
            .iter()
            .find_map(|path| {
                rows.iter().find_map(|row| {
                    (row.path == *path && row.kind == "context").then(|| row.specifier.clone())
                })
            })
            .unwrap_or_else(|| dir.rsplit('/').next().unwrap_or_default().to_owned());
        packages.push(GoPackage { dir, name, files });
    }
    packages
}

fn go_import_packages<'a>(packages: &'a [GoPackage], module: &str) -> Vec<&'a GoPackage> {
    let module = module.trim_matches('/');
    let Some(last) = module.rsplit('/').next() else {
        return Vec::new();
    };
    packages
        .iter()
        .filter(|package| {
            if package.dir.is_empty() {
                package.name == last
            } else {
                module == package.dir || module.ends_with(&format!("/{}", package.dir))
            }
        })
        .collect()
}

fn resolve_go(
    repo: &Repository,
    packages: &[GoPackage],
    importer: &str,
    facts: &[FactRow],
    edges: &mut EdgeSet,
) {
    let _ = repo;
    for import in facts.iter().filter(|fact| fact.kind == "import") {
        let targets = go_import_packages(packages, &import.specifier);
        for package in &targets {
            for target in &package.files {
                edges.add(importer, target, None, 0.3, "module");
            }
        }
        if import.flags.contains("blank") {
            continue;
        }
        for package in targets {
            if import.flags.contains("dot") {
                for usage in facts.iter().filter(|usage| {
                    usage.kind == "usage"
                        && usage.flags.contains("dot")
                        && usage.qualifier.is_empty()
                        && !usage.leaf.is_empty()
                }) {
                    for target in &package.files {
                        edges.add(importer, target, Some(usage.leaf.clone()), 2.2, "dot-usage");
                    }
                }
                continue;
            }
            let qualifier =
                if !import.alias.is_empty() && import.alias != "." && import.alias != "_" {
                    import.alias.as_str()
                } else {
                    package.name.as_str()
                };
            if qualifier.is_empty() {
                continue;
            }
            for usage in facts.iter().filter(|usage| {
                usage.kind == "usage" && usage.qualifier == qualifier && !usage.leaf.is_empty()
            }) {
                for target in &package.files {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        3.0,
                        "qualified-usage",
                    );
                }
            }
        }
    }
}

fn resolve_java(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    for import in facts.iter().filter(|fact| fact.kind == "import") {
        let package = if import.flags.contains("static") {
            import
                .specifier
                .rsplit_once('.')
                .map(|(package, _)| package)
                .unwrap_or(&import.specifier)
        } else {
            import.specifier.as_str()
        };
        let targets = repo.context_files("java", package);
        if import.flags.contains("wildcard") && import.flags.contains("static") {
            let ty = import.specifier.rsplit('.').next().unwrap_or_default();
            let import_targets = named_target_files(repo, "java", package, targets, ty);
            for usage in facts.iter().filter(|usage| {
                usage.kind == "usage" && !usage.leaf.is_empty() && usage.qualifier.is_empty()
            }) {
                for target in &import_targets {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        2.6,
                        "static-usage",
                    );
                }
            }
        } else if import.flags.contains("wildcard") {
            for usage in facts.iter().filter(|usage| {
                usage.kind == "usage" && usage.flags.contains("type") && !usage.leaf.is_empty()
            }) {
                for target in named_target_files(repo, "java", package, targets, &usage.leaf) {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        1.9,
                        "namespace-usage",
                    );
                }
            }
        } else if !import.leaf.is_empty() {
            let import_targets = if import.flags.contains("static") {
                // For `import static pkg.Type.member`, the type is the final
                // component of the fact module and identifies the target file.
                import
                    .specifier
                    .rsplit('.')
                    .next()
                    .filter(|ty| !ty.is_empty())
                    .map(|ty| named_target_files(repo, "java", package, targets, ty))
                    .unwrap_or_default()
            } else {
                named_target_files(repo, "java", package, targets, &import.leaf)
            };
            for target in import_targets {
                edges.add(importer, target, Some(import.leaf.clone()), 3.0, "import");
                for usage in facts.iter().filter(|usage| {
                    usage.kind == "usage"
                        && !usage.leaf.is_empty()
                        && (usage.qualifier == import.leaf
                            || (usage.qualifier.is_empty() && usage.leaf == import.leaf))
                }) {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        2.8,
                        "qualified-usage",
                    );
                }
            }
        }
    }
    for usage in facts
        .iter()
        .filter(|fact| fact.kind == "usage" && fact.flags.contains("type") && !fact.leaf.is_empty())
    {
        for context in repo.file_contexts.get(importer).into_iter().flatten() {
            let targets = repo.context_files("java", context);
            for target in named_target_files(repo, "java", context, targets, &usage.leaf) {
                if target.as_str() != importer {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        1.2,
                        "same-package-usage",
                    );
                }
            }
        }
    }
}

fn php_include_files(paths: &HashSet<String>, importer: &str, specifier: &str) -> Vec<String> {
    let mut raw = specifier.trim().to_owned();
    // Facts extracted from `__DIR__ . '/x.php'` keep the literal leading slash.
    // In that form it is relative to the including file, not the checkout root.
    if raw.starts_with('/') {
        raw = normalize_relative(importer, &format!(".{raw}"));
    } else if raw.starts_with('.') {
        raw = normalize_relative(importer, &raw);
    }
    let mut out = Vec::new();
    let mut push = |candidate: String| {
        if paths.contains(&candidate) && !out.contains(&candidate) {
            out.push(candidate);
        }
    };
    push(raw.clone());
    if !raw.ends_with(".php") && !raw.ends_with(".phtml") {
        push(format!("{raw}.php"));
    }
    if out.is_empty() {
        for path in paths.iter().filter(|path| {
            path.ends_with(&format!("/{raw}")) || path.ends_with(&format!("/{raw}.php"))
        }) {
            out.push(path.clone());
        }
        out.sort();
    }
    out
}

fn resolve_php(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    for import in facts.iter().filter(|fact| fact.kind == "import") {
        if import.flags.contains("include") || import.flags.contains("require") {
            let targets = php_include_files(&repo.paths, importer, &import.specifier);
            for target in &targets {
                edges.add(importer, target, None, 0.45, "include");
            }
            for usage in facts
                .iter()
                .filter(|usage| usage.kind == "usage" && !usage.leaf.is_empty())
            {
                for target in &targets {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        1.5,
                        "include-usage",
                    );
                }
            }
            continue;
        }
        if import.leaf.is_empty() {
            continue;
        }
        let targets = repo.context_files("php", &import.specifier);
        for target in named_target_files(repo, "php", &import.specifier, targets, &import.leaf) {
            edges.add(importer, target, Some(import.leaf.clone()), 3.0, "import");
            let local_name = if import.alias.is_empty() {
                import.leaf.as_str()
            } else {
                import.alias.as_str()
            };
            for usage in facts.iter().filter(|usage| {
                usage.kind == "usage" && !usage.leaf.is_empty() && usage.qualifier == local_name
            }) {
                edges.add(
                    importer,
                    target,
                    Some(usage.leaf.clone()),
                    2.8,
                    "qualified-usage",
                );
            }
        }
    }
}

fn resolve_ruby_file(paths: &HashSet<String>, importer: &str, fact: &FactRow) -> Vec<String> {
    let raw = fact.specifier.trim().trim_end_matches(".rb");
    let mut candidates = Vec::new();
    if fact.flags.contains("relative") || raw.starts_with('.') {
        candidates.push(normalize_relative(importer, raw));
    } else {
        candidates.push(raw.to_owned());
        candidates.push(format!("lib/{raw}"));
    }
    let mut out = Vec::new();
    for candidate in candidates {
        for exact in [format!("{candidate}.rb"), candidate.clone()] {
            if paths.contains(&exact) && !out.contains(&exact) {
                out.push(exact);
            }
        }
    }
    if out.is_empty() && !raw.starts_with('.') {
        let suffix = format!("/{raw}.rb");
        let mut matches: Vec<_> = paths
            .iter()
            .filter(|path| path.ends_with(&suffix))
            .cloned()
            .collect();
        matches.sort();
        out.extend(matches);
    }
    out
}

fn resolve_ruby(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    for import in facts.iter().filter(|fact| fact.kind == "import") {
        let targets = resolve_ruby_file(&repo.paths, importer, import);
        for target in &targets {
            edges.add(importer, target, None, 0.45, "include");
        }
        for usage in facts
            .iter()
            .filter(|usage| usage.kind == "usage" && !usage.leaf.is_empty())
        {
            for target in &targets {
                edges.add(
                    importer,
                    target,
                    Some(usage.leaf.clone()),
                    2.0,
                    "include-usage",
                );
            }
        }
    }
}

fn resolve_csharp(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    let imports: Vec<_> = facts.iter().filter(|fact| fact.kind == "import").collect();
    for usage in facts
        .iter()
        .filter(|fact| fact.kind == "usage" && !fact.leaf.is_empty())
    {
        for import in &imports {
            if import.flags.contains("static") {
                // `using static Namespace.Type` imports members unqualified.
                let Some((namespace, ty)) = import.specifier.rsplit_once('.') else {
                    continue;
                };
                if usage.qualifier.is_empty() {
                    let targets = repo.context_files("csharp", namespace);
                    for target in named_target_files(repo, "csharp", namespace, targets, ty) {
                        edges.add(
                            importer,
                            target,
                            Some(usage.leaf.clone()),
                            1.8,
                            "static-usage",
                        );
                    }
                }
                continue;
            }
            if !import.alias.is_empty() {
                if usage.qualifier == import.alias {
                    let Some((namespace, ty)) = import.specifier.rsplit_once('.') else {
                        continue;
                    };
                    let targets = repo.context_files("csharp", namespace);
                    for target in named_target_files(repo, "csharp", namespace, targets, ty) {
                        edges.add(
                            importer,
                            target,
                            Some(usage.leaf.clone()),
                            2.4,
                            "alias-usage",
                        );
                    }
                }
                continue;
            }
            let targets = repo.context_files("csharp", &import.specifier);
            if usage.qualifier.is_empty() || usage.flags.contains("object") {
                for target in
                    named_target_files(repo, "csharp", &import.specifier, targets, &usage.leaf)
                {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        2.0,
                        "namespace-usage",
                    );
                }
            } else if usage
                .qualifier
                .chars()
                .next()
                .is_some_and(char::is_uppercase)
            {
                for target in
                    named_target_files(repo, "csharp", &import.specifier, targets, &usage.qualifier)
                {
                    edges.add(
                        importer,
                        target,
                        Some(usage.leaf.clone()),
                        1.7,
                        "namespace-usage",
                    );
                    edges.add(
                        importer,
                        target,
                        Some(usage.qualifier.clone()),
                        1.2,
                        "type-usage",
                    );
                }
            }
        }
        for context in repo.file_contexts.get(importer).into_iter().flatten() {
            if usage.qualifier.is_empty() || usage.flags.contains("object") {
                // C# namespace lookup walks outward through enclosing
                // namespaces: `Newtonsoft.Json.Converters` can resolve a type
                // declared directly in `Newtonsoft.Json` without a using.
                let mut namespace_parts: Vec<(&str, f64)> = vec![(context.as_str(), 1.0)];
                let mut prefix = context.as_str();
                while let Some((parent, _)) = prefix.rsplit_once('.') {
                    namespace_parts.push((parent, 0.8));
                    prefix = parent;
                }
                for (namespace, hierarchy_weight) in namespace_parts {
                    let targets = repo.context_files("csharp", namespace);
                    for target in
                        named_target_files(repo, "csharp", namespace, targets, &usage.leaf)
                    {
                        if target.as_str() != importer {
                            edges.add(
                                importer,
                                target,
                                Some(usage.leaf.clone()),
                                1.1 * hierarchy_weight,
                                "same-namespace-usage",
                            );
                        }
                    }
                }
            }
        }
    }
}

fn cpp_include_files(paths: &HashSet<String>, importer: &str, fact: &FactRow) -> Vec<String> {
    let spec = fact.specifier.trim();
    let mut candidates = Vec::new();
    if fact.flags.contains("quoted") || spec.starts_with('.') {
        candidates.push(normalize_relative(importer, spec));
    }
    candidates.push(spec.to_owned());
    let mut out = Vec::new();
    for candidate in candidates {
        if paths.contains(&candidate) && !out.contains(&candidate) {
            out.push(candidate.clone());
        }
        for prefix in ["include", "src"] {
            let nested = format!("{prefix}/{candidate}");
            if paths.contains(&nested) && !out.contains(&nested) {
                out.push(nested);
            }
        }
    }
    if out.is_empty() {
        let suffix = format!("/{spec}");
        let mut matches: Vec<_> = paths
            .iter()
            .filter(|path| path.ends_with(&suffix))
            .cloned()
            .collect();
        matches.sort();
        out.extend(matches);
    }
    out
}

fn cpp_include_closure(repo: &Repository, seeds: &[String]) -> Vec<(String, f64)> {
    let mut weights: BTreeMap<String, f64> = seeds.iter().map(|path| (path.clone(), 1.0)).collect();
    let mut stack: Vec<(String, usize)> = seeds.iter().cloned().map(|path| (path, 0)).collect();
    let mut expanded = HashSet::new();
    while let Some((path, depth)) = stack.pop() {
        if depth >= 4 || !expanded.insert(path.clone()) {
            continue;
        }
        for fact in repo
            .facts(&path)
            .iter()
            .filter(|fact| fact.kind == "import")
        {
            for target in cpp_include_files(&repo.paths, &path, fact) {
                let weight = 0.75f64.powi(depth as i32 + 1);
                let old = weights.entry(target.clone()).or_insert(0.0);
                if weight > *old {
                    *old = weight;
                }
                stack.push((target, depth + 1));
            }
        }
    }
    weights.into_iter().collect()
}

fn resolve_cpp(repo: &Repository, importer: &str, facts: &[FactRow], edges: &mut EdgeSet) {
    for import in facts.iter().filter(|fact| fact.kind == "import") {
        let direct = cpp_include_files(&repo.paths, importer, import);
        let targets = cpp_include_closure(repo, &direct);
        for (target, scale) in &targets {
            edges.add(importer, target, None, 0.5 * scale, "include");
        }
        for usage in facts
            .iter()
            .filter(|usage| usage.kind == "usage" && !usage.leaf.is_empty())
        {
            for (target, scale) in &targets {
                edges.add(
                    importer,
                    target,
                    Some(usage.leaf.clone()),
                    1.6 * scale,
                    "include-usage",
                );
            }
        }
    }
}

/// Resolve dependency facts for every indexed file. `tsconfig` is the value returned
/// by [`load_tsconfig`]; pass `Value::Null` when no TypeScript configuration exists.
pub fn resolve(files: &[FileRow], rows: &[FactRow], tsconfig: &Value) -> Vec<Edge> {
    let repo = Repository::new(files, rows);
    let go = go_packages(files, rows);
    let mut edges = EdgeSet::default();
    for file in files {
        let facts = repo.facts(&file.path);
        if facts.is_empty() {
            continue;
        }
        match file.language.as_str() {
            "typescript" | "tsx" | "javascript" | "vue" | "svelte" | "astro" | "html" => {
                resolve_typescript(&repo, tsconfig, &file.path, facts, &mut edges)
            }
            "python" => resolve_python(&repo, &file.path, facts, &mut edges),
            "rust" => resolve_rust(&repo, &file.path, facts, &mut edges),
            "go" => resolve_go(&repo, &go, &file.path, facts, &mut edges),
            "java" => resolve_java(&repo, &file.path, facts, &mut edges),
            "php" => resolve_php(&repo, &file.path, facts, &mut edges),
            "csharp" => resolve_csharp(&repo, &file.path, facts, &mut edges),
            "ruby" => resolve_ruby(&repo, &file.path, facts, &mut edges),
            "c" | "cpp" | "objc" => resolve_cpp(&repo, &file.path, facts, &mut edges),
            _ => (),
        }
    }
    edges.finish()
}
