<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/pleon-lockup-dark.svg">
    <img src="docs/assets/pleon-lockup-light.svg" alt="Pleon" width="270">
  </picture>
</p>

# Pleon

Pleon is an ahead-of-time compiler that turns RBS-typed Ruby into native executables.

> Pleon is short for pleonaste, a black spinel: the same crystal structure as spinel, darkened by iron. Here the iron is the types.

Design document: [design and roadmap](docs/design.md).

## Status

Pre-alpha. M0 is done, and M1 has started: Pleon compiles programs of one or more files of Integer, Float, String, bool and `Array[T]` code with locals, `if`, `while`, top-level methods and classes with instance variables and single inheritance, typed by RBS, into a native executable.

```console
$ echo 'puts 1 + 2' > sum.rb
$ pleon run sum.rb
3
$ echo 'puts 4611686018427387903 * 4' > big.rb
$ pleon run big.rb
18446744073709551612
```

Integer grows into a Bignum as in CRuby. A core method that has no Bignum path yet is a compile error when it takes or gives an Integer.

What exists today:

| Area | State |
| --- | --- |
| CLI | `build [FILE] [-o OUT] [--release] [--emit mir\|llvm-ir]`, `run [FILE] [--release] [-- ARGS]`, `check [FILE]`. Exit 1 on compile and usage errors (such as a missing file), 2 on internal errors; `run` passes through the program's status (128+N for signal N). `pleon.toml` `[package]` gives the default `entry`, the `sig` directory and the executable `name`; `[dependencies]` and unknown keys are errors |
| Parsing | Prism parses each file; leading `require_relative "path"` lines form the require graph (missing files and cycles are errors), and files initialize in dependency order. Syntax errors are reported as `path:line:col` diagnostics. Columns count characters, and Prism warnings are not reported |
| Type checking | Types the subset with built-in `Integer` and `Float` arithmetic and comparisons (mixed operands give a Float, as in Ruby; mixed comparisons are exact), `Integer#to_s to_f abs even? odd? zero? succ next pred`, Integer bit operators `& | ^ ~ << >>`, `Integer#[]` (the bit at an index, as in Ruby for every index), `Float#to_s to_i floor ceil round abs`, `Math.sqrt`, `Math::PI`, `Math::E`, `String#+ == != length +@ -@ freeze frozen? dup`, `String#<<` with a String or an Integer codepoint (raising FrozenError on a frozen String), `String#[]` with an Integer (giving `String?`, counting from the end when negative, nil outside the string) or a start and length (by character, `String?`), `bytesize`, `getbyte` (`Integer?`), `setbyte`, `bytes`, `b` (a BINARY copy; `Integer#chr` gives one at 128 and above), `*`, `<=> < <= > >=` (by bytes; equal bytes in different encodings differ, `<=>` giving -1 for the BINARY side and 1 for the other, and `==` false), `include?`, `index(str[, start])` (`Integer?`), `split(str)` (awk-style for `" "`, dropping trailing empty fields), `strip lstrip rstrip`, `gsub(str, str)` (a String pattern; the replacement reads `` \0 \& \` \' \\ `` as CRuby does, `\1`-`\9` expand to empty, and `\k<name>` raises IndexError), `to_i`, `start_with? end_with?`, `Symbol` (literals, `== != to_s length size`; equal symbols are one static object, so `==` compares addresses; RBS `:a | :b` types a value as one of those literals: a literal outside the set, or any other literal type, is an error, `==`, `!=` and `case`/`when` narrow it, a comparison or `when` that leaves nothing (`never`) is an error, and a `case` that covers every member needs no `else`; it takes what `Symbol` takes, an Array or Hash literal fits where it is an element or key, `send` takes it only as a literal or a local of a literal type, and assigning it to a `Symbol` local widens to `Symbol`), `bool` (`== !=`), `Hash[K, V]` with Integer, Symbol or String keys (literals, `[]` giving `V?`, `[]=`, `fetch` with or without a default, `key?`, `delete`, `size`, `empty?`, `keys`, `values`, `each`, `each_key`, `each_value`; V may be a union such as `String?`), `Range[Integer]` (`a..b` and `a...b` with Integer ends, `each`, `step`, `map`, `select`, `include?`, `first`, `last`, `size`, `sum`, `to_a`, `exclude_end?`, and `when a..b` on an Integer; a literal range that is only iterated or asked is never allocated), `Array[T]` (literals, `Array.new(n, value)`, `Array.new(n) { |i| ... }`, `fetch`, `<<`, `push`, `size`, `length`, `empty?`, `[]=`, `clear`, `dup`, `reverse`, `rotate!`, `fill(v)`, `concat`, `replace`, `+`, `*`, `include?`, `count`, `sum`, `any? all? none? find_index sort_by`, `join` (of Integers, Floats, Strings and the like), `a[i, n]`, `slice(i, n)`, `slice!(i, n)` and `a[i, n] = array`, and `[]`, `first`, `last`, `pop` giving `T?`; the methods past `[]=` are written in Ruby and compiled with the program, `sum` without a block takes only `Array[Integer]`, and `a[i, n] = array` pads with nil past the end like `[]=` but raises IndexError for an empty `array` on an empty Array, where Ruby pads with nils; elements may be Floats or unions such as `Integer?`; since no union holds a Float, `[]`, `first`, `last` and `pop` on `Array[Float]`, and `[]` and `delete` on a Hash of Floats, raise IndexError or KeyError where Ruby gives nil; a block that takes apart an `Array[Array[Float]]` element with more parameters than the inner Array has raises IndexError for a parameter the block uses, where Ruby gives it nil), lambdas (`->(x) { ... }` typed by an RBS proc type such as `^(Integer) -> Integer` from the parameter, return type, instance variable or a `#:` annotation it flows into, called with `call`, `.()` or `[]`; a lambda without parameters may take its return type from its body; locals it captures are shared with their scope, as in Ruby, and a local a lambda assigns is never narrowed), `recv.method(:name)` (and `method(:name)`, also as `&method(:name)`) gives a Proc of the RBS signature of a method this program defines, with no block, optional, keyword or generic parameters, with no `Method#call` frame in backtraces; `[]` on an `Array[T] | ^(Integer) -> U` calls the Proc outside the Array, where Ruby gives nil, so an index outside the Array raises IndexError; `[nil] * n` takes the declared Array type, with holes that read as nil, when the element type excludes nil; and `Kernel#puts`. `[]=` past the end pads with nil as in Ruby; a padded element of an `Array[T]` reads as nil through `[]`, `first`, `last`, `pop`, `shift`, `==`, `p` and `puts`, and raises TypeError where a `T` is required (`each`, `map`, `select`, `fetch`, `sort_by`, patterns, `Array[Float]` reads). `a[i] += x` and other operators on an Array or Hash element read it like `fetch`, so a missing one raises IndexError or KeyError, where Ruby calls the operator on nil. `a[i]` or `h[k]` used directly as the receiver or operand of a call that nil lacks, as in `a[i] + 1` or `1 + h[k]`, has the element type: a missing element raises what Ruby raises on the nil (NoMethodError, TypeError or ArgumentError), or IndexError or KeyError where Ruby would go on, as in `a[i] | 1`, an argument to a method that takes the element type, or a user-defined operator. `a.first`, `a.last` and `a[i, n]` read the same way (`a.first + 1` raises NoMethodError), except that a method nil has is still called on `T?`; where CRuby goes on, they raise IndexError, or TypeError as the argument of a built-in method or for a padded element. `a[i] + 1` is still an error when the element type holds nil itself. With an element type without nil, `a[e % a.size]` (or `a.length`) on a local or constant `a`, where `e` is built from Integer literals, Integer locals, constants, instance variables and Integer operators, is always inside `a`, so it has the element type; an Array padded with nil by `[]=` is the exception, where it raises TypeError and Ruby gives nil. An `a[i]` where exactly the element type is expected (an element of an Array literal or the value of a `map` or `Array.new` block, including through `?:` and `if`, when the Array wanted is a declared `Array[T]` without nil) reads like `fetch` too, so a missing element raises IndexError where Ruby stores nil; with no such declared type, as in `ys = [a[0], a[5]]`, the result is an `Array[T?]` as in Ruby, and `#: Array[T]` opts in. `next` values, `Array.new(n, a[i])` and Hash literal values are not covered. `x == y` and `x != y` on `x: T?`, with `T` an Integer or String, give false and true while `x` is nil. `==` and `!=` on an `Array[T]` or `Array[T]?` compare nil on either side as CRuby does. A top-level constant such as `N = 10` is assigned once by a top-level statement and read in top-level code and its blocks, where it acts like a local and narrows like one; a method can read one assigned an Integer, Float or bool literal, or Integer `+ - *` of such constants, before any top-level code that calls a method, and gets it as an immediate, or one assigned `C.new(...)`, which it reads from a slot and which raises NameError until the assignment has run, as in Ruby; a class or module body may assign an Integer, Float or bool literal, Integer `+ - *` of such constants, or an Array of literals before any code the body runs, and that body's `def`s read it by its bare name; a constant whose type a class or module declares in RBS (`NAME: T`) may hold any value of that type, is assigned in that body (also by `A, B = ...`, where an element missing from an Array raises IndexError instead of giving nil to a non-nil type), and is read or changed from anywhere by its name, or as `C::NAME`; other statements in a class or module body, such as calls to its `def self.` methods, run once where the body is, with the class as `self` (a bare call resolves to a singleton method), after every `self.@x` they may reach is assigned; lambdas and other method reads of constants are not supported yet, and a constant is not shared between files, so reading one assigned in a required file, or assigning the same name in two files, is an error. An empty `[]` or `{}` takes its type from the parameter, instance variable, return type or local it is assigned to, or from an rbs-inline annotation such as `x = [] #: Array[Integer]`. Top-level `def`s are checked against `class Object` declarations in `sig/*.rbs`, and a class's `def`s against its `class` declaration (Integer, String, bool, nil, `Array[T]`, declared classes and void; required, optional (`?T x`) and keyword (`k: T`, `?k: T`) parameters, whose defaults run in the callee when the caller leaves them out, plus a required block such as `{ (Integer) -> void }` that `yield` calls, or `blk.call(...)` with a `&blk` parameter, which can also pass the block on as `&blk` or `&` but not keep it; each call in the method's own file inlines it with its block, so recursion through blocks is an error; a call from another file passes the block as a closure, so the block is `{ ... }` outside a class or module, or `&f`, and cannot `break` or `return` yet). A call may pass a lambda with `&f`, whose parameters must match what is yielded, or a method with `&:name`; `untyped` is an error. Instance variables come from `@x: T` and `attr_*` declarations; an instance variable of a type without nil that `initialize` does not assign on every path (or that has no `initialize`) is read as unassigned, as in Ruby, but where Ruby gives nil it raises: NoMethodError when it is the receiver of a method call (`@n += 1`, `@n.foo`), otherwise TypeError, as in `"#{@n}"`, `@n == 0`, `!@b`, `@b ? a : b`, a plain argument or a return value; and `private`/`public` must match the RBS. `class B < A` must match the RBS superclass; a subclass inherits its parent's instance variables and methods, an instance of `B` fits where `A` is wanted, an override must be declared like the method it overrides, and `super` / `super(...)` call the superclass's method (`initialize` must assign the class's own instance variables before `super`). `is_a?` also tests subclasses. A `module` of `def`s can be included in a class with `include`, in the RBS order; lookup tries the class, then its modules (the last included first), then the superclass, and an includer fits where the module is wanted; `super` follows the same order, and is not supported inside a module method yet. A call on a union of classes, such as `Cat | Dog`, branches on the class ID; each member must declare the method alike. A method declared with type parameters, such as `def first_or: [T] (Array[T] items, T fallback) -> T`, is checked once with `T` as an unknown type, so its body can only pass `T` values along; each call infers `T` from its arguments, and every set of type arguments gets its own compiled copy (no bounds, `T?`, blocks or overrides yet). A top-level RBS `type name = T` alias without type parameters stands for `T` wherever a type is written. An RBS `interface _I` of methods is a type that every class declaring those methods alike fits, with no `include`; a call on it goes through a table indexed by class ID. Conditions must be `bool`. `x || y` with `x: T?`, where `T` is not bool, gives `x` as `T`, or `y` while `x` is nil, as in `ARGV[0] || 10`. `ARGV` is an `Array[String]`, and `Integer(x)` takes an Integer, a String (raising ArgumentError on what CRuby rejects) or a union of the two. A local keeps one type, and reading one not assigned on every path is an error. Produces the type table and call resolutions. `Fiber[Y]` types a fiber that yields `Y`; `Fiber.new { }` (a declared or annotated `Fiber[Y]` supplies `Y`), `Fiber#resume` and `Fiber.yield [value]` run the block on a stack of its own, and a resume of a finished fiber raises `FiberError`. One `Y` serves the whole program (every `Fiber.yield` takes it), and `Fiber.new`, `resume` and `Fiber.yield` take no arguments (`Fiber.yield` takes at most one value); `alive?` and the other `Fiber` methods are not supported |
| Closed-world checks | Rejects anything outside the subset (Integer, Float, String and interpolated String literals (a part may be nil or a nilable Integer, String, Symbol or class instance, which writes nothing for nil, as `nil.to_s` is `""`), `true`/`false`/`nil` literals, Array literals without splats, `+ - * / %`, comparisons, `! && \|\|`, locals, parentheses holding one or more statements (`(a; b)` gives `b`), `if`/`unless`/`while`/`until`, `case`/`when` on Integer, Float and String values or bare conditions, top-level `def` and `return`, `puts`, top-level `class` (with an optional superclass) holding `def`, `super`, `attr_reader`/`attr_writer`/`attr_accessor`, `private` and `public`, instance variables, `self`, `Foo.new`, blocks on `times`/`upto`/`each`/`each_with_index`/`map`/`select` and on methods declared with one, `yield`, `next`, `break`) and name-based C2–C6 calls (`eval`, `define_method`, `load`, ...). C4 only rejects `send` without a Symbol literal or a local of a Symbol literal type. C2 matches names, so block-form `instance_eval` is rejected too |
| Types | Internal type representation and the rule that picks each type's run-time representation |
| MIR | Lowered from the AST and type table, with a text printer and a validator. A call goes through a vtable only when some subclass of the receiver's class overrides the method; otherwise it is direct. No optimization passes |
| Code generation | MIR → LLVM (`-O0`, or `-O3` with `--release`) → one object file per `.rb`, plus the glue object whose `main` initializes files in require order and which holds the vtables (one per overridden method, indexed by class ID). Files call each other's methods through their RBS declarations; a method or class used while loading must come from a file loaded earlier. Tested on hand-built MIR and on lowered `tests/programs`, compared with their expected output |
| Linking | Runs `cc` (or `$CC`) on object files and the runtime. Tested the same way as code generation |
| Runtime | Object header, growable `Array` (one 8-byte slot per element) and mutable UTF-8 `String` (a literal is a static frozen object wherever a use only reads it, and otherwise a new String sharing its bytes until the first write, as `# frozen_string_literal` or its absence says; `Hash#[]=` keeps a frozen copy of an unfrozen String key). Objects, arrays and strings are reclaimed by a precise, non-moving mark-sweep GC: each generated function that holds pointers across a call that may collect keeps them in one shadow-stack frame, and runtime functions pin what they still read. `PLEON_GC_STRESS=1` collects on every allocation. C-ABI functions for startup, shutdown (flushes buffered stdout), `puts`, String operations, Bignum arithmetic, and raising on division by zero and `fetch` outside the array. An uncaught error prints CRuby's report to stderr and exits 1: `file:line:in 'Class#method': message (Class)` and the `from` lines of every call still running, with CRuby's labels for blocks, core iterators and required files. Each generated call is recorded with its static site table, and a raise walks the frame pointers above it and maps each return address to its call |
| Tests | `tests/programs` snapshots checked against CRuby 4.0 for stdout, stderr and exit status (except deliberate divergences, where only stdout up to the raise must agree) and run through `pleon run` in debug, `--release`, and `--release` under `PLEON_GC_STRESS=1`; diagnostic tests; MIR snapshots. CI on macOS arm64 and Linux x86_64 |
| Exceptions | `Exception` and CRuby's common subclasses come from ruby/rbs's core RBS (`vendor/rbs`, a submodule); user classes may inherit them. A core method Pleon does not implement yet is an error that shows its RBS signature. `raise "msg"`, `raise Klass`, `raise Klass, "msg"`, `raise obj` and `raise obj, "msg"` raise; bare `raise` re-raises `$!`. `begin`/`rescue`/`else`/`ensure`/`retry`, rescue modifiers and rescue in `def`, do-block and lambda bodies work as in Ruby, and runtime errors such as ZeroDivisionError are rescuable. `$!` is the exception being handled (`Exception?`), and a raise inside a handler records it as `cause`. `e.class` gives a class value with `name` and `==`. `message`, `to_s`, `backtrace` and `full_message(highlight:)` follow CRuby; a subclass may override `message` or `to_s`, and the uncaught report uses the override. `exit`, `exit!` and `abort` end the program as in Ruby. An uncaught error prints CRuby's report with its cause chain. A stack overflow prints CRuby's `stack level too deep (SystemStackError)` report and exits 1; it cannot be rescued yet |
| Incremental builds, packages | Not started |

Divergence: `include?`, `start_with?`, `end_with?`, `index`, `+`, `<<` and interpolation never raise `Encoding::CompatibilityError` for mixed non-ASCII UTF-8 and BINARY Strings; they compare or join bytes.

Dependencies are `clap`, `inkwell` (LLVM), `ruby-prism` and `ruby-rbs`.

## Goals

- **RBS is a verified contract.** Method bodies are type-checked against the `.rbs` declarations in `sig/`. Once a file passes, other files rely on its declarations alone and never look at its implementation.
- **Incremental builds.** Because `.rbs` files act as each file's interface, changing a method body recompiles only that file. Each `.rb` becomes one `.o`; type-check results and object files are cached separately in `.pleon-cache/`, not next to the sources.
- **Sound types, no run-time type checks.** Generated code trusts the checked types. Types are inferred inside method bodies only; `untyped` left in a declaration is a compile error. Run-time checks remain only for what types can't rule out, such as Integer overflow into a Bignum.
- **Predictable performance.** Pleon never silently falls back to a slow dynamic path.
- **LLVM inside, system linker outside.** `pleon` emits object files itself through LLVM, built into `pleon`; your system `cc` links them. Ruby-aware optimizations happen in Pleon's MIR first.
- **Same source runs on CRuby.** RBS does not change how CRuby runs your program, so the reference for correctness is "same output as CRuby".

Like Spinel, Pleon assumes a closed world. These are compile errors:

| Code | Rule |
| --- | --- |
| C1 | Classes, modules and methods are fixed at compile time |
| C2 | No `eval`, `instance_eval(String)`, `class_eval(String)` |
| C3 | No `define_method`, `remove_method`, `method_missing`, ... |
| C4 | `send` and `method` only with a Symbol literal, or a local whose RBS type lists Symbol literals (`:a \| :b`) |
| C5 | `require` is resolved at compile time; no `load` or `autoload` |
| C6 | Reflection is read-only (no `instance_variable_set`, ...) |

## Example

[`examples/point`](examples/point) holds these sources.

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
$ cd examples/point
$ pleon build lib/point.rb -o point
$ ./point
25
```

Pleon compiles the `.rb` sources and takes type declarations only from `.rbs` files; it does not read rbs-inline comments. To generate skeletons for untyped code, use `rbs prototype rb`; for rbs-inline annotations, run `rbs-inline` first.

## Commands

| Command | What it does |
| --- | --- |
| `pleon build ENTRY [-o OUT] [--release]` | Type-check, compile with LLVM (`-O3` with `--release`), link an executable (`OUT` defaults to the entry's file stem) |
| `pleon run ENTRY [--release] [-- ARGS...]` | Build into `.pleon-cache/`, then run |
| `pleon build ENTRY --emit mir\|llvm-ir [-o OUT] [--release]` | Write the unit's MIR (`.mir`) or LLVM IR (`.ll`, after `-O3` with `--release`) instead of an executable |
| `pleon check ENTRY` | Type-check only |

Without `ENTRY`, commands use `entry` from the nearest `pleon.toml`, and `build` names the executable after `name`.

## How It Works

This is the planned pipeline. M0 runs every stage for its subset, except RBS loading, the require graph and HIR; see [Status](#status).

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
- Run-time representation: `Integer` is a tagged word (fixnum, or a Bignum pointer), `Float` is `f64`, `bool` is `i8`, objects are pointers, `C | nil` is a nullable pointer, other unions and interfaces are 64-bit tagged values.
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
$ git submodule update --init
$ cargo build
$ cargo test
$ cargo clippy --all-targets -- -D warnings
```

To try a program, run [`examples/fizzbuzz`](examples/fizzbuzz) with the `pleon` you just built. It links each program with `libpleon_runtime.a` from its own directory, so run it from `target/debug/` (or `target/release/`):

```console
$ target/debug/pleon run examples/fizzbuzz/fizzbuzz.rb
1
2
Fizz
...
fib(30) = 832040
$ target/debug/pleon run --release examples/fizzbuzz/fizzbuzz.rb
$ target/debug/pleon build --release examples/fizzbuzz/fizzbuzz.rb -o fizzbuzz && ./fizzbuzz
```

Method types come from `sig/**/*.rbs` (or the `sig` directory set in `pleon.toml`) under the project root: the nearest directory with a `pleon.toml`, or the entry's directory if there is none. Objects go to `.pleon-cache/` there.

Benchmarks against CRuby and YJIT live in [dak2/pleon-bench](https://github.com/dak2/pleon-bench).

Differential tests compare against `ruby` on PATH; without it they are skipped locally and fail in CI. `UPDATE_EXPECT=1 cargo test` rewrites expected files (diagnostics, MIR snapshots).

## License

MIT. `vendor/rbs` is [ruby/rbs](https://github.com/ruby/rbs), under BSD-2-Clause (`vendor/rbs/BSDL`).
