use serde::Serialize;
use std::path::Path;
use tree_sitter_language::LanguageFn;

#[derive(Serialize)]
pub struct Language {
    pub id: &'static str,
    pub extensions: &'static [&'static str],
    pub filenames: &'static [&'static str],
    #[serde(skip)]
    pub grammar: LanguageFn,
    #[serde(skip)]
    pub package: &'static str,
    #[serde(skip)]
    pub revision: u32,
}

macro_rules! registry {
    ($($id:literal [$($ext:literal),*] [$($file:literal),*] $grammar:ident $(::$mode:ident)? $revision:literal;)*) => {
        pub static ALL: &[Language] = &[$(Language {
            id:$id,extensions:&[$($ext),*],filenames:&[$($file),*],
            grammar:registry!(@grammar $grammar $(::$mode)?),
            package:stringify!($grammar),revision:$revision,
        }),*];
    };
    (@grammar $grammar:ident) => {$grammar::LANGUAGE};
    (@grammar $grammar:ident::$mode:ident) => {$grammar::$mode};
}

registry! {
    "rust" ["rs"] [] tree_sitter_rust 2;
    "javascript" ["js","jsx","mjs","cjs"] [] tree_sitter_javascript 2;
    "typescript" ["ts","mts","cts"] [] tree_sitter_typescript::LANGUAGE_TYPESCRIPT 2;
    "tsx" ["tsx"] [] tree_sitter_typescript::LANGUAGE_TSX 2;
    "python" ["py","pyi","pyw"] [] tree_sitter_python 1;
    "go" ["go"] [] tree_sitter_go 1;
    "java" ["java"] [] tree_sitter_java 1;
    "c" ["c","h"] [] tree_sitter_c 1;
    "cpp" ["cpp","cc","cxx","hpp","hh","hxx","C","H"] [] tree_sitter_cpp 1;
    "csharp" ["cs"] [] tree_sitter_c_sharp 1;
    "php" ["php","phtml"] [] tree_sitter_php::LANGUAGE_PHP 1;
    "ruby" ["rb","rake","gemspec"] ["Gemfile","Rakefile"] tree_sitter_ruby 1;
    "bash" ["bash","sh"] [".bashrc",".bash_profile"] tree_sitter_bash 1;
    "kotlin" ["kt","kts"] [] tree_sitter_kotlin_ng 1;
    "swift" ["swift"] [] tree_sitter_swift 1;
    "dart" ["dart"] [] tree_sitter_dart 1;
    "lua" ["lua"] [] tree_sitter_lua 1;
    "zig" ["zig"] [] tree_sitter_zig 1;
    "elixir" ["ex","exs"] [] tree_sitter_elixir 1;
    "scala" ["scala","sc"] [] tree_sitter_scala 1;
    "haskell" ["hs"] [] tree_sitter_haskell 1;
    "ocaml" ["ml"] [] tree_sitter_ocaml::LANGUAGE_OCAML 1;
    "ocaml-interface" ["mli"] [] tree_sitter_ocaml::LANGUAGE_OCAML_INTERFACE 1;
    "erlang" ["erl","hrl"] [] tree_sitter_erlang 1;
    "julia" ["jl"] [] tree_sitter_julia 1;
    "r" ["R","r"] [] tree_sitter_r 1;
    "objc" ["m","mm"] [] tree_sitter_objc 1;
    "powershell" ["ps1","psm1"] [] tree_sitter_powershell 1;
    "solidity" ["sol"] [] tree_sitter_solidity 1;
    "clojure" ["clj","cljs","cljc"] [] tree_sitter_clojure_orchard 1;
    "fsharp" ["fs","fsx"] [] tree_sitter_fsharp::LANGUAGE_FSHARP 1;
    "perl" ["pl","pm"] [] tree_sitter_perl 1;
    "gleam" ["gleam"] [] tree_sitter_gleam 1;
    "vue" ["vue"] [] tree_sitter_html 1;
    "svelte" ["svelte"] [] tree_sitter_html 1;
    "astro" ["astro"] [] tree_sitter_html 1;
    "html" ["html","htm"] [] tree_sitter_html 1;
    "css" ["css"] [] tree_sitter_css 1;
    "scss" ["scss"] [] tree_sitter_scss_modern 1;
    "graphql" ["graphql","gql"] [] tree_sitter_graphql 1;
    "sql" ["sql"] [] tree_sitter_sequel 1;
    "prisma" ["prisma"] [] tree_sitter_prisma_io 1;
    "protobuf" ["proto"] [] tree_sitter_proto 1;
    "hcl" ["hcl","tf","tfvars"] [] tree_sitter_hcl 1;
    "dockerfile" ["dockerfile"] ["Dockerfile","Containerfile"] tree_sitter_containerfile 1;
    "make" ["mk"] ["Makefile","makefile","GNUmakefile"] tree_sitter_make 1;
    "yaml" ["yaml","yml"] [] tree_sitter_yaml 1;
    "toml" ["toml"] [] tree_sitter_toml_ng 1;
    "json" ["json"] [] tree_sitter_json 1;
    "nix" ["nix"] [] tree_sitter_nix 1;
    "cmake" ["cmake"] ["CMakeLists.txt"] tree_sitter_cmake 1;
    "markdown" ["md","markdown"] [] tree_sitter_md 1;
    "mdx" ["mdx"] [] tree_sitter_md 1;
}

