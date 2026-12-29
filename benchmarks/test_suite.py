"""Regression tests for benchmark output parsers."""

import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("benchmark_suite", Path(__file__).with_name("suite.py"))
suite = importlib.util.module_from_spec(spec)
spec.loader.exec_module(suite)


class ParseTaskCandidatesTest(unittest.TestCase):
    def test_codegraph_explore_uses_symbol_candidates_not_evidence_lines(self):
        output = """**Exploration: what happens when helper is invoked**

**Blast radius — what depends on these (update/verify before editing)**

- `helper` (app.ts:1) — 3 callers in `use.ts`, `app.ts`; no tests found within 3 caller hops

**`app.ts`** — helper(function), prepareRequest(function)

```typescript
1	export function helper() {
2	  return 'helper'
3	}
4	export function prepareRequest() {
5	  const value = helper()
6	  return { value, ready: true }
7	}
```

**`use.ts`** — useHelper(function), use.ts(file)

```typescript
1	import { helper } from './app'
2	export function useHelper() { return helper() }
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["app.ts:1", "app.ts:4", "use.ts:2"],
        )

    def test_codegraph_explore_infers_indented_python_methods(self):
        output = """**`src/requests/models.py`** — prepare(method), PreparedRequest(class)

```python
230	class PreparedRequest(RequestEncodingMixin, RequestHooksMixin):
231	    pass
351	    def prepare(
352	        self,
353	    ):
354	        pass
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["src/requests/models.py:351", "src/requests/models.py:230"],
        )


    def test_codegraph_explore_separates_same_named_methods(self):
        output = """**`src/requests/models.py`** — Request.prepare(method), PreparedRequest.prepare(method)

```python
230	class Request(RequestHooksMixin):
231	    pass
295	    def prepare(self):
296	        pass
313	class PreparedRequest(RequestHooksMixin):
314	    pass
351	    def prepare(
352	        self,
353	    ):
354	        pass
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["src/requests/models.py:295", "src/requests/models.py:351"],
        )

    def test_codegraph_explore_leaves_unqualified_duplicates_unresolved(self):
        output = """**`app.py`** — prepare(function), prepare(function)

```python
1	def prepare():
2	    pass
3	def prepare():
4	    pass
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), [])


    def test_codegraph_explore_drops_only_ambiguous_duplicate(self):
        output = """**`app.py`** — prepare(function), prepare(function)

```python
1	def prepare():
2	    pass
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), [])


    def test_codegraph_explore_omits_unmatched_qualified_duplicate(self):
        output = """**`app.py`** — Second.run(method), First.run(method)

```python
1	class First:
2	    pass
3	class Second:
4	    pass
9	    def run(self):
10	        pass
15	def run():
16	    pass
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.py:9"])


    def test_codegraph_explore_qualified_method_requires_owner_evidence(self):
        output = """**`app.py`** — First.run(method)

```python
1	class First:
2	    pass
9	def run():
10	    pass
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), [])

    def test_codegraph_explore_prefers_declaration_over_prior_call(self):
        output = """**`app.ts`** — helper(function)

```typescript
1	function useHelper() {
2	  return helper()
3	}
4	export function helper() {
5	  return true
6	}
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:4"])

    def test_codegraph_explore_distinguishes_method_from_same_named_function(self):
        output = """**`dep.ts`** — track(method), track(function)

```typescript
1	export function track() {
2	  return null
3	}
4	class Dep {
5	  track() {
6	    return true
7	  }
8	}
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["dep.ts:5", "dep.ts:1"],
        )

    def test_codegraph_explore_parses_focused_heading_symbols(self):
        output = """**`dir.rs`** — matched, Ignore · focused (the methods you named in full, the rest as signatures — codegraph_explore a signature by name for its body; do NOT Read)

```rust
1	impl Ignore {
2	    fn matched(&self) -> bool {
3	        true
4	    }
5	}
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["dir.rs:2"])

    def test_codegraph_explore_matches_typed_arrow_function(self):
        output = """**`transformElement.ts`** — transformElement(function)

