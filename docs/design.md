# Pleon: Detailed Design and Roadmap for an RBS-Driven Ruby AOT Compiler

Oct 30, 2026 · @dak2

This document sets the design decisions that meet Pleon's requirements, and the order of implementation.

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
- **Written in Rust.** The compiler and the runtime are Rust.
- **LLVM generates code; MIR adds Ruby knowledge.** `pleon` emits native object files (`.o`, Mach-O or ELF) itself through LLVM (`inkwell`, statically linked into `pleon` like rustc). An AOT compiler sells native speed, so it gets a full optimizer; a single backend keeps one set of bugs, tests and baselines. Before LLVM, MIR passes apply what LLVM cannot know (devirtualization, block inlining, escape analysis, unboxing).
- **Linking is the system's.** Linking is left to the target's system `cc` and linker, which already own libc, the crt files and the macOS SDK.

## Overall structure

A Cargo workspace: the compiler package, split into modules by responsibility, plus `abi/` and `runtime/`. Dependencies flow one way, top to bottom: the type checker does not know about LLVM, and code generation does not know Ruby syntax.

| Module | Responsibility | Main dependencies |
| --- | --- | --- |
| `src/main.rs` | Commands (`build` / `run` / `check`). `build` does type checking, code generation and linking in one go; `check` only type-checks. Config loading, progress output | All modules |
| `src/front.rs` | Source loading, require graph, checks for constraints C1–C6 | `ruby-prism` |
| `src/types.rs` | Internal type representation, conversion from `sig/` and core RBS to types, class layout computation | `ruby-rbs` |
| `src/check.rs` | Type checker. Produces diagnostics and the type-information table, and records the RBS declarations it referred to for the cache | `types` |
| `src/mir.rs` | Builds HIR from the AST and the type table, lowers it to MIR. MIR definitions and optimization passes | `types` |
| `src/codegen.rs` | MIR → LLVM IR, optimization pipeline, object file emission | `inkwell` |
| `src/link.rs` | Glue unit generation, linker invocation, signing. Always uses the target's system linker through `cc` (or `$CC`) | `codegen` |
| `abi/` (`pleon-abi`) | Object layouts, class IDs, element and key kinds, tags and runtime error kinds that generated code and the runtime must agree on | `core` only |
| `runtime/` (`pleon-runtime`) | GC, core data structures, exceptions, I/O. Built as a `staticlib` per target and shipped with the compiler; the compiler does not link it | `pleon-abi`, `alloc`, `libc` (`no_std`; no allocator crate) |

The build cache (M3) and package management (M4) get their own modules when work on them starts.

## Compilation units and incremental builds

A compilation unit is one `.rb` file of the app, or one package. Each unit is checked and compiled independently, taking only the whole program's RBS as input and never looking at other units' implementations. Information that concerns the whole program (class IDs, vtables, symbol tables, unit initialization order) is generated just before linking as a "glue unit".

```
a.rb ─► a.o ┐
b.rb ─► b.o ├─► cc ◄─ runtime .a ─► executable
c.rb ─► c.o ┤
 glue.o ────┘   (class IDs, vtable slots, init order)
```

If the body of b.rb changes, only b.o is rebuilt; the rest is just relinked.

**What gets rebuilt**

| Change | Rebuilt |
| --- | --- |
| Only method bodies in an `.rb` | That unit |
| Adding or removing methods | That unit and the glue unit (vtable renumbering) |
| A declaration in `.rbs` | Units that refer to that declaration, and the glue unit |
| An instance variable declaration | Units that touch that class or its subclasses (layout changes) |
| Updating a dependency package | That package, and units that use it if its public interface changed |

**Cache key**

A unit's key is a BLAKE3 hash over the source hash, the hash of the RBS declarations the unit referred to, the compiler version, the target and the optimization options. "Referred RBS declarations" are recorded during type checking, so unrelated RBS changes do not invalidate the cache. The cache has two levels: level 1 holds check results (the type table and the set of referred declarations), level 2 holds `.o` files. `check` uses level 1, `build` uses both.

