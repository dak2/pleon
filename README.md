<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/pleo-dark.svg">
    <img src="docs/assets/pleo-light.svg" alt="Pleo" height="96">
  </picture>
</h1>

Pleo is an ahead-of-time compiler that turns RBS-typed Ruby into native executables.

> Pleo is short for pleonaste, a black spinel: the same crystal structure as spinel, darkened by iron. Here the iron is the types.

Design document: [design and roadmap](docs/design.md).

## Status

Pre-alpha. **Pleo cannot compile any Ruby yet.**

What exists today:

| Area | State |
| --- | --- |
| CLI | `build`, `run` and `check` parse their arguments, print `not implemented yet` and exit with status 2 |
| Parsing | Not started. Prism is not a dependency yet |
| Type checking | Only the data types for the result (type table, call resolutions, narrowings, diagnostics). No checker |
| Closed-world checks | A name-based list of forbidden calls (`eval`, `define_method`, `load`, ...). Not run on any source |
| Types | Internal type representation and the rule that picks each type's run-time representation |
| MIR | Instruction, block and function definitions. No construction from source, no optimization passes |
| Code generation | Symbol name mangling only. LLVM is not a dependency yet |
| Linking | A wrapper that runs `cc` (or `$CC`) on object files and the runtime. Nothing calls it yet |
| Runtime | Three C-ABI functions: `pleo_rt_init`, `pleo_rt_puts_i64`, `pleo_rt_integer_overflow` |
| Incremental builds, packages | Not started |

The only dependency is `clap`. `cargo test` runs 6 unit tests.

## Goals

- **RBS is a verified contract.** Method bodies are type-checked against the `.rbs` declarations in `sig/`. Once a file passes, other files rely on its declarations alone and never look at its implementation.
- **Incremental builds.** Because `.rbs` files act as each file's interface, changing a method body recompiles only that file. Each `.rb` becomes one `.o`; type-check results and object files are cached separately in `.pleo-cache/`, not next to the sources.
- **Sound types, no run-time type checks.** Generated code trusts the checked types. Types are inferred inside method bodies only; `untyped` left in a declaration is a compile error. Run-time checks remain only for what types can't rule out, such as Integer overflow.
- **Predictable performance.** Pleo never silently falls back to a slow dynamic path.
- **LLVM inside, system linker outside.** Like `rustc`, `pleo` bundles LLVM and emits object files itself; your system `cc` links them. No LLVM install needed.
- **Same source runs on CRuby.** RBS does not change how CRuby runs your program, so the reference for correctness is "same output as CRuby".

Like Spinel, Pleo assumes a closed world. These are compile errors:

| Code | Rule |
| --- | --- |
| C1 | Classes, modules and methods are fixed at compile time |
| C2 | No `eval`, `instance_eval(String)`, `class_eval(String)` |
| C3 | No `define_method`, `remove_method`, `method_missing`, ... |
| C4 | `send` only with a Symbol literal |
| C5 | `require` is resolved at compile time; no `load` or `autoload` |
| C6 | Reflection is read-only (no `instance_variable_set`, ...) |

## Target example

This is what Pleo is meant to do. It does not work yet; [`examples/point`](examples/point) holds the sources.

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
$ pleo build lib/point.rb -o point
$ ./point
25
```

Pleo compiles the `.rb` sources and takes type declarations only from `.rbs` files; it does not read rbs-inline comments. To generate skeletons for untyped code, use `rbs prototype rb`; for rbs-inline annotations, run `rbs-inline` first.

## Commands (planned)

| Command | What it will do |
| --- | --- |
| `pleo build [ENTRY] [-o OUT] [--release]` | Type-check, compile with LLVM, link an executable |
| `pleo run [ENTRY] [-- ARGS...]` | Build, then run |
| `pleo check [ENTRY]` | Type-check only |

`ENTRY` defaults to `entry` in `pleo.toml`. Nothing reads that file yet.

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
codegen                Translate MIR to LLVM IR through inkwell and emit
    |                  one object file per .rb file (src/codegen.rs).
    v
Object files (.o)
    |
    v
cc                     System linker: the .o files plus the runtime
    |                  static library libpleo_runtime.a (src/link.rs).
    v
Native binary          Standalone executable; depends only on system C libraries
```

Each .rb file is a separate compilation unit. Because other files are seen only through their RBS declarations, changing a method body re-runs check and codegen for that file alone, then relinks.

- Ruby-level optimizations (block inlining, devirtualization, unboxing) run on MIR, because LLVM cannot know that a value is a Ruby block or always an Integer.
- Run-time representation: `Integer` is `i64` (overflow raises), `Float` is `f64`, `bool` is `i8`, objects are pointers, `C | nil` is a nullable pointer, other unions and interfaces are 64-bit tagged values.
- Most of the core library (`Enumerable`, `Comparable`, ...) will be RBS-typed Ruby compiled by Pleo itself. Only GC, String/Array/Hash primitives, exceptions and I/O are in Rust.

## Source layout

One Cargo package. `src/main.rs` is the `pleo` command; the compiler is split into modules:

| File | Responsibility |
| --- | --- |
| `src/front.rs` | Source loading, require graph, closed-world checks |
| `src/types.rs` | Type representation, RBS conversion, class layout |
| `src/check.rs` | Interface to the type checker; the type table |
| `src/mir.rs` | HIR/MIR construction and optimizations |
| `src/codegen.rs` | MIR → LLVM IR → object files |
| `src/link.rs` | Linking through the system `cc` |
| `src/runtime.rs` | Runtime linked into every generated executable. Built as the package's library, `libpleo_runtime.a` |

## Roadmap

| Milestone | Goal |
| --- | --- |
| M0 | Vertical slice: `puts 1 + 2` becomes an executable on macOS arm64 and Linux x86_64 |
| M1 | Typed numeric subset: Integer / Float / bool / nil, methods, control flow |
| M2 | Objects and GC: classes, vtables, blocks, String / Array / Hash |
| M3 | Incremental builds and practical features: caching, exceptions, unions, generics |
| M4 | Packages and distribution: index, cross builds, Homebrew tap |

Parallel track: name/definition resolution in the upstream [`ruby-rbs`](https://github.com/ruby/rbs/tree/master/rust) crate.

## Installation

Not released. Prebuilt binaries are planned for a Homebrew tap and GitHub Releases. Using Pleo will not require Rust or LLVM; it links with your system `cc`.

## Development

Requires Rust 1.85 or later (edition 2024).

```console
$ cargo build
$ cargo test
$ cargo clippy --all-targets -- -D warnings
```

## License

MIT