```typescript
73	export const transformElement: NodeTransform = (node, context) => {
74	  return undefined
75	}
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["transformElement.ts:73"],
        )

    def test_codegraph_explore_rejects_nested_callback_as_variable_definition(self):
        output = """**`app.ts`** — build(function)

```typescript
1	const build = (items).map((item) => item.id)
2	export const build: (item) => string = (item) => item.id
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:2"])

    def test_codegraph_explore_matches_multiline_generic_arrow_function(self):
        output = """**`general.ts`** — hasOwn(function), toReactive(function)

```typescript
34	export const hasOwn = (
35	  val: object,
36	  key: string | symbol,
37	): key is keyof typeof val => hasOwnProperty.call(val, key)
421	export const toReactive = <T extends unknown>(value: T): T =>
422	  isObject(value) ? reactive(value) : value
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["general.ts:34", "general.ts:421"],
        )

    def test_codegraph_explore_ignores_commented_arrow_definition(self):
        output = """**`app.ts`** — build(function)

```typescript
1	/*
2	const build =
3	  (item) => item.legacyId
4	*/
5	export const build = (item) => item.id
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:5"])

    def test_codegraph_explore_matches_arrow_with_regex_and_parameter_comment(self):
        output = """**`app.ts`** — build(function), helper(function)

```typescript
1	export const build = (pattern = /[)]/) => pattern.source
2	export const helper = (item /* ) */) => item.id
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["app.ts:1", "app.ts:2"],
        )

    def test_codegraph_explore_matches_async_parameter_arrow(self):
        output = """**`app.ts`** — build(function)

```typescript
1	export const build = async => async.id
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:1"])

    def test_codegraph_explore_returned_regex_does_not_hide_arrow(self):
        output = """**`app.ts`** — build(function)

```typescript
1	function pattern() { return /[/*]/ }
2	export const build = (x) => x
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:2"])

    def test_codegraph_explore_string_assignment_does_not_hide_arrow(self):
        output = """**`app.ts`** — build(function)

```typescript
1	const build = "label"
2	function other() {}
3	const build = (x) => x
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:3"])

    def test_codegraph_explore_regex_assignment_does_not_hide_arrow(self):
        output = """**`app.ts`** — build(function)

```typescript
1	const build = /label/
2	function other() {}
3	const build = (x) => x
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:3"])

    def test_codegraph_explore_matches_wrapped_multiplication_default(self):
        output = """**`app.ts`** — build(function)

```typescript
1	export const build = (value = (Math.PI
2	  * 180)) => value
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["app.ts:1"])

    def test_codegraph_explore_go_and_rust_raw_strings_do_not_hide_definitions(self):
        go_output = """**`main.go`** — Build(function)

```go
1	var pattern = `\\`
2	func Build() {}
```
"""
        rust_output = """**`main.rs`** — build(function)

```rust
1	const LABEL: &str = r#"Quote: " /*"#;
2	fn build() {}
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", go_output), ["main.go:2"])
        self.assertEqual(suite.parse_task_candidates("codegraph", rust_output), ["main.rs:2"])

    def test_codegraph_explore_ignores_documented_example_definitions(self):
        rust_output = """**`main.rs`** — build(function)

```rust
10	/// fn build() {}
12	fn build() {}
```
"""
        go_output = """**`main.go`** — Build(function)

```go
10	// func Build() {}
12	func Build() {}
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", rust_output), ["main.rs:12"])
        self.assertEqual(suite.parse_task_candidates("codegraph", go_output), ["main.go:12"])

    def test_codegraph_explore_matches_modified_declarations(self):
        output = """**`app.ts`** — markdown(function), Service(class)

```typescript
1	export default function markdown() {}
2	export default abstract class Service {}
```
"""
        rust_output = """**`main.rs`** — build(function)

```rust
1	pub const fn build() {}
```
"""
        self.assertEqual(
            suite.parse_task_candidates("codegraph", output),
            ["app.ts:1", "app.ts:2"],
        )
        self.assertEqual(suite.parse_task_candidates("codegraph", rust_output), ["main.rs:1"])

    def test_codegraph_explore_uses_explicit_go_receiver(self):
        output = """**`builder.go`** — Builder.Build(method)

```go
1	type Builder struct {
2	}
8	func (b *Builder) Build() {
9	}
```
"""
        self.assertEqual(suite.parse_task_candidates("codegraph", output), ["builder.go:8"])


if __name__ == "__main__":
    unittest.main()