The cache lives in `<project root>/.pleon-cache/<debug|release>/`, with one `.o` per `.rb` under `obj/`, never next to the sources. Release builds also cache each unit's optimized MIR, so small methods from other units can be inlined at the MIR level without whole-program LTO.

**Separating interface from body**

The `.rbs` file is the file's interface. Other units depend only on the hash of the `.rbs` declarations they referred to, never on the contents of the `.rb`. Changing only a method body leaves the `.rbs` unchanged, so only that unit is rebuilt. If someone forgets to regenerate with rbs-inline and the `.rbs` is stale, type checking detects the mismatch with the body and emits a diagnostic suggesting regeneration.

## Type system

Types live in two layers: "declared types" in the Environment built from `sig/` and core `.rbs`, and "local types" used while checking a method body. Declared types are shared by the whole program; local types are closed per method. So checking a method body never needs other files' implementations.

**Internal type representation**

```rust
enum Ty {
    Int, Float, Bool, Nil, Symbol, String,
    Instance(ClassId, Vec<Ty>),     // with type arguments, e.g. Array[Integer]
    Union(Vec<Ty>),                  // normalized, no duplicates
    Interface(InterfaceId, Vec<Ty>),
    Proc(Box<FnSig>),
    Var(TyVarId),                    // generic type variable (erased by monomorphization)
    Untyped,                         // Lint mode only; an error in Strict
}
```

**RBS type to run-time representation**

| RBS type | Run-time representation | Notes |
| --- | --- | --- |
| `Integer` | Tagged word: `(n << 1) \| 1` or a Bignum pointer | Ops test the tag and overflow and fall back to Bignum, as in CRuby. Range analysis drops the tests it proves |
| `Float` | f64 | Like clang's `-ffp-contract=on`, a multiply written as an operand of an add or subtract may fuse into one FMA, so the last bit can differ from CRuby |
| `bool` / `true` / `false` | i8 | |
| `nil` alone | None (constant) | |
| `C?` (`C \| nil`) | Nullable pointer | 0 is nil |
| Class instance | Pointer to object | Subclasses may appear, so calls go through the vtable |
| Union | Tagged value (64-bit) | Calls branch on class ID |
| Interface | Tagged value | Implementing classes are enumerable in the closed world, so calls become branches |
| Generic `Array[T]` | Monomorphized per type argument | `Array[Integer]` is a region of tagged words |
| Generic method `[T]` | One function per set of type arguments | The body is checked once with `T` opaque, then again for each instance with `T` replaced, which only fails if the first check was wrong |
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

Code generation trusts the type table and emits no run-time type checks, so the checker must be sound: an accepted program never holds a value of a type other than the recorded one. A checker bug shows up as memory corruption, not a Ruby exception. Run-time checks remain only for what types cannot rule out: `nil` before assignment, array bounds and division by zero.

**Structure**

- RBS loading and definition resolution are left to the `ruby-rbs` crate.
- The output is diagnostics plus a **type-information table**; no new tree is built. This is the same idea as rustc's `TypeckResults` and Go's `types.Info`. The table is keyed by Prism node IDs and holds three things:
  - **Node → type:** types of expressions, local variables and block parameters
  - **Call → resolution:** the chosen method definition, overload index and instantiated type arguments
  - **Branch → narrowing:** how a variable's type is narrowed in each branch of `if`, `case/in` and `is_a?`
- HIR is built by `mir` from the AST and this table, with no re-typing. The checker's output does not depend on the compiler's IR, so changing the IR does not affect the checker.
- Constraint violations C1–C6 are errors, and every soundness rule S1–S6 applies.

**Soundness rules**

These rules close holes that passing the checker alone does not. If any one is missing, a type mismatch shows up as memory corruption rather than a Ruby exception.

