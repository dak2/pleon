# Pleo: Detailed Design and Roadmap for an RBS-Driven Ruby AOT Compiler

Oct 30, 2026 · @dak2

This document sets the design decisions that meet Pleo's requirements, and the order of implementation.

The input is Ruby source plus `.rbs` files under `sig/` that declare its types. With rbs-inline annotations, the `.rbs` files rbs-inline generates are the input as is; the compiler itself does not read annotations. `.rbs` files do not affect how CRuby runs, so the same source runs unchanged on CRuby.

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

## Premises

- **RBS type checking comes first.** Every program is type-checked against its RBS before any code is generated. Code generation trusts the result, so the checker must be sound.
- **Everything is C.** The parser front end, the RBS environment, the type checker, MIR, code generation and the runtime are written in C11. There is no Rust and no LLVM.
- **The output is C.** Each `.rb` file becomes one `.c` file, compiled by the system `cc` into one `.o`, then linked with the runtime.

Why C output: linking already needs the system `cc` (libc, crt files, the macOS SDK), so a bundled LLVM would add tens of MB without removing that dependency. `cc` brings an optimizer, debug info and LTO for free.

Why C for the compiler: Prism and the RBS parser are C libraries, so they are vendored and called directly with no bindings. The compiler and runtime share one language, one build and one set of sanitizers. The cost is no algebraic data types or exhaustiveness checking; [Implementation rules](#implementation-rules) covers that.

## Overall structure

One Makefile builds two products: the `pleo` executable and the runtime library `libpleo_runtime.a` with its header `pleo_rt.h`. Dependencies flow one way, top to bottom: the type checker does not know about C emission, and code generation does not know Ruby syntax.

| Component | Responsibility | Main dependencies |
| --- | --- | --- |
| `src/main.c` | Commands (`build` / `run` / `check`). Config loading, progress output | All components |
| `src/front.c` | Source loading, require graph, checks for constraints C1–C6 | Prism (`vendor/prism`) |
| `src/rbs.c` | RBS environment: loads `sig/` and core RBS, name resolution, ancestors, method definitions | RBS parser (`vendor/rbs`) |
| `src/types.c` | Interned type representation, subtyping, class layout | `rbs` |
| `src/check.c` | Type checker. Produces diagnostics and the type table, and records the RBS declarations it referred to for the cache | `types`, Prism |
| `src/mir.c` | Builds MIR from the AST and the type table. MIR definitions and optimization passes | `types` |
| `src/emit.c` | MIR → C source, one `.c` per unit | `mir` |
| `src/link.c` | Glue unit generation, `cc` invocation for compiling and linking | `emit` |
| `runtime/` | GC, core data structures, exceptions, I/O. Built as `libpleo_runtime.a` and shipped with the compiler | libc only |

Vendored code (`vendor/prism`, `vendor/rbs`, and later BLAKE3 and a TOML parser) is compiled by the same Makefile. `pleo` has no other build or run-time dependency.

## Compilation units and incremental builds

A compilation unit is one `.rb` file of the app, or one package. Each unit is checked and compiled independently, taking only the whole program's RBS as input and never looking at other units' implementations. Information that concerns the whole program (class IDs, vtables, symbol tables, unit initialization order) is generated just before linking as a "glue unit".

```
a.rb ─► a.c ─► a.o ┐
b.rb ─► b.c ─► b.o ├─► cc ◄─ libpleo_runtime.a ─► executable
c.rb ─► c.c ─► c.o ┤
      glue.c ─► glue.o ┘   (class IDs, vtable slots, init order)
```

If the body of b.rb changes, only b.c and b.o are regenerated; the rest is just relinked. Units compile in parallel as separate `cc` processes.

**What gets rebuilt**

| Change | Rebuilt |
| --- | --- |
| Only method bodies in an `.rb` | That unit |
| Adding or removing methods | That unit and the glue unit (vtable renumbering) |
| A declaration in `.rbs` | Units that refer to that declaration, and the glue unit |
| An instance variable declaration | Units that touch that class or its subclasses (layout changes) |
| Updating a dependency package | That package, and units that use it if its public interface changed |

**Cache key**

A unit's key is a BLAKE3 hash over the source hash, the hash of the RBS declarations the unit referred to, the compiler version, the `cc` identity (path and `--version`), the target and the optimization options. "Referred RBS declarations" are recorded during type checking, so unrelated RBS changes do not invalidate the cache. The cache has two levels: level 1 holds check results (the type table and the set of referred declarations), level 2 holds the `.c` and `.o` files. `check` uses level 1, `build` uses both.

The cache lives in `<project root>/.pleo-cache/<debug|release>/`, with `c/` and `obj/` holding one file per `.rb`, never next to the sources. Release builds compile with `-flto` and link with the same `cc`, which brings back inlining across units. Since one `cc` does both steps, its LTO plugin always matches.

**Separating interface from body**

The `.rbs` file is the file's interface. Other units depend only on the hash of the `.rbs` declarations they referred to, never on the contents of the `.rb`. Changing only a method body leaves the `.rbs` unchanged, so only that unit is rebuilt. If someone forgets to regenerate with rbs-inline and the `.rbs` is stale, type checking detects the mismatch with the body and emits a diagnostic suggesting regeneration.

## RBS environment

Pleo builds its own RBS environment in C on top of the vendored RBS parser. The parser gives declarations as an AST; `src/rbs.c` turns them into the environment the checker queries:

1. **Load:** parse `sig/**/*.rbs`, the shipped core RBS and dependency packages' `sig/`.
2. **Name resolution:** resolve every type name to an absolute name, honoring nesting and `use`.
3. **Ancestors:** compute the ancestor list of each class and module (superclass, `include`, `prepend`, `extend`).
4. **Method definitions:** merge declarations along ancestors into one definition per method, with overloads, visibility and `alias`.
5. **Generics:** substitute type parameters, check bounds and variance.

Results are computed on demand and memoized per declaration, so `check` on one file touches only the declarations it uses. These are the same steps as `RBS::DefinitionBuilder`; its behavior is the reference, and differences are tested.

## Type system

Types live in two layers: "declared types" in the RBS environment, and "local types" used while checking a method body. Declared types are shared by the whole program; local types are closed per method. So checking a method body never needs other files' implementations.

**Internal type representation**

```c
typedef enum {
  TY_INT, TY_FLOAT, TY_BOOL, TY_NIL, TY_SYMBOL, TY_STRING,
  TY_INSTANCE,   /* class + type arguments, e.g. Array[Integer] */
  TY_UNION,      /* normalized, no duplicates */
  TY_INTERFACE,
  TY_PROC,
  TY_VAR,        /* generic type variable (erased by monomorphization) */
  TY_UNTYPED,    /* Lint mode only; an error in Strict */
} TyKind;

typedef struct Ty {
  TyKind kind;
  uint32_t id;            /* class, interface or variable ID */
  uint32_t nargs;
  const struct Ty **args; /* type arguments or union members */
  const struct FnSig *sig;
} Ty;
```

Types are interned (hash-consed) in a global table, so two types are equal exactly when their pointers are equal, and subtyping results are cached by pointer pair.

**RBS type to run-time representation**

| RBS type | C representation | Notes |
| --- | --- | --- |
| `Integer` | `int64_t` | Add, sub and mul are overflow-checked. Raises by default; `--int-overflow=promote` uses tagged values and promotes to Bignum |
| `Float` | `double` | |
| `bool` / `true` / `false` | `bool` | |
| `nil` alone | None (constant) | |
| `C?` (`C \| nil`) | Nullable pointer | `NULL` is nil |
| Class instance | Pointer to a per-class struct | Subclasses may appear, so calls go through the vtable |
| Union | `pleo_value` (tagged 64-bit) | Calls branch on class ID |
| Interface | `pleo_value` | Implementing classes are enumerable in the closed world, so calls become branches |
| Generic `Array[T]` | Monomorphized per type argument | `Array[Integer]` is a contiguous `int64_t` region |
| `untyped` | None | Not compiled. Any `untyped` left after local inference is an error in Strict mode |

**Local inference and checking rules**

1. Argument, return, instance variable and constant types come from declarations and are never rewritten by inference.
2. Local variables get a type per assignment (flow-sensitive). At join points the types are unioned.
3. Narrowing by `if x`, `x.is_a?(C)` and `case/in` is reflected in each branch's types.
4. A call looks up candidates by definition resolution from the receiver's declared type; overloads are chosen by argument types.
5. Block parameter types come from the declared block type of the callee.
6. If a return type is not a subtype of the declaration, it is an error. The error points to both the RBS and the implementation.
7. Inference never crosses files. `untyped` in a declaration is not inferred from a body; in Strict mode it is an error, and the fix is to write the type in RBS. So RBS stays the only interface between files.

## Type checker

The type checker is a mandatory stage of the compiler. It checks that each method body matches its RBS declaration, and only what passes is handed to code generation as "settled types". Because declarations become checked contracts, other files can rely on declarations alone without seeing implementations, which is what makes per-file separate compilation and incremental builds work.

Code generation trusts the type table and emits no run-time type checks, so the checker must be sound: an accepted program never holds a value of a type other than the recorded one. A checker bug shows up as memory corruption, not a Ruby exception. Run-time checks remain only for what types cannot rule out: integer overflow, `nil` before assignment, array bounds and division by zero.

**Structure**

- The checker walks Prism's AST directly. No new tree is built.
- The output is diagnostics plus a **type table**, arrays indexed by Prism's `node_id` (dense per file). This is the same idea as rustc's `TypeckResults` and Go's `types.Info`. It holds three things:
  - **Node → type:** types of expressions, local variables and block parameters
  - **Call → resolution:** the chosen method definition, overload index and instantiated type arguments
  - **Branch → narrowing:** how a variable's type is narrowed in each branch of `if`, `case/in` and `is_a?`
- `mir` reads the AST and this table, with no re-typing. The table does not depend on MIR, so changing MIR does not affect the checker.
- Constraint violations C1–C6 are errors, and every soundness rule S1–S6 applies.

**Closed-world constraints**

| Code | Rule |
| --- | --- |
| C1 | Classes, modules and methods are fixed at compile time |
| C2 | No `eval`, `instance_eval(String)`, `class_eval(String)` |
| C3 | No `define_method`, `remove_method`, `method_missing`, ... |
| C4 | `send` only with a Symbol literal |
| C5 | `require` is resolved at compile time; no `load` or `autoload` |
| C6 | Reflection is read-only (no `instance_variable_set`, ...) |

**Soundness rules**

These rules close holes that passing the checker alone does not. If any one is missing, a type mismatch shows up as memory corruption rather than a Ruby exception.

| # | Hole | Rule |
| --- | --- | --- |
| S1 | Unsound covariance through `unchecked out` (core `Array`, `Hash`, ...) | Ignore `unchecked` and treat type arguments as invariant |
| S2 | An instance variable is `nil` before assignment | Check that `initialize` assigns it on every path; otherwise treat it as `T?` |
| S3 | An `untyped` value flows into a typed variable | Strict mode rejects any `untyped` left after local inference. There is no run-time boundary check |
| S4 | Core RBS describes CRuby's behavior | Ship an overriding core RBS and keep it consistent with the runtime through differential tests |
| S5 | RBS `Integer` includes Bignum | Represent as `int64_t` and raise on overflow (default). Never silently produce a wrong value |
| S6 | FFI declarations cannot check the C side | Mark them as unsafe boundaries and warn in diagnostics |

**Incremental checking**

- Checking is local inference per method, so bodies of unchanged files are not re-checked.
- While checking, the set of RBS declarations each file referred to is recorded. When RBS changes, only files that referred to the changed declarations are re-checked.
- Check results (the type table and the set of referred declarations) are cached and shared by `check` and `build`. A `build` after a passing `check` starts from code generation.

**Commands**

```
pleo build app.rb   # type check → MIR → C → cc → link
pleo check app.rb   # type check only (for editors and early CI stages)
```

## Intermediate representation (MIR)

MIR is SSA with types and run-time representations fully decided. It uses block arguments (blocks take arguments instead of φ functions). Every Ruby-specific decision (dispatch strategy, boxing, overflow handling) is made explicit in MIR and none is left to the emitted C.

The pipeline is "AST + type table → MIR → C", from M0 on. Emitting C straight from the AST would leave Ruby-specific decisions to an ad hoc printer: whether to inline a block, whether to keep a value unboxed, which dispatch strategy to use. MIR is where those decisions and the Ruby-level optimizations that `cc` cannot do (block inlining, escape analysis, devirtualization) live.

In memory, a function is an arena of instructions in flat arrays, referenced by 32-bit indices. Values are instruction indices, so no pointer graph needs freeing.

**Main instructions**

| Category | Instructions |
| --- | --- |
| Constants and arithmetic | `const`, `iadd.ovf` (branches to an exception block on overflow), `fadd`, `icmp`, `fcmp` |
| Calls | `call.static` (direct), `call.vtable` (slot number), `call.switch` (branch on class ID), `call.runtime` |
| Objects | `alloc` (class ID), `ivar.get` / `ivar.set` (fixed offset), `class_id` |
| Representation | `box`, `unbox` (only for checked types) |
| Control | `jump`, `branch`, `return`, `raise`, `check_exc` (check for a pending exception after a call) |
| Blocks | `closure.new` (function pointer and environment), `env.get` / `env.set` |

**Lowering example**

```ruby
# @rbs (Array[Integer]) -> Integer
def sum(xs)
  total = 0
  xs.each { |x| total += x }
  total
end
```

The block passed to `Array[Integer]#each` has a known callee, so it is inlined into a simple loop.

```
fn sum(xs: ref<Array[i64]>) -> i64 {
b0(xs):
  len = call.runtime array_len(xs)
  jump b1(0, 0)
b1(i: i64, total: i64):
  c = icmp.slt i, len
  branch c, b2(i, total), b3(total)
b2(i: i64, total: i64):
  x = call.runtime array_i64_get(xs, i)
  t2 = iadd.ovf total, x -> b_ovf
  i2 = iadd i, 1
  jump b1(i2, t2)
b3(total: i64):
  return total
b_ovf:
  raise IntegerOverflow
}
```

**Optimization passes and priority**

MIR is where performance is won. `cc` does not know "this is a Ruby block" or "this value is always an Integer", so optimizations that use that knowledge can only happen in MIR. They are added in the order of the table below, biggest effect first.

| Priority | Optimization | What it does | How settled types help | When |
| --- | --- | --- | --- | --- |
| 1 | Block inlining | Lowers `yield` with a known callee (`each`, `map`, `times`, ...) into a simple loop | Callee and block types are known, so expansion is unambiguous | M2 |
| 2 | Devirtualization | Turns calls on classes without subclasses into direct calls without the vtable | The class hierarchy is fixed from RBS, so the target is known in the closed world | M2 |
| 3 | Unboxing and monomorphization | Makes `Array[Integer]` a contiguous `int64_t` region, specializes generics per type argument | Types come from declarations rather than inference, so they never widen to poly | M1 (numbers), M3 (generics) |
| 4 | Small method inlining | Inlines short methods within a unit. Across units, release builds rely on `cc -flto` | Combined with devirtualization, more calls qualify | M2 |
| 5 | Escape analysis | Places objects and closure environments that do not escape the method on the stack | Object layout is fixed from RBS | M3 |
| 6 | Check elimination | Removes checks on additions that cannot overflow and array accesses known in range, via range analysis | Integer is known to be `int64_t` | M3 |

Constant folding, dead code elimination, register allocation, vectorization and instruction scheduling are left to `cc`; MIR does not duplicate them.

## Value representation and object model

Values with a single known type are kept unboxed; tagged values are used only for unions and interfaces. Object layout and dispatch tables are computed from RBS declarations alone, not implementations, so every file computes the same layout and separate compilation works.

**Tagged values (`pleo_value`, 64-bit, distinguished by low bits)**

| Low bits | Meaning |
| --- | --- |
| `...000` | Pointer to a heap object (8-byte aligned) |
| `...1` | Integer (63-bit). Out of range is a pointer to a Bignum object |
| `...10` | Float (immediate with low bits rounded; values that cannot be represented are boxed) |
| Fixed values | `nil`, `true`, `false`, Symbol (ID carried in `...1100`) |

The layout is nearly the same as CRuby's VALUE, so existing knowledge applies when debugging and the runtime can borrow from CRuby's implementation.

**Object layout**

Each class becomes a C struct in the emitted code. A subclass struct starts with its parent struct, so a pointer to it is valid as the parent type.

```c
struct pleo_obj_Point {
  uint32_t class_id;  /* unique program-wide, assigned by the glue unit */
  uint32_t flags;     /* GC mark, frozen, generation */
  int64_t x;          /* ivars in RBS declaration order, unboxed per type */
  int64_t y;
};
```

- Instance variables are laid out as the superclass declarations followed by the class's own.
- Instance variables cannot be added dynamically (C6), so CRuby-style shape management is not needed.

**Method dispatch**

| Receiver type | Strategy | Why |
| --- | --- | --- |
| Class without subclasses | Direct call | In the closed world there is exactly one target |
| Class with subclasses | vtable (slot number) | The hierarchy is fixed from RBS; slot numbers are assigned in the glue unit |
| Union, interface | Branch on class ID | Finite candidates. Above 4, a table indexed by class ID is used |

Within a unit, vtable slot numbers are referenced as `extern const` symbols defined in the glue unit and resolved at link time. So adding a method to one file does not force recompiling other files.

## Code generation

`src/emit.c` writes one C file per unit from its MIR functions, then `cc -c` compiles it. The emitted C targets C11 plus the GCC/Clang builtins below, so `cc` must be GCC or Clang. MSVC is not supported.

- **Translation:** One C function per MIR function and one label per MIR block. Block arguments become local variables assigned before each `goto`. Control flow is `goto` only, so any MIR CFG maps directly.
- **Overflow:** `iadd.ovf` lowers to `__builtin_add_overflow` plus a branch, which `cc` turns into an add and a jump on the overflow flag.
- **Includes:** Each unit includes only `pleo_rt.h` and its own declarations of the other units' symbols it uses, generated from RBS. It never includes another unit's emitted C.
- **Calling convention:** The C ABI everywhere. Ruby methods take `self` as the first argument. Blocks are passed as a pair of function pointer and environment pointer.
- **Exceptions:** In v1, raising sets a thread-local pending exception and returns to the caller. The caller checks with `check_exc` and jumps to a `rescue` block or the function exit. The branch is cheap and needs no platform-specific unwinding or `setjmp`.
- **GC roots:** C gives no stack maps, so roots are kept precisely on a shadow stack. A function holding GC pointers across a safepoint stores them in a local frame struct linked into a thread-local list. Safepoints are runtime allocation functions and calls that may allocate; MIR decides which values must be in the frame.
- **Symbols:** Ruby methods get a C identifier that uniquely encodes `Class#name`. Monomorphized generics include type arguments in the name and are emitted with `__attribute__((weak))` so the linker deduplicates them.
- **Debug info:** Emitted C carries `#line` directives pointing at the original `.rb`, so `cc -g` produces DWARF that debuggers and profilers map back to Ruby lines.
- **Optimization level:** debug uses `-O0 -g`; release uses `-O2 -flto`.

## Runtime

The runtime is a C static library, `libpleo_runtime.a`, prebuilt per target and shipped with the compiler next to `pleo_rt.h`. Only the GC and data structure foundations are written in C; core libraries such as `Enumerable` and `Comparable` are written in RBS-typed Ruby and compiled by Pleo itself.

- **GC (v1):** Non-moving mark-sweep. Allocation from slabs per size class, marks kept in a bitmap. Roots are the shadow stack, globals and constants, traced precisely. v1 is single-threaded.
- **GC (v2 and later):** Generational. Write barriers are inserted at MIR `ivar.set` and array writes. Moving objects is considered once root precision is confirmed.
- **String:** UTF-8 bytes with length, capacity and a frozen flag. Literals live in read-only memory and are copied only when mutated.
- **Array:** Monomorphized per element type. `Array[Integer]` is a contiguous `int64_t` region, `Array[Float]` of `double`, objects of pointers, unions of tagged values.
- **Hash:** Insertion-ordered open addressing (an index array plus an entry array). Key `hash` / `eql?` are monomorphized and called statically. `Symbol` and `Integer` keys get dedicated fast implementations.
- **Bignum:** Linked only with `--int-overflow=promote`. Pleo's own implementation, no external library.
- **Exceptions:** Manages exception objects, the pending exception slot and backtraces. Shadow stack frames record the current function and line, so backtraces need no DWARF parsing.
- **I/O:** `puts`, `print`, `gets`, `File`, `ARGV` and `ENV` through libc.

## Implementation rules

C has no ADTs, no exhaustiveness checking and no memory safety, so the compiler relies on these rules and tools instead.

- **Memory:** Arenas. Each file's AST, type table and MIR live in a per-unit arena freed at once; interned types and the RBS environment live in a program-wide arena. No other `malloc`/`free` pairs in the compiler.
- **Tagged unions:** Every `switch` on a kind enum has no `default`, and `-Wswitch-enum -Werror` makes a missing case a build error.
- **Warnings:** `-std=c11 -Wall -Wextra -Werror`, with both GCC and Clang in CI.
- **Sanitizers:** All tests also run under ASan and UBSan. The runtime additionally runs a GC stress mode (collect on every allocation).
- **Indices over pointers:** MIR, the type table and the RBS environment use 32-bit indices into arrays, which keeps them compact and easy to serialize into the cache.

## Package management

Like spin-index, the index is a set of TOML files in a git repository, with no server. The files are named `pleo.toml` and `pleo.lock`.

**Index entry (`packages/ansi.toml`)**

```toml
name = "ansi"
repo = "https://github.com/someone/ansi-pleo"

[[release]]
version = "1.0.0"
ref = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3"
```

**Project manifest (`pleo.toml`)**

```toml
[package]
name = "myapp"
version = "0.1.0"
entry = "bin/myapp.rb"
sig = "sig"

[dependencies]
ansi = "~> 1.0"
mylib = { path = "../mylib" }
toml = { git = "https://github.com/someone/toml-pleo", rev = "3f2a9c1" }
```

**Resolution and import flow**

1. Fetch or update the index with the system `git` and cache it locally.
2. Resolve dependencies with MVS (the lowest release satisfying every constraint) and write name, version and commit SHA to the lockfile.
3. Fetch each package by commit SHA and verify the manifest version and the presence of RBS (`sig/`).
4. Type-check and generate code per package, and put the `.o` in the cache.
5. Link together with the app's units.

The index's CI verifies that each registered SHA exists, matches the manifest version, and that the RBS in `sig/` passes Pleo's checker.

## Test strategy

CRuby is the reference for correctness. RBS does not affect how CRuby runs, so the same source can run on CRuby and through Pleo and the outputs compared.

| Layer | Contents | When |
| --- | --- | --- |
| Unit tests | C tests for the RBS environment, types, MIR and runtime (`make test`), under ASan/UBSan with GCC and Clang | Every PR |
| Differential tests | Run `.rb` + RBS on CRuby and as a generated binary; compare stdout, exit code and exceptions | Every PR |
| Type checker tests | Examples that must pass and examples that must produce specific diagnostics (snapshots). Includes, per soundness rule S1–S6, examples of the hole it must close | Every PR |
| RBS environment tests | Compare ancestors and method definitions with `RBS::DefinitionBuilder` on core and test signatures | Every PR |
| MIR and C snapshots | Pin the MIR, optimized MIR and emitted C of representative functions to catch unintended changes | Every PR |
| Incremental build tests | Change one file and rebuild; check the set of recompiled units and that output matches | Every PR |
| Spinel corpus | Spinel's tests and benchmarks with RBS added | Nightly |
| Benchmarks | Compare against CRuby + YJIT on a ruby-bench subset to catch performance regressions | Nightly |
| Fuzzing | Generate small typed programs and run them through differential tests; fuzz the RBS and Ruby front ends with libFuzzer | Weekly |
| Targets | Build on all supported targets and run part of the differential tests | Before release |

## Roadmap

Get one vertical slice through first, then widen language features. Each phase moves on once its gate is met. Alongside the main track, the RBS environment (R track) and the type checker (C track) proceed in parallel.

```
R track (RBS env)    R1 ─► R2 ─────► R3
                           │         │
C track (checker)    C1 ─► C2 ─────► C3 ─────► C4
                           │         │         │
Main track           M0 ─► M1 ─────► M2 ─────► M3 ─► M4
```

| Phase | Goal |
| --- | --- |
| R1 | Load `sig/` and core RBS through the vendored parser; name resolution |
| R2 | Ancestors and method definitions for non-generic classes |
| R3 | Generics, interfaces, aliases, variance |
| C1 | Built-in `Integer` and `puts` typing, type table keyed by `node_id` |
| C2 | Methods checked against RBS, local inference, narrowing |
| C3 | Blocks, generics, unions; soundness rules S1–S6 |
| C4 | Cached check results, referred-declaration tracking |
| M0 | Vertical slice: `puts 1 + 2` becomes an executable on macOS arm64 and Linux x86_64 |
| M1 | Typed numeric subset: Integer / Float / bool / nil, methods, control flow |
| M2 | Objects and GC: classes, vtables, blocks, String / Array / Hash |
| M3 | Incremental builds and practical features: caching, exceptions, unions, generics |
| M4 | Packages and distribution: index, cross builds, Homebrew tap |

Dependencies flow downward. R2 is a prerequisite of C2, and R3 of C3; C2 is a prerequisite of M1, C3 of M2, and C4 of M3. The most likely bottleneck is C2: if RBS matching and local inference do not work there, the main track cannot enter M1. Phase dates are undecided and will be estimated from actuals when M0 completes.

**M0 exit criteria.** M0 accepts integer literals, `+ - *`, parentheses and `puts` with one Integer, with no RBS. It is done when:

- `pleo run` on `puts 1 + 2` prints `3`.
- `puts 9223372036854775807 + 1` exits non-zero with an overflow error.
- Differential tests against `ruby` pass in CI on macOS arm64 and Linux x86_64, with GCC and Clang, under ASan/UBSan.
- The README Status table is updated.

M0 is built backend first in five PRs: (1) replace the Rust skeleton with a C11 Makefile build, and take hand-built MIR through C emission, `cc` and linking with the runtime, plus CI; (2) vendored Prism parsing and subset validation; (3) a type table with built-in `Integer` and `puts`; (4) lowering to MIR; (5) CLI wiring and differential tests.

## Key risks and mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| A checker bug lets an ill-typed program through | Memory corruption at run time | Soundness tests per rule, differential tests, fuzzing, ASan/UBSan on generated binaries in CI |
| Memory errors in the compiler itself (C) | Crashes, wrong output | Arenas, no ad hoc `free`, sanitizers on every test, libFuzzer on the front ends |
| No exhaustiveness checking for tagged unions | A new kind is silently unhandled | No `default` in kind switches plus `-Wswitch-enum -Werror` |
| Building the RBS environment in C takes longer than expected | Type checking from M1 on cannot be built | Run it as the R track from the start; compare with `RBS::DefinitionBuilder` to find gaps early |
| Core RBS is inaccurate or incomplete | Correct code is rejected, or gets a wrong representation | Ship overriding RBS and send fixes to ruby/rbs |
| The burden of writing RBS keeps people away | Few users | Make rbs-inline the default and point to `rbs prototype rb` for generating skeletons |
| `cc` is slow on large emitted files | Slow builds | One file per unit, parallel `cc` processes, cached `.o`, `-O0` in debug |
| Differences between GCC and Clang | Code that works with one breaks with the other | Emit only C11 plus a short list of builtins; CI runs both |
| Shadow stack and GC disagree | Memory corruption at run time | Always run a GC stress mode (GC on every allocation) in CI |
| The checker's rules are strict enough that existing RBS fails | A barrier to adoption | Rejections from S1–S3 come with reasoned diagnostics, and the list of strictness rules is published. Core is absorbed by the overriding RBS |
| The type checker grows and stalls the compiler | M1 and M2 slip | Limit it to the subset without metaprogramming |