pub fn get(id: &str) -> Option<&'static Language> {
    ALL.iter().find(|lang| lang.id == id)
}

pub fn validate(ids: &[String]) -> anyhow::Result<()> {
    for id in ids {
        anyhow::ensure!(
            get(id).is_some(),
            "Unknown language '{id}'; run codebot languages"
        );
    }
    Ok(())
}

impl Language {
    fn version(&self) -> String {
        let crate_name = self.package.replace('_', "-");
        let prefix = format!("name = \"{crate_name}\"\nversion = \"");
        let version = include_str!("../Cargo.lock")
            .split_once(&prefix)
            .expect("locked grammar")
            .1
            .split('"')
            .next()
            .unwrap();
        format!("{}:{version}:{}", self.id, self.revision)
    }

    pub fn cache_namespace(&self) -> String {
        let mut key = self.version();
        key.push_str(":extract");
        key.push_str(&crate::INDEX_EXTRACTION_VERSION.to_string());
        if matches!(self.id, "vue" | "svelte" | "astro" | "html") {
            for id in ["javascript", "typescript", "tsx", "css", "scss"] {
                key.push_str(&get(id).unwrap().version());
            }
        }
        blake3::hash(key.as_bytes()).to_hex().to_string()
    }
}

pub fn detect(path: &Path) -> Option<&'static Language> {
    let file = path.file_name()?.to_str()?;
    if file.starts_with("Dockerfile.") {
        return get("dockerfile");
    }
    ALL.iter()
        .find(|lang| lang.filenames.contains(&file))
        .or_else(|| {
            let ext = path.extension()?.to_str()?;
            ALL.iter().find(|lang| lang.extensions.contains(&ext))
        })
}