| # | Hole | Rule |
| --- | --- | --- |
| S1 | Unsound covariance through `unchecked out` (core `Array`, `Hash`, ...) | Ignore `unchecked` and treat type arguments as invariant |
| S2 | An instance variable is `nil` before assignment | Check that `initialize` assigns it on every path; otherwise treat it as `T?` |
| S3 | An `untyped` value flows into a typed variable | Strict mode rejects any `untyped` left after local inference. There is no run-time boundary check |
| S4 | Core RBS describes CRuby's behavior | Ship an overriding core RBS and keep it consistent with the own runtime through differential tests |
| S5 | RBS `Integer` includes Bignum | Tagged fixnum promoting to Bignum. Release builds run the proven fixnum path and hand slow paths to an out-of-line continuation |
| S6 | FFI declarations cannot check the C side | Mark them as unsafe boundaries and warn in diagnostics |

**Incremental checking**

- Checking is local inference per method, so bodies of unchanged files are not re-checked.
- While checking, the set of RBS declarations each file referred to is recorded. When RBS changes, only files that referred to the changed declarations are re-checked.
- Check results (the type table and the set of referred declarations) are cached and shared by `check` and `build`. A `build` after a passing `check` starts from code generation.

**Commands**

```
pleon build app.rb             # type check → MIR → LLVM -O0 → link
pleon build --release app.rb   # type check → MIR (optimized) → LLVM -O3 → link
pleon check app.rb   # type check only (for editors and early CI stages)
```

## Intermediate representation (MIR)

MIR is SSA with types and run-time representations fully decided. It uses block arguments (blocks take arguments instead of φ functions), in a form that lowers one-to-one to LLVM IR, where block arguments become φ nodes. Every Ruby-specific decision (dispatch strategy, boxing, overflow handling) is made explicit in MIR and none is left to code generation.

The pipeline is "AST + type table → HIR → MIR → LLVM IR", and MIR is introduced from M0. There is no shortcut that generates LLVM IR directly from the AST and table. The table only gives types; Ruby-specific decisions remain, such as whether to inline a block, whether to keep a value unboxed and which dispatch strategy to use. MIR is where those decisions and the Ruby-level optimizations that no backend can do (block inlining, escape analysis, devirtualization) live.

**Main instructions**

