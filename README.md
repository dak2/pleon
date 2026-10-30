<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/pleon-lockup-dark.svg">
    <img src="docs/assets/pleon-lockup-light.svg" alt="Pleon" height="64">
  </picture>
</h1>

Pleon is an ahead-of-time compiler that turns RBS-typed Ruby into native executables.

> Pleon is short for pleonaste, a black spinel: the same crystal structure as spinel, darkened by iron. Here the iron is the types.

Design document: [design and roadmap](docs/design.md).

## Status

Pre-alpha. **Pleon cannot compile any Ruby yet.**

What exists today:

| Area | State |
| --- | --- |
| CLI | `build`, `run` and `check` parse their arguments, print `not implemented yet` and exit with status 2 |
| Parsing | Prism parses a file; syntax errors are reported as `path:line:col` diagnostics. Columns count characters, and Prism warnings are not reported |
| Type checking | Types the M0 subset with built-in `Integer#+ - *` and `Kernel#puts`; no RBS yet. Produces the type table and call resolutions |
| Closed-world checks | Rejects anything outside the M0 subset (Integer literals, `+ - *`, parentheses, `puts`) and name-based C2–C6 calls (`eval`, `define_method`, `load`, ...). C4 only rejects `send` without a Symbol literal. C2 matches names, so block-form `instance_eval` is rejected too |
| Types | Internal type representation and the rule that picks each type's run-time representation |
| MIR | Lowered from the AST and type table, with a text printer and a validator. No optimization passes |
| Code generation | MIR → LLVM (`-O0`, or `-O3` with `--release`) → object file, plus the `main` glue object. Tested on hand-built MIR and on lowered `tests/programs`, compared with their expected output |
| Linking | Runs `cc` (or `$CC`) on object files and the runtime. Tested the same way as code generation |
| Runtime | Three C-ABI functions: `pleon_rt_init`, `pleon_rt_puts_i64`, `pleon_rt_integer_overflow` |
| Incremental builds, packages | Not started |

Dependencies are `clap`, `inkwell` (LLVM) and `ruby-prism`.

## Goals

- **RBS is a verified contract.** Method bodies are type-checked against the `.rbs` declarations in `sig/`. Once a file passes, other files rely on its declarations alone and never look at its implementation.
- **Incremental builds.** Because `.rbs` files act as each file's interface, changing a method body recompiles only that file. Each `.rb` becomes one `.o`; type-check results and object files are cached separately in `.pleon-cache/`, not next to the sources.
- **Sound types, no run-time type checks.** Generated code trusts the checked types. Types are inferred inside method bodies only; `untyped` left in a declaration is a compile error. Run-time checks remain only for what types can't rule out, such as Integer overflow.
- **Predictable performance.** Pleon never silently falls back to a slow dynamic path.
- **LLVM inside, system linker outside.** `pleon` emits object files itself through LLVM, built into `pleon`; your system `cc` links them. Ruby-aware optimizations happen in Pleon's MIR first.
- **Same source runs on CRuby.** RBS does not change how CRuby runs your program, so the reference for correctness is "same output as CRuby".

Like Spinel, Pleon assumes a closed world. These are compile errors:

| Code | Rule |
| --- | --- |
| C1 | Classes, modules and methods are fixed at compile time |
| C2 | No `eval`, `instance_eval(String)`, `class_eval(String)` |
| C3 | No `define_method`, `remove_method`, `method_missing`, ... |
| C4 | `send` only with a Symbol literal |
| C5 | `require` is resolved at compile time; no `load` or `autoload` |
| C6 | Reflection is read-only (no `instance_variable_set`, ...) |

## Target example

This is what Pleon is meant to do. It does not work yet; [`examples/point`](examples/point) holds the sources.

```ruby
# lib/point.rb
class Point
  attr_reader :x, :y

  def initialize(x, y)
    @x = x
    @y = y
  end

  def dist2(other)
    dx = x - other.x
    dy = y - other.y
    dx * dx + dy * dy
  end
end

puts Point.new(3, 4).dist2(Point.new(0, 0))
```

```rbs
# sig/point.rbs
class Point
  attr_reader x: Integer
  attr_reader y: Integer

  def initialize: (Integer x, Integer y) -> void
  def dist2: (Point other) -> Integer
end
```

```console
$ pleon build lib/point.rb -o point
$ ./point
25
```

Pleon compiles the `.rb` sources and takes type declarations only from `.rbs` files; it does not read rbs-inline comments. To generate skeletons for untyped code, use `rbs prototype rb`; for rbs-inline annotations, run `rbs-inline` first.

## Commands (planned)

| Command | What it will do |
| --- | --- |
| `pleon build [ENTRY] [-o OUT] [--release]` | Type-check, compile with LLVM (`-O3` with `--release`), link an executable |
| `pleon run [ENTRY] [-- ARGS...]` | Build, then run |
| `pleon check [ENTRY]` | Type-check only |

`ENTRY` defaults to `entry` in `pleon.toml`. Nothing reads that file yet.

## How It Works

This is the planned pipeline. None of these stages run yet; see [Status](#status).

```
Ruby (.rb) + RBS (sig/*.rbs)
    |
    v
parse (Prism)          Parse each .rb file with the ruby-prism crate.
    |                  Load RBS declarations from sig/ and core/*.rbs.
    v
front                  Follow the require graph at compile time and reject
    |                  closed-world violations (C1-C6) (src/front.rs).
    v
check                  Type-check each method body against the RBS
    |                  declarations only, never other files' code
    |                  (src/check.rs). Produces a type table keyed by
    |                  Prism node IDs: types, resolved calls, narrowings.
    v
HIR -> MIR             Build HIR from the AST plus the type table, lower to
    |                  MIR: typed SSA with block arguments (src/mir.rs).
    |                  Dispatch, boxing and overflow checks become explicit;
    |                  Ruby-level optimizations run here.
    v
codegen                Translate MIR to LLVM IR and emit one object file
    |                  per .rb file (src/codegen.rs).
    v
Object files (.o)
    |
    v
cc                     System linker: the .o files plus the runtime
    |                  static library libpleon_runtime.a (src/link.rs).
    v
Native binary          Standalone executable; depends only on system C libraries
```

Each .rb file is a separate compilation unit. Because other files are seen only through their RBS declarations, changing a method body re-runs check and codegen for that file alone, then relinks.

- Ruby-level optimizations (block inlining, devirtualization, unboxing) run on MIR, because no backend can know that a value is a Ruby block or always an Integer.
- Run-time representation: `Integer` is `i64` (overflow raises), `Float` is `f64`, `bool` is `i8`, objects are pointers, `C | nil` is a nullable pointer, other unions and interfaces are 64-bit tagged values.
- Most of the core library (`Enumerable`, `Comparable`, ...) will be RBS-typed Ruby compiled by Pleon itself. Only GC, String/Array/Hash primitives, exceptions and I/O are in Rust.

## Installation

Not released. Prebuilt binaries are planned for a Homebrew tap and GitHub Releases. Using Pleon will not require Rust or an LLVM install (LLVM is linked into `pleon`); it links with your system `cc`.

## Development

Requires Rust 1.85 or later (edition 2024) and LLVM 23 with `LLVM_SYS_231_PREFIX` pointing at its install prefix. Homebrew's `llvm@23` is keg-only, so the variable is required there:

```console
$ export LLVM_SYS_231_PREFIX=$(brew --prefix llvm@23)
```

`MACOSX_DEPLOYMENT_TARGET` must be a numeric version (`11.0`) if set.

```console
$ cargo build
$ cargo test
$ cargo clippy --all-targets -- -D warnings
```

## License

MIT