pub fn shebang(bytes: &[u8]) -> Option<&'static Language> {
    let first = bytes.strip_prefix(b"#!")?.split(|b| *b == b'\n').next()?;
    let mut words = std::str::from_utf8(first).ok()?.split_whitespace();
    let executable = words.next()?.rsplit('/').next()?;
    let cmd = if executable == "env" {
        words.find(|word| !word.starts_with('-') && !word.contains('='))?
    } else {
        executable
    };
    let cmd = cmd.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    get(match cmd {
        "sh" | "bash" | "dash" => "bash",
        "node" | "nodejs" => "javascript",
        "pwsh" => "powershell",
        "Rscript" => "r",
        "python" | "ruby" | "perl" | "lua" | "php" | "julia" | "elixir" => cmd,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_and_embedded_ranges() {
        let mut parser = crate::extract::Parsers::default();
        for (id, src, kind, name, owner, line) in [
            (
                "rust",
                "impl Widget {\n fn draw(&self) {} }",
                "method",
                "draw",
                Some("Widget"),
                2,
            ),
            (
                "go",
                "package app\nfunc (w *Widget) draw() {}",
                "method",
                "draw",
                Some("Widget"),
                2,
            ),
            (
                "python",
                "class Widget:\n    def draw(self): pass",
                "method",
                "draw",
                Some("Widget"),
                2,
            ),
            (
                "typescript",
                "namespace UI { class Widget { draw() {} } }",
                "method",
                "draw",
                Some("UI.Widget"),
                1,
            ),
            (
                "astro",
                "---\nexport function draw() {}\n---",
                "function",
                "draw",
                None,
                2,
            ),
            (
                "vue",
                "<template/>\n<script setup lang=\"ts\">\n defineProps<{ color: string }>()\n</script>",
                "property",
                "color",
                None,
                3,
            ),
            (
                "svelte",
                "<script>\nexport let color;\n</script>",
                "variable",
                "color",
                None,
                2,
            ),
            (
                "html",
                "<script>customElements.define('my-button', Button)</script>",
                "component",
                "my-button",
                None,
                1,
            ),
            (
                "html",
                "<style>\n.button {color: red;}\n</style>",
                "selector",
                ".button",
                None,
                2,
            ),
        ] {
            let result = parser.extract(get(id).unwrap(), src).unwrap();
            assert!(
                result.iter().any(|s| s.kind == kind
                    && s.name == name
                    && s.parent.as_deref() == owner
                    && s.start == line),
                "{id}: {result:?}"
            );
        }
    }
    #[test]
    fn python_imports_capture_modules_and_imported_symbols() {
        let mut parser = crate::extract::Parsers::default();
        parser
            .extract(
                get("python").unwrap(),
                "import os\nimport pkg.utils as utils\nfrom pkg.crypto import verify_credentials, make_token as make\nfrom .local import helper\n",
            )
            .unwrap();
        for (specifier, leaf, alias) in [
            ("os", "", ""),
            ("pkg.utils", "", "utils"),
            ("pkg.crypto", "verify_credentials", ""),
            ("pkg.crypto", "make_token", "make"),
            (".local", "helper", ""),
        ] {
            assert!(
                parser.facts.iter().any(|fact| fact.kind == "import"
                    && fact.specifier == specifier
                    && fact.leaf == leaf
                    && fact.alias == alias),
                "{specifier} {leaf} {alias}: {:?}",
                parser.facts
            );
        }
    }

    #[test]
    fn fixtures() {
        let mut parsers = crate::extract::Parsers::default();
        let mut seen = std::collections::HashSet::new();
        for line in include_str!("../fixtures/languages.tsv").lines() {
            let (path, src) = line.split_once('\t').unwrap();
            let src = src.replace("\\n", "\n").replace("\\t", "\t");
            let lang = detect(Path::new(path)).unwrap();
            assert!(!lang.cache_namespace().is_empty());
            let symbols = parsers.extract(lang, &src).unwrap();
            if matches!(lang.id, "r" | "dart") {
                assert_eq!(
                    symbols
                        .iter()
                        .filter(|s| matches!(s.kind, "method" | "function"))
                        .count(),
                    1
                );
            }
            assert!(
                symbols
                    .iter()
                    .any(|s| s.name.to_lowercase().contains("widget")),
                "{} {:?}",
                path,
                symbols
            );
            assert!(symbols.iter().all(|s| s.start >= 1 && s.end >= s.start));
            seen.insert(lang.id);
        }
        assert_eq!(seen.len(), ALL.len());
    }
}