| Category | Instructions |
| --- | --- |
| Constants and arithmetic | `const`, `iadd.ovf` (branches to the Bignum path when the result leaves 63 bits), `fadd`, `icmp`, `fcmp` |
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
fn sum(xs: ref<Array[Integer]>) -> Integer {
b0(xs):
  len = call.runtime array_len(xs)
  jump b1(0, 1)
b1(i: i64, total: Integer):
  c = icmp.slt i, len
  branch c, b2(i, total), b3(total)
b2(i: i64, total: Integer):
  x = array.get xs, i
  m = iand total, x
  bit = iand m, 1
  both = icmp.ne bit, 0
  branch both, b4, b5
b4:
  t2 = iadd.ovf total, x else b5
  jump b6(t2)
b5:
  t3 = call.runtime int_add(total, x)
  jump b6(t3)
b6(t4: Integer):
  i2 = iadd i, 1
  jump b1(i2, t4)
b3(total: Integer):
  return total
}
```

**Optimization passes and priority**

MIR is where performance is won. No backend knows "this is a Ruby block" or "this value is always an Integer", so optimizations that use that knowledge can only happen in MIR. They are added in the order of the table below, biggest effect first.

| Priority | Optimization | What it does | How settled types help | When |
| --- | --- | --- | --- | --- |
| 1 | Block inlining | Lowers `yield` with a known callee (`each`, `map`, `times`, ...) into a simple loop | Callee and block types are known, so expansion is unambiguous | M2 |
| 2 | Devirtualization | Turns calls on classes without subclasses into direct calls without the vtable | The class hierarchy is fixed from RBS, so the target is known in the closed world | M2 |
| 3 | Unboxing and monomorphization | Keeps `Array[Integer]` as tagged words without per-element boxing, specializes generics per type argument | Types come from declarations rather than inference, so they never widen to poly | M1 (numbers), M3 (generics) |
| 4 | Small method inlining | Inlines short methods within a unit. Across units only in release builds, using cached MIR | Combined with devirtualization, more calls qualify | M2 (within unit), M3 (across units) |
| 5 | Escape analysis | Places objects and closure environments that do not escape the method on the stack | Object layout is fixed from RBS | M3 |
| 6 | Check elimination | Removes checks on additions that cannot overflow and array accesses known in range, via range analysis | An Integer is a tagged word, and a fixnum test or a range proves the fast path | M3 |
| 7 | Constant folding, dead code elimination, loop-invariant code motion | General optimizations. Hoists non-mutating calls such as `array_len` out of loops | Side effects of a call are known from its resolved method | From M1 on |

Register allocation, instruction selection and generic optimizations (GVN, LICM, vectorization, unrolling) are LLVM's job, so MIR does not reimplement them.

## Value representation and object model

Values with a single known type are kept unboxed; tagged values are used only for unions and interfaces. Object layout and dispatch tables are computed from RBS declarations alone, not implementations, so every file computes the same layout and separate compilation works.

**Tagged values (64-bit, distinguished by low bits)**

| Low bits | Meaning |
| --- | --- |
| `0` | `nil` |
| `...000` | Pointer to a heap object (8-byte aligned) |
| `...1` | Integer (63-bit). Out of range is a pointer to a boxed Integer |
| `...10` | Float (immediate with low bits rounded; values that cannot be represented are boxed) |
| Fixed values | `false` (`0x04`), `true` (`0x14`) |

The layout is nearly the same as CRuby's VALUE, so existing knowledge applies when debugging and the runtime can borrow from CRuby's implementation. Unlike CRuby, `nil` is 0: a nil nullable pointer, a nil tagged value and a zeroed instance variable are then the same word.

**Object layout**

```
+0   class_id : u32    Class ID (unique program-wide, assigned by the glue unit)
+4   flags    : u32    GC mark, frozen, generation
+8   ivar 0            Fixed offsets in RBS declaration order, stored unboxed per type
+..  ivar n
```

- Instance variables are laid out as the superclass declarations followed by the class's own. A subclass starts with its parent's layout, so offsets stay the same when it is treated as the parent type.
- Instance variables cannot be added dynamically (C6), so CRuby-style shape management is not needed.

**Method dispatch**

| Receiver type | Strategy | Why |
| --- | --- | --- |
| No subclass of the receiver's class overrides the method | Direct call | In the closed world there is exactly one target |
| Some subclass overrides it | vtable | The hierarchy is fixed from RBS |
| Union of classes | Branch on class ID | Finite candidates; members need not share a superclass, so their IDs are not one range |
| Interface | Table indexed by class ID | Any class may implement it |

Class IDs are assigned in preorder over the RBS class tree, so a class and its subclasses are one range of IDs: `is_a?` is a range check. Each overridden method gets one vtable, owned by the class that declares it first: an array of function pointers indexed by class ID minus that class's ID. The glue unit defines the tables; units refer to them by symbol, so changing a method body never recompiles another unit. A module's methods compile once and take any includer; a call on a module's self that an includer overrides goes through a table over every class ID, since includers are not one range.

## Code generation

Code generation translates each unit's MIR functions into an LLVM module and emits one object file per unit through `TargetMachine`. MIR stays backend-agnostic: no `inkwell` type leaves `src/codegen.rs`. Units are generated in parallel, one LLVM context per thread.

| Build | MIR passes | LLVM | Why |
| --- | --- | --- | --- |
| debug (default) | Off | `-O0` (`default<O0>`, fast instruction selection) | Compile speed for the edit-build-run loop |
| `--release` | On | `default<O3>` | Code speed |

- **Translation:** One function per MIR function and one basic block per reachable MIR block, in reverse postorder. MIR block arguments become φ nodes. `iadd.ovf` lowers to `llvm.sadd.with.overflow` plus a branch.
- **Target:** Host triple, baseline CPU features, PIC. LLVM is built with only the AArch64 and X86 targets.
- **Calling convention:** The runtime boundary uses the C calling convention (`extern "C"` on the Rust side). Ruby methods use the same convention with `self` as the first argument. Blocks are passed as a pair of function pointer and environment pointer.
- **Runtime fast paths:** LLVM cannot inline across the boundary into the prebuilt runtime. Hot operations (array length and element access, allocation fast path, tag checks) are MIR instructions lowered inline; only slow paths are `call.runtime`. Runtime declarations tell LLVM what they do: all are `nounwind`, fresh allocations return `noalias nonnull`, and the few that neither exit nor collect carry `memory(none)` or `memory(read)` with `willreturn`. `range_sum` and `float_to_i`, whose only effect besides their result is an exit, get `memory(inaccessiblemem: readwrite)` without `willreturn`. A function that can exit or collect gets no memory attribute, since an attribute that lies is a miscompile, not a slowdown.
- **Exceptions:** In v1, raising sets a thread-local pending exception and returns to the caller. The caller checks with `check_exc` and branches to a `rescue` block or the function exit. The branch is cheap and needs no platform-specific unwinding. Moving to zero-cost unwinding (`invoke` and landing pads) is considered later.
- **Stack maps:** Safepoints (where GC may run) are limited to runtime allocation functions and calls to functions that may allocate. GC roots use a shadow stack: MIR liveness picks the pointers live across a safepoint, and codegen gives each function that has one a frame with a slot per such pointer, linked on the first edge into code that can collect and popped at return. Not LLVM statepoints: they are experimental and constrain optimization.
- **Symbols:** Ruby methods get a symbol name that uniquely encodes `Class#name`. Instances of generic methods include their type arguments in the name, as in `first_or[Integer]`. The whole program is checked together, so every instance is known before code generation and each is emitted once, in the unit that defines the method. Not `linkonce_odr` copies in each caller: a caller's unit does not have the method's body.
- **Debug info:** Each MIR instruction carries its position in the original `.rb`, written as DWARF through `DIBuilder`.
- **Backtraces:** Not DWARF: the report must match CRuby's labels (`block (2 levels) in Object#f`, `Array#each`, `<top (required)>`), which inlining erases. A site is a static table of the frames CRuby would print at a call or raise, innermost first, including methods and blocks MIR inlined. Codegen gives each call a debug location whose line names its site; after optimization, the chain of locations LLVM's inlining left on each remaining call names the sites of every frame it was inlined through. Each call is then bracketed by two labels and recorded in a `pleon_bt` section with those frames, and a raise inlined into its caller gets them added to its own site. A raise passes its site and its frame pointer, and the runtime walks the frame records above it, mapping each return address to its call. Not a shadow-stack frame per call: that costs every call five memory operations (fib was 1.25x Spinel), while this costs nothing until a raise; functions keep frame pointers, which arm64 macOS requires anyway. The debug info is stripped before the object is written.
- **Cross-unit optimization:** Release builds inline small methods across units from cached MIR. No LLVM LTO; it would make every release link a whole-program step and break the per-unit cache.

