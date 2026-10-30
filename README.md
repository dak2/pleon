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

Pleo is being rewritten in C. The code on `main` is still an earlier Rust skeleton: a CLI whose `build`, `run` and `check` print `not implemented yet`, data types for the type table and MIR, and a three-function runtime. None of it parses Ruby, checks types or generates code. The first C pull request replaces it with a Makefile build that takes hand-built MIR through C emission and `cc` to an executable.

## Goals

- **RBS is a verified contract.** Nothing is compiled until it passes the RBS type checker. Method bodies are type-checked against the `.rbs` declarations in `sig/`. Once a file passes, other files rely on its declarations alone and never look at its implementation.
- **Incremental builds.** Because `.rbs` files act as each file's interface, changing a method body recompiles only that file. Each `.rb` becomes one `.c` and one `.o`; type-check results and object files are cached separately in `.pleo-cache/`, not next to the sources.
- **Sound types, no run-time type checks.** Generated code trusts the checked types. Types are inferred inside method bodies only; `untyped` left in a declaration is a compile error. Run-time checks remain only for what types can't rule out, such as Integer overflow.
- **Predictable performance.** Pleo never silently falls back to a slow dynamic path.
- **Written in C, emits C.** The compiler, type checker and runtime are C11. Generated C is compiled by your system `cc`; there is no Rust or LLVM.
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
| `pleo build [ENTRY] [-o OUT] [--release]` | Type-check, emit C, compile and link with `cc` |
| `pleo run [ENTRY] [-- ARGS...]` | Build, then run |
| `pleo check [ENTRY]` | Type-check only |

`ENTRY` defaults to `entry` in `pleo.toml`. Nothing reads that file yet.

## How It Works

This is the planned pipeline. None of these stages run yet; see [Status](#status).

```
Ruby (.rb) + RBS (sig/*.rbs)
    |
    v
parse                  Parse each .rb with Prism and each .rbs with the RBS
    |                  parser, both vendored C libraries.
    v
front                  Follow the require graph at compile time and reject
    |                  closed-world violations (C1-C6).
    v
rbs                    Build the RBS environment: name resolution, ancestors,
    |                  method definitions.
    v
check                  Type-check each method body against the RBS
    |                  declarations only, never other files' code.
    |                  Produces a type table keyed by Prism node IDs.
    v
MIR                    Typed SSA with block arguments. Dispatch, boxing and
    |                  overflow checks become explicit; Ruby-level
    |                  optimizations run here.
    v
emit                   Write one C file per .rb file.
    |
    v
cc -c                  System C compiler: one .o per .rb file.
    |
    v
cc                     Link the .o files, a generated glue unit and the
    |                  runtime library libpleo_runtime.a.
    v
Native binary          Standalone executable; depends only on system C libraries
```

Each .rb file is a separate compilation unit. Because other files are seen only through their RBS declarations, changing a method body re-runs check, emit and `cc` for that file alone, then relinks.

- Ruby-level optimizations (block inlining, devirtualization, unboxing) run on MIR, because `cc` cannot know that a value is a Ruby block or always an Integer. General optimizations are left to `cc`.
- Run-time representation: `Integer` is `int64_t` (overflow raises, via `__builtin_add_overflow` and friends), `Float` is `double`, `bool` is `bool`, objects are pointers to per-class structs, `C | nil` is a nullable pointer, other unions and interfaces are 64-bit tagged values.
- Emitted C carries `#line` directives, so debuggers and profilers show Ruby source lines.
- Most of the core library (`Enumerable`, `Comparable`, ...) will be RBS-typed Ruby compiled by Pleo itself. Only GC, String/Array/Hash primitives, exceptions and I/O are in C.

## Source layout (planned)

| Path | Responsibility |
| --- | --- |
| `src/main.c` | The `pleo` command |
| `src/front.c` | Source loading, require graph, closed-world checks |
| `src/rbs.c` | RBS environment: name resolution, ancestors, method definitions |
| `src/types.c` | Type representation, subtyping, class layout |
| `src/check.c` | Type checker; the type table |
| `src/mir.c` | MIR construction and optimizations |
| `src/emit.c` | MIR → C |
| `src/link.c` | Glue unit, `cc` invocation |
| `runtime/` | Runtime linked into every executable, built as `libpleo_runtime.a` |
| `vendor/` | Prism and the RBS parser |

## Roadmap

| Milestone | Goal |
| --- | --- |
| M0 | Vertical slice: `puts 1 + 2` becomes an executable on macOS arm64 and Linux x86_64 |
| M1 | Typed numeric subset: Integer / Float / bool / nil, methods, control flow |
| M2 | Objects and GC: classes, vtables, blocks, String / Array / Hash |
| M3 | Incremental builds and practical features: caching, exceptions, unions, generics |
| M4 | Packages and distribution: index, cross builds, Homebrew tap |

Parallel tracks: the RBS environment in C, and the type checker. See the [roadmap](docs/design.md#roadmap).

## Installation

Not released. Prebuilt binaries are planned for a Homebrew tap and GitHub Releases. Using Pleo requires only a C compiler (GCC or Clang); `pleo` calls `cc` (or `$CC`) itself.

## Development

Requires a C11 compiler (GCC or Clang) and `make`. Prism and the RBS parser are vendored, so there are no other dependencies.

```console
$ make
$ make test
$ make test SANITIZE=1   # ASan + UBSan
```

These targets arrive with the first C pull request. Until then `main` builds with `cargo build`.

## License

MIT