## Runtime

The runtime is a Rust `staticlib`, prebuilt per target and shipped with the compiler. Only the GC and data structure foundations are written in Rust; core libraries such as `Enumerable` and `Comparable` are written in RBS-typed Ruby and compiled by Pleon itself.

- **GC (v1):** Non-moving mark-sweep (`runtime/src/gc.rs`). Objects up to 256 bytes are slots in 64 KiB pages of one size class (8-byte steps), handed out by a free-list pop or a pointer bump; larger ones come from `malloc`. Each object carries its mark bit in the header. The sweep walks the pages in address order, rebuilds the free lists and keeps empty pages for reuse up to the live page count. Roots are the shadow stack and objects the runtime pins while it allocates, traced precisely; a class's pointer slots are a 64-bit mask passed at allocation. A collection runs when the bytes allocated since the last one reach the live size (at least 1 MiB). v1 is single-threaded.
- **GC (v2 and later):** Generational. Write barriers are inserted at MIR `ivar.set` and array writes. Moving objects is considered once stack map precision is confirmed.
- **String:** UTF-8 bytes with length, capacity and a frozen flag. Literals live in read-only memory and are copied only when mutated.
- **Symbol:** A static string object with its own class ID, one global per name (`linkonce_odr`), so the linker keeps one per program and `==` compares addresses. Not an immediate ID: a symbol then prints and interpolates like a string, and units need no shared ID table.
- **Symbol, dynamic:** Not reachable by address identity alone: a future `String#to_sym` cannot find the static globals. The extension is a runtime intern table seeded from the static symbols, which then need registering (a dedicated section or a per-unit table). Not keyed by address: it varies between runs.
- **Array:** Monomorphized per element type. `Array[Integer]` is a region of tagged words, `Array[Float]` of f64, objects of pointers, unions of tagged values. `[]=` stores inline when the index is inside the array; a negative index, an append or a gap goes to the runtime, which pads with a hole word: 0 for pointer and tagged elements, 2 for Bool, the signaling NaN `0x7ff0000000000001` for Float. The runtime raises the `pleon_rt_holes` flag on the first pad, and code that reads elements is compiled twice, a fast copy that assumes no hole and a copy that tests each load, picked by the flag.
- **Hash:** Insertion-ordered open addressing: an entry array of key and value words in insertion order, and an index of entry numbers at most half full. Keys are Integer (hashed by value), Symbol (by address) or String (by bytes), recorded in the header next to the value's element kind; user-defined `hash` / `eql?` keys come later. Lookups and inserts are runtime calls that return an entry number; generated code loads and stores the value word itself, so values stay unboxed. Deleting compacts the entries.
- **Range:** `Range[Integer]` only. A range is an object of three words: its first value, its `last`, and the last value it holds (`last - 1` for `a...b`), so loops and `include?` compare against one bound. A range literal used directly as a receiver or a `when` value lowers to its ends and is never allocated.
- **Closures:** A lambda compiles to a function that takes its closure first. The closure is an object holding that function's address, `self` when the lambda is in a class's method, and one cell per captured local. A cell is a one-slot object created where the local's scope starts (a method, block body or lambda), so every iteration of a block gets its own, and the scope reads and writes the local through it.
- **Passed blocks:** A method with `&blk` is inlined like one that yields, and `blk.call` is a `yield`. `&blk` or `&` passes the block on, so the inner method's `yield` runs it in the outer caller's scope; `&f` yields to the lambda through its function pointer, and `&:name` calls `name` on the yielded value.
- **Bignum:** Uses a pure-Rust bignum crate, no C library dependency.
- **Exceptions:** Manages exception objects, the pending exception slot and backtraces (from the sites above).
- **I/O:** `puts`, `print`, `gets`, `File`, `ARGV` and `ENV` through libc.

## Package management

Like spin-index, the index is a set of TOML files in a git repository, with no server. The files are named `pleon.toml` and `pleon.lock`.

**Index entry (`packages/ansi.toml`)**

```toml
name = "ansi"
repo = "https://github.com/someone/ansi-pleon"

[[release]]
version = "1.0.0"
ref = "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3"
```

**Project manifest (`pleon.toml`)**

```toml
[package]
name = "myapp"
version = "0.1.0"
entry = "bin/myapp.rb"
sig = "sig"

[dependencies]
ansi = "~> 1.0"
mylib = { path = "../mylib" }
toml = { git = "https://github.com/someone/toml-pleon", rev = "3f2a9c1" }
```

**Resolution and import flow**

1. Fetch or update the index and cache it locally.
2. Resolve dependencies with MVS (the lowest release satisfying every constraint) and write name, version and commit SHA to the lockfile.
3. Fetch each package by commit SHA and verify the manifest version and the presence of RBS (`sig/`).
4. Type-check and generate code per package, and put the `.o` in the cache.
5. Link together with the app's units.

The index's CI verifies that each registered SHA exists, matches the manifest version, and that the RBS in `sig/` passes Pleon's checker.

## Distribution

`pleon` ships as a prebuilt binary with LLVM built in, the way rustc ships LLVM. Users need the release archive and the target's system C toolchain (Xcode Command Line Tools on macOS, `cc` and libc headers on Linux), nothing else: no Rust, no LLVM install, no clang requirement.

- **Archive:** One `.tar.gz` per host target, holding `bin/pleon` and `lib/libpleon_runtime.a`. `pleon` finds the runtime in `../lib` relative to its own (symlink-resolved) path.
- **Targets:** macOS arm64, macOS x86_64, Linux x86_64 and Linux arm64 (glibc).
- **LLVM linkage:** One pinned LLVM major version, linked statically. Built with only the AArch64 and X86 targets and without zlib, zstd, libxml2 and terminfo, so `pleon` depends only on libc and the C++ runtime (system libc++ on macOS, libstdc++ linked statically on Linux).
- **Size:** LLVM makes `pleon` tens of MB. The archive is downloaded once, so this is accepted.
- **Build:** Release CI runs `cargo build --release` per target against a cached static LLVM build. Contributors install the same LLVM version (Homebrew `llvm@N`, apt.llvm.org) and point `LLVM_SYS_*_PREFIX` at it.
- **Channels:** GitHub Releases (archives plus SHA-256 checksums) and a Homebrew tap whose formula installs the archive.

## Test strategy

CRuby is the reference for correctness. RBS does not affect how CRuby runs, so the same source can run on CRuby and through Pleon and the outputs compared.

| Layer | Contents | When |
| --- | --- | --- |
| Differential tests | Run `.rb` + RBS on CRuby and as a generated binary; compare stdout, exit code and exceptions. Debug and release binaries must both match | Every PR |
| Type checker tests | Examples that must pass and examples that must produce specific diagnostics (snapshots). Includes, per soundness rule S1–S6, examples of the hole it must close | Every PR |
| MIR snapshots | Pin the MIR and optimized MIR of representative functions to catch unintended changes | Every PR |
| Incremental build tests | Change one file and rebuild; check the set of recompiled units and that output matches | Every PR |
| Spinel corpus | Spinel's tests and benchmarks with RBS added | Nightly |
| Benchmarks | Compare release builds against CRuby + YJIT on a ruby-bench subset to catch performance regressions | Nightly |
| Fuzzing | Generate small typed programs and run them through differential tests | Weekly |
| Targets | Build the release archive on every supported target and run part of the differential tests with it | Before release |

## Roadmap

Get one vertical slice through first, then widen language features. Each phase moves on once its gate is met. Alongside the main track, the type checker (C track) and upstream work on the `ruby-rbs` crate (R track) proceed in parallel.

```
R track (ruby-rbs)   R1 ─► R2 ─────► R3
                           │         │
C track (checker)    C1 ─► C2 ─────► C3 ─────► C4
                           │         │         │
Main track           M0 ─► M1 ─────► M2 ─────► M3 ─► M4
```

Dependencies flow downward. R2 is a prerequisite of C2, and R3 of C3; C2 is a prerequisite of M1, C3 of M2, and C4 of M3. The most likely bottleneck is C2: if RBS matching and local inference do not work there, the main track cannot enter M1. If upstream merges are delayed, a provisional implementation goes into Pleon first. Phase dates are undecided and will be estimated from actuals when M0 completes.

**M0 exit criteria.** M0 accepts integer literals, `+ - *`, parentheses and `puts` with one Integer, with no RBS. It is done when:

- `pleon run` on `puts 1 + 2` prints `3`.
- `puts 9223372036854775807 + 1` prints `9223372036854775808`, as Ruby does.
- Differential tests against `ruby` pass in CI on macOS arm64 and Linux x86_64, for both debug and `--release`.
- The README Status table is updated.

M0 is built backend first in five PRs: (1) MIR → LLVM → `.o` → link for hand-built MIR, plus CI; (2) Prism parsing and subset validation; (3) a type table with built-in `Integer` and `puts`; (4) lowering to MIR; (5) CLI wiring and differential tests. (1) first landed on Cranelift and is ported to LLVM as its own PR.

**M1 exit criteria.** M1 accepts the RBS-typed subset in the README Status table, across one or more files: classes, modules, blocks, lambdas, Method objects, and Integer, Float, String, Symbol, Array, Hash and Range values. Programs are checked against [dak2/pleon-bench](https://github.com/dak2/pleon-bench) at a commit pinned in the PR that closes M1. M1 is done when:

- Each of the 74 programs in pleon-bench's Spinel suite (`spinel/`) passes `pleon check`, and its `pleon build --release` binary prints what CRuby 4.0 prints (`<name>.expected`). A program that cannot pass without breaking C1–C6 is dropped from this list, with the reason recorded in pleon-bench.
- optcarrot, as `ruby-bench/fetch.sh` packs it, passes `pleon check` with no errors. `optcarrot.patch` may only drop or make raise code that `-b` never runs, and give one type to a value that changes type; one recorded exception is CPU's `@apu`/`@ppu` cycle, typed `APU?`/`PPU?` with nil narrowing at the call sites that `-b` runs (see the triage). `ruby optcarrot.rb` must print the same checksum with and without the patch.
- The optcarrot binary from `pleon build --release`, run as packed (`-b`: 180 frames of `Lan_Master.nes`), prints the same `checksum:` line as CRuby and exits 0. Lines that report fps are not compared.
- The debug build prints the same checksum, and so does the `--release` build under `PLEON_GC_STRESS=1` on a 10-frame run (`--frames 10`).
- The Spinel suite's `--release` times against CRuby and CRuby + YJIT, and optcarrot's fps, are recorded in pleon-bench, so M2 starts from a measured baseline.
- The README Status table is updated.

[optcarrot-m1-triage.md](optcarrot-m1-triage.md) sorts what `pleon check` reports on optcarrot into compiler work and patch work. The optcarrot numbers assume dak2/pleon-bench#16 merges (code `-b` never runs, and one type per value that changes type); the CPU `@apu`/`@ppu` cycle is the recorded patch-policy exception; `String#%` and `String#tr` stay compiler work.

**CI.** Every PR builds against a cached LLVM per OS and runs the differential tests in debug and `--release`. Release archives are built only on tags.

## Key risks and mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Definition resolution in the `ruby-rbs` crate (name resolution, DefinitionBuilder) is not ready in time | Type checking from M1 on cannot be built | Run the upstream work in parallel as the R track. Implement missing parts provisionally in Pleon and move them upstream |
| Core RBS is inaccurate or incomplete | Correct code is rejected, or gets a wrong representation | Ship overriding RBS and send fixes to ruby/rbs |
| The burden of writing RBS keeps people away | Few users | Make rbs-inline the default and point to `rbs prototype rb` for generating skeletons |
| LLVM makes builds, CI and releases heavy | Slower debug builds, slow PR checks, large archives | `-O0` with fast instruction selection and no MIR passes in debug; cache the static LLVM build in CI; ship only two LLVM targets |
| LLVM API churn across versions | Upgrades break code generation | Pin one LLVM major version through `inkwell` features; upgrade deliberately |
| Calls into the runtime block optimization | Hot loops stay slow despite `-O3` | Lower hot runtime operations inline from MIR; measure against CRuby + YJIT nightly |
| Stack maps and GC disagree | Memory corruption at run time | Always run a GC stress mode (GC on every allocation) in CI |
| No inlining across units | Call overhead of small methods remains | Release builds inline small methods across units from cached MIR |
| The checker's rules are strict enough that existing RBS fails | A barrier to adoption | Rejections from S1–S3 come with reasoned diagnostics, and the list of strictness rules is published. Core is absorbed by the overriding RBS |
| The type checker grows and stalls the compiler | M1 and M2 slip | Limit it to the subset without metaprogramming |
