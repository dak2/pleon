# optcarrot triage for M1

What `pleon check` reports on optcarrot, sorted into compiler work and patch work. This feeds the optcarrot criteria under **M1 exit criteria** in [design.md](design.md#roadmap).

Snapshot (2026-11-23):

| Input | Commit |
| --- | --- |
| pleon | `eb3c689` (main, after #189) |
| dak2/pleon-bench | `558059c` (origin/main) |
| `vendor/optcarrot` | `b622088` (`experiment/spinel`) |
| pleon-bench PR #16 (open) | `66ba0db` (`oc-patch-2`) |
| CRuby | 4.0.10 |

`pleon check` prints **148 errors**. With PR #16's patch and RBS applied, it prints 84. The counts below assume #16 merges. It is still open; this tree does not change pleon-bench.

## Buckets

- **patch**: fixed in pleon-bench, not in Pleon. `optcarrot.patch` may drop or make raise code that `-b` never runs, and give one type to a value that changes type (the rule in the M1 exit criteria). P2 is confirmed patch-side under that rule. One recorded exception is P-apu, below.
  - **P1**: code `-b` never runs (line coverage 0 under CRuby), which PR #16 already drops, makes raise or rewrites.
  - **P2**: code `-b` runs, which PR #16 rewrites into one type per value, or whose RBS it corrects. CRuby prints `checksum: 59662` (180 frames) and `checksum: 7115` (`--frames 10`) with and without PR #16.
  - **P3**: code `-b` never runs that PR #16 does not touch yet, and that Pleon will not implement for M1.
  - **P-apu**: the CPU `@apu`/`@ppu` construction cycle. Decided as patch work under an explicit exception to the rule, because the call sites run under `-b`.
- **compiler**: needs work in Pleon. Grouped by root cause below. Some lines did not run for `Lan_Master.nes` in 180 frames, but they are emulator core (sprites) or core methods that Pleon will implement (`String#%`, `String#tr`), so they are not patch material.
- **unclear**: needs a decision before it can be filed. Only `ROM#peek_6000` (row 24) remains.

Reachability is CRuby line coverage of the packed `optcarrot.rb` run as packed (`-b`, 180 frames). For a line with no coverage event, the nearest line above it that has one is used.

## Summary

| Bucket | Errors |
| --- | ---: |
| patch | 66 (P1 23, P2 41, P3 1, P-apu 1) |
| compiler | 81 |
| unclear | 1 |
| **total** | **148** |

### Compiler side, by root cause

| Group | Errors | Root cause | Rows |
| --- | ---: | --- | --- |
| C-init | 12 | `initialize` uses `self` (`Pulse.new(self)`, `reset`) before every ivar is assigned: what #188 left out (APU, CPU `@addr`, PPU `@palette_ram`) | 33, 48–56, 65, 66 |
| C-core | 15 | Missing core methods that Pleon will implement: `String#%` (2, including unreached `loglevel >= 3` tracing in `CPU#run`), `String#tr` (3, unreached `Config::Parser` `--no-X` / `--X` options), `File.basename`, `File.binread`, `Range#all?` with a block, `Integer#step` with a block (4), `Array#transpose`, `Array#flat_map` with a block, `Hash#merge` | 4, 12, 13, 41, 72, 100–105, 119, 146–148 |
| C-elem | 10 | An element read stays `T?` where the code relies on it being present: `a[i, n]` compared with `!=`, `[1, buf[8]].max`, a tuple return of `buf[4]`, `slice!` in a `map` filling a declared `Array[Array[Integer]]`, `@chr_banks[0].dup`, `[@palette[0]] * n`, a sprite byte read into a local then `&` (the #169/#185 family) | 14–19, 22, 64, 77, 78 |
| C-fiber | 9 | `PPU#run` runs `main_loop` in a `Fiber` and the `wait_*` helpers `Fiber.yield`; `-b` runs them (`wait_one_clock` about 13M times), so this is not patch work. `@fiber` is missing from the RBS only because `Fiber` cannot be typed yet | 91–99 |
| C-lut | 9 | `PPU#setup_lut` builds `@lut_update` from `[nil, nil]` slots filled by `\|\|=` (`Array[nil]` unsupported), runs `uniq!` with a block on them, and `poke_2007` / `open_attr` destructure those nilable tuples | 67–71, 75, 76, 83, 84 |
| C-hash | 8 | `Config::DEFAULT_OPTIONS` mixes value types (`bool`, `Integer`, `String`, `nil`) although the RBS declares `type opt = bool \| Integer \| String \| nil`; the Hash literal is not checked against that union value type | 138–145 |
| C-dispatch | 6 | `CPU.op` builds the `DISPATCH` table at load time from `Symbol \| Array[Integer \| Symbol]` arguments: `is_a?(Array)` narrowing on that union, `[*args]` on it, and a nilable `Hash#[]` result used as a key | 42–47 |
| C-tuple | 4 | `[]=` on a tuple `[bool, bool, Integer]` and `\|\|=` on a tuple-typed ivar (`load_sprite`; sprite code, not run for this ROM) | 79–82 |
| C-andassign | 4 | `if a && (sprite = ...)`: a local assigned inside `&&` is not treated as assigned in the branch (`render_pixel`; sprite code, not run for this ROM) | 85–88 |
| C-float | 3 | `@fps` is `Integer \| Float` (from `Video#tick`) and nil before the first frame, but no union holds a Float yet, and `if @fps` needs a bool | 1–3 |
| C-each | 1 | `.each` with a block on `Array[Integer] \| Range[Integer]` (#189 out of scope) | 39 |

### Patch side

| Group | Errors | What | Rows |
| --- | ---: | --- | --- |
| P1 | 23 | Already dropped or rewritten by PR #16, never run by `-b`: StackProf (4), `ROM.zip_extract` (2), battery load and save (4), `Palette.nestopia_palette` with `Complex` (3), `Input#event` with `send` of a variable Symbol (8, the C4 errors), `PPU#debug_logging` rebinding Integers to Strings (2) | 6–11, 25–28, 89, 90, 106–116 |
| P2-config | 20 | Confirmed patch-side. `Config#initialize` rebinds `opt` from `Array[String]` to a Hash. All 18 `` `[]` expects Integer, got Symbol `` errors come from this: `opt[:frames]` is checked against the first type of `opt`, an Array. PR #16 gives the Hash its own name | 117, 118, 120–137 |
| P2-wave | 7 | `Oscillator#@wave_length` starts as nil and becomes Integer; `update_freq` is only defined in subclasses. PR #16 starts it at 0 and adds a no-op base `update_freq`. Row 57 (`@a = @b = @c = nil` typing the inner value as the ivar's type, not `nil`) may also be a small checker bug | 57–63 |
| P2-rbs | 6 | RBS fixes in PR #16: `@prg_ref` loses nil (holes since #189), `peek` becomes `(^(Integer) -> Integer) \| Array[Integer]`, `next_frame_clock=` and `nametables=` return void | 20, 21, 23, 40, 73, 74 |
| P2-dedup | 6 | `CPU#add_mappings` deduplicates readers and writers through Hashes keyed by Methods and Arrays (`@peeks`, `@pokes`). Proc and Array keys are #189 out of scope; PR #16 drops the dedup, which only saves memory | 29–32, 37, 38 |
| P2-ramw | 2 | `@ram.method(:[]=)`: a Method object of a core method (#189 out of scope). PR #16 uses `method(:poke_ram)` | 35, 36 |
| P3 | 1 | Not run by `-b`, not in PR #16 yet, and not a method Pleon will add for M1: `print_p95fps` (`Array[Float]#sort`). The former P3 `String#%` (row 41) and `String#tr` (rows 146–148) moved to C-core | 5 |
| P-apu | 1 | Decision: declare `@apu: APU?` and `@ppu: PPU?` in the RBS, and add nil narrowing at the four CPU call sites in `optcarrot.patch`. This is an explicit exception to the patch policy, because those sites run under `-b`. A caller-side "assign right after `new`" rule cannot soundly express the cycle without proving APU/DMC init never reads `@apu`; it would be #188-sized or bigger and would not fix C-init. About 175k nil checks per `-b` run, which is negligible. The error names only `@apu`; `@ppu` is the same wiring and would be next | 34 |

### Unclear

| Row | Why |
| --- | --- |
| 24 | `peek_6000` returns `@wrk[...]` under `@wrk_readable ? ... :`; `@wrk` is `Array[Integer]?` and nil exactly when `@wrk_readable` is false. Either the RBS and code are reshaped (patch) or the checker learns this correlation (unlikely to be worth it) |

## Reproduce

```sh
W=$(mktemp -d)                       # scratch; leaves your pleon-bench checkout alone
git clone -q https://github.com/dak2/pleon-bench.git $W/bench
cd $W/bench && git checkout -q 558059c && git submodule update --init vendor/optcarrot
sh ruby-bench/fetch.sh               # packs ruby-bench/optcarrot/optcarrot.rb
(cd ruby-bench/optcarrot && pleon check) > $W/main.txt 2>&1; wc -l < $W/main.txt   # 148

git fetch -q origin pull/16/head:pr16 && git worktree add -q $W/bench16 pr16
rmdir $W/bench16/vendor/optcarrot && ln -s $W/bench/vendor/optcarrot $W/bench16/vendor/optcarrot
(cd $W/bench16 && sh ruby-bench/fetch.sh)
(cd $W/bench16/ruby-bench/optcarrot && pleon check) > $W/pr16.txt 2>&1; wc -l < $W/pr16.txt   # 84

cd $W/bench/ruby-bench/optcarrot
ruby $T/ctx.rb optcarrot.rb $W/main.txt > $W/main-ctx.tsv
(cd $W/bench16/ruby-bench/optcarrot && ruby $T/ctx.rb optcarrot.rb $W/pr16.txt) > $W/pr16-ctx.tsv
ruby $T/cov.rb optcarrot.rb $W/main-cov.tsv      # prints checksum: 59662
ruby $T/join.rb $W/main-ctx.tsv $W/pr16-ctx.tsv $W/main-cov.tsv > $W/joined.tsv
ruby $T/classify.rb $W/joined.tsv
```

`$T` is a directory holding the four scripts below (`ctx.rb`, `cov.rb`, `join.rb`, `classify.rb`). Row numbers follow `pleon check`'s output order and hold for the commits above.

Recount the buckets and groups from this file:

```sh
grep -E '^\| [0-9]+ \| [0-9]+:[0-9]+ \|' docs/optcarrot-m1-triage.md | awk -F' \\| ' '{print $6}' | sort | uniq -c
grep -E '^\| [0-9]+ \| [0-9]+:[0-9]+ \|' docs/optcarrot-m1-triage.md | awk -F' \\| ' '{print $7}' | sort | uniq -c | sort -rn
```

<details>
<summary>ctx.rb: the method each error is in</summary>

```ruby
require "prism"
src, errs = ARGV
res = Prism.parse_file(src)
defs = []
walk = lambda do |n, ns|
  case n
  when Prism::ClassNode, Prism::ModuleNode
    ns = ns + [n.constant_path.slice]
  when Prism::DefNode
    defs << [n.location.start_line, n.location.end_line, (ns.join("::")) + (n.receiver ? "." : "#") + n.name.to_s]
  end
  n.compact_child_nodes.each { |c| walk.(c, ns) }
end
walk.(res.value, [])
File.readlines(errs).each do |l|
  next unless l =~ /:(\d+):\d+: error/
  ln = $1.to_i
  d = defs.select { |a, b, _| a <= ln && ln <= b }.min_by { |a, b, _| b - a }
  puts "#{d ? d[2] : '(class body/top)'}\t#{l}"
end
```

</details>

<details>
<summary>cov.rb: CRuby line coverage of the packed run</summary>

```ruby
require "coverage"
src, out = ARGV.shift(2)
Coverage.start(lines: true)
begin
  load File.expand_path(src)
ensure
  c = Coverage.result.find { |k, _| File.expand_path(k) == File.expand_path(src) }[1][:lines]
  File.write(out, c.each_with_index.filter_map { |n, i| "#{i + 1}\t#{n.inspect}" }.join("\n") + "\n")
end
```

</details>

<details>
<summary>join.rb: errors with coverage, and whether PR #16 still reports them</summary>

```ruby
main = File.readlines(ARGV[0], chomp: true).map { |l| m, e = l.split("\t", 2); e =~ /:(\d+):(\d+): error: (.*)/; [m, $1.to_i, $2.to_i, $3] }
pr = Hash.new(0)
File.readlines(ARGV[1], chomp: true).each { |l| m, e = l.split("\t", 2); e =~ /:\d+:(\d+): error: (.*)/; pr[[m, $1.to_i, $2.sub(/sig\/optcarrot\.rbs:\d+:\d+/, "RBS")]] += 1 }
cov = {}
File.readlines(ARGV[2], chomp: true).each { |l| a, b = l.split("\t"); cov[a.to_i] = b }
main.each_with_index do |(m, ln, col, msg), i|
  k = [m, col, msg.sub(/sig\/optcarrot\.rbs:\d+:\d+/, "RBS")]
  surv = pr[k] > 0 ? (pr[k] -= 1; "yes") : "no"
  l = ln; l -= 1 while l > 1 && cov[l] == "nil"
  puts [i + 1, "#{ln}:#{col}", m, cov[l], surv, msg].join("\t")
end
```

</details>

<details>
<summary>classify.rb: the bucket and group of each row</summary>

```ruby
G = {
  "P1" => [6,7,8,9,10,11,25,26,27,28,106,107,108,109,110,111,112,113,114,115,116,89,90],
  "P2-config" => [117,118] + (120..137).to_a,
  "P2-wave" => (57..63).to_a,
  "P2-dedup" => [29,30,31,32,37,38],
  "P2-ramw" => [35,36],
  "P2-rbs" => [20,21,23,40,73,74],
  "P3" => [5],
  "P-apu" => [34],
  "C-init" => [33] + (48..56).to_a + [65,66],
  "C-elem" => [14,15,16,17,18,19,22,64,77,78],
  "C-fiber" => (91..99).to_a,
  "C-lut" => [67,68,69,70,71,75,76,83,84],
  "C-hash" => (138..145).to_a,
  "C-core" => [4,12,13,41,72,100,101,102,103,104,105,119,146,147,148],
  "C-dispatch" => (42..47).to_a,
  "C-tuple" => [79,80,81,82],
  "C-andassign" => [85,86,87,88],
  "C-float" => [1,2,3],
  "C-each" => [39],
  "U" => [24],
}
by = {}; G.each { |g, ns| ns.each { |n| abort "dup #{n}" if by[n]; by[n] = g } }
rows = File.readlines(ARGV[0], chomp: true).map { |l| l.split("\t", 6) }
abort "unclassified: #{rows.map { |r| r[0].to_i } - by.keys}" unless (rows.map { |r| r[0].to_i } - by.keys).empty?
abort "count #{by.size}" unless by.size == rows.size
rows.each do |n, lc, m, cov, surv, msg|
  b = by[n.to_i]
  bucket = b.start_with?("P") ? "patch" : b.start_with?("C") ? "compiler" : "unclear"
  ran = cov == "0" ? "no" : "yes"
  puts "| #{n} | #{lc} | `#{m}` | #{ran} | #{surv == "yes" ? "no" : "yes"} | #{bucket} | #{b} | #{msg.gsub("|", "\\|")} |"
end
```

</details>

## All 148 errors

"Ran" is whether `-b` runs the line under CRuby. "Fixed by #16" is whether PR #16 makes the error go away.

| # | line:col | Method | Ran | Fixed by #16 | Bucket | Group | Error |
| ---: | --- | --- | --- | --- | --- | --- | --- |
| 1 | 10:5 | `Optcarrot::NES#initialize` | yes | no | compiler | C-float | `initialize` must assign `@fps` on every path |
| 2 | 52:7 | `Optcarrot::NES#step` | yes | no | compiler | C-float | `@fps` holds Float; cannot assign Integer \| Float |
| 3 | 61:10 | `Optcarrot::NES#dispose` | yes | no | compiler | C-float | condition must be bool, got Float |
| 4 | 62:20 | `Optcarrot::NES#dispose` | yes | no | compiler | C-core | undefined method `%` for String |
| 5 | 68:29 | `Optcarrot::NES#dispose` | no | no | patch | P3 | undefined method `sort` for Array[Float] |
| 6 | 101:15 | `Optcarrot::NES#run` | no | yes | patch | P1 | undefined method `sub` for String |
| 7 | 102:9 | `Optcarrot::NES#run` | no | yes | patch | P1 | uninitialized constant `StackProf`; assign it in top-level code above |
| 8 | 108:9 | `Optcarrot::NES#run` | no | yes | patch | P1 | uninitialized constant `StackProf`; assign it in top-level code above |
| 9 | 109:9 | `Optcarrot::NES#run` | no | yes | patch | P1 | uninitialized constant `StackProf`; assign it in top-level code above |
| 10 | 127:13 | `Optcarrot::ROM.zip_extract` | no | yes | patch | P1 | undefined method `binread` for singleton(File) |
| 11 | 128:7 | `Optcarrot::ROM.zip_extract` | no | yes | patch | P1 | `loop` does not take a block |
| 12 | 150:18 | `Optcarrot::ROM.load` | yes | no | compiler | C-core | undefined method `basename` for singleton(File) |
| 13 | 151:14 | `Optcarrot::ROM.load` | yes | no | compiler | C-core | undefined method `binread` for singleton(File) |
| 14 | 160:63 | `Optcarrot::ROM#parse_header` | yes | no | compiler | C-elem | undefined method `!=` for Array[Integer]? |
| 15 | 171:19 | `Optcarrot::ROM#parse_header` | yes | no | compiler | C-elem | undefined method `max` for Array[Integer?] |
| 16 | 173:14 | `Optcarrot::ROM#parse_header` | yes | no | compiler | C-elem | type mismatch: element 0 must be Integer, got Integer? |
| 17 | 173:25 | `Optcarrot::ROM#parse_header` | yes | no | compiler | C-elem | type mismatch: element 1 must be Integer, got Integer? |
| 18 | 185:7 | `Optcarrot::ROM#initialize` | yes | no | compiler | C-elem | `@prg_banks` holds Array[Array[Integer]]; cannot assign Array[Array[Integer]?] |
| 19 | 188:7 | `Optcarrot::ROM#initialize` | yes | no | compiler | C-elem | `@chr_banks` holds Array[Array[Integer]]; cannot assign Array[Array[Integer]?] |
| 20 | 191:34 | `Optcarrot::ROM#initialize` | yes | yes | patch | P2-rbs | type mismatch: `[]=` expects Array[Integer?], got Array[Integer]? |
| 21 | 192:34 | `Optcarrot::ROM#initialize` | yes | yes | patch | P2-rbs | type mismatch: `[]=` expects Array[Integer?], got Array[Integer]? |
| 22 | 195:44 | `Optcarrot::ROM#initialize` | yes | no | compiler | C-elem | undefined method `dup` for Array[Integer]? |
| 23 | 211:41 | `Optcarrot::ROM#reset` | yes | yes | patch | P2-rbs | type mismatch: `add_mappings` expects ^(Integer) -> Integer, got Array[Integer?] |
| 24 | 223:5 | `Optcarrot::ROM#peek_6000` | yes | no | unclear | U | `peek_6000` must return Integer as declared at sig/optcarrot.rbs:72:5, but returns Integer? |
| 25 | 237:21 | `Optcarrot::ROM#load_battery` | no | yes | patch | P1 | undefined method `readable?` for singleton(File) |
| 26 | 238:13 | `Optcarrot::ROM#load_battery` | no | yes | patch | P1 | undefined method `binread` for singleton(File) |
| 27 | 246:26 | `Optcarrot::ROM#save_battery` | no | yes | patch | P1 | undefined method `pack` for Array[Integer] |
| 28 | 246:7 | `Optcarrot::ROM#save_battery` | no | yes | patch | P1 | undefined method `binwrite` for singleton(File) |
| 29 | 371:16 | `Optcarrot::CPU#initialize` | yes | yes | patch | P2-dedup | cannot infer the key and value types of `{}`; annotate it, as in `h = {} #: Hash[Symbol, Integer]` |
| 30 | 371:7 | `Optcarrot::CPU#initialize` | yes | yes | patch | P2-dedup | `@peeks` is not declared in `class Optcarrot::CPU` |
| 31 | 372:16 | `Optcarrot::CPU#initialize` | yes | yes | patch | P2-dedup | cannot infer the key and value types of `{}`; annotate it, as in `h = {} #: Hash[Symbol, Integer]` |
| 32 | 372:7 | `Optcarrot::CPU#initialize` | yes | yes | patch | P2-dedup | `@pokes` is not declared in `class Optcarrot::CPU` |
| 33 | 389:7 | `Optcarrot::CPU#initialize` | yes | no | compiler | C-init | `reset` is called before `@addr` is assigned on every path |
| 34 | 365:5 | `Optcarrot::CPU#initialize` | yes | no | patch | P-apu | `initialize` must assign `@apu` on every path |
| 35 | 418:42 | `Optcarrot::CPU#reset` | yes | yes | patch | P2-ramw | `method` can only take a method this program defines yet, and `[]=` is not one |
| 36 | 418:36 | `Optcarrot::CPU#reset` | yes | yes | patch | P2-ramw | type mismatch: `add_mappings` expects ^(Integer) -> Integer, got Array[Integer] |
| 37 | 451:14 | `Optcarrot::CPU#add_mappings` | yes | yes | patch | P2-dedup | `@peeks` is not declared in `class Optcarrot::CPU` |
| 38 | 452:14 | `Optcarrot::CPU#add_mappings` | yes | yes | patch | P2-dedup | `@pokes` is not declared in `class Optcarrot::CPU` |
| 39 | 454:7 | `Optcarrot::CPU#add_mappings` | yes | no | compiler | C-each | a call on Array[Integer] \| Range[Integer] cannot pass a block yet |
| 40 | 502:5 | `Optcarrot::CPU#next_frame_clock=` | yes | yes | patch | P2-rbs | `next_frame_clock=` must return Integer as declared at sig/optcarrot.rbs:170:5, but returns Integer? |
| 41 | 1348:25 | `Optcarrot::CPU#run` | no | no | compiler | C-core | undefined method `%` for String |
| 42 | 1631:65 | `Optcarrot::CPU.op` | yes | no | compiler | C-dispatch | type mismatch: `include?` expects Symbol, got Integer \| Symbol \| nil |
| 43 | 1633:35 | `Optcarrot::CPU.op` | yes | no | compiler | C-dispatch | type mismatch: `[]` expects Symbol, got nil |
| 44 | 1635:84 | `Optcarrot::CPU.op` | yes | no | compiler | C-dispatch | undefined method `!=` for Symbol \| Array[Integer \| Symbol] |
| 45 | 1635:25 | `Optcarrot::CPU.op` | yes | no | compiler | C-dispatch | undefined method `to_s` for nil |
| 46 | 1636:30 | `Optcarrot::CPU.op` | yes | no | compiler | C-dispatch | type mismatch: `[]=` expects Array[Integer \| Symbol], got Array[Symbol \| Array[Integer \| Symbol] \| nil] |
| 47 | 1638:32 | `Optcarrot::CPU.op` | yes | no | compiler | C-dispatch | `*` in an array literal takes an Array or a Range, got Symbol \| Array[Integer \| Symbol] |
| 48 | 1785:38 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `self` is used before `@pulse_0` is assigned on every path |
| 49 | 1785:55 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `self` is used before `@pulse_0` is assigned on every path |
| 50 | 1786:32 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `self` is used before `@pulse_0` is assigned on every path |
| 51 | 1787:26 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `self` is used before `@pulse_0` is assigned on every path |
| 52 | 1788:28 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `self` is used before `@pulse_0` is assigned on every path |
| 53 | 1789:26 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `@pulse_0` is not assigned on every path here, so it may be nil |
| 54 | 1789:36 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `@pulse_1` is not assigned on every path here, so it may be nil |
| 55 | 1808:7 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `reset` is called before `@pulse_0` is assigned on every path |
| 56 | 1781:5 | `Optcarrot::APU#initialize` | yes | no | compiler | C-init | `initialize` must assign `@pulse_0` on every path |
| 57 | 2168:21 | `Optcarrot::APU::Oscillator#initialize` | yes | yes | patch | P2-wave | `@length_counter` holds Optcarrot::APU::LengthCounter?; cannot assign Integer? |
| 58 | 2201:27 | `Optcarrot::APU::Oscillator#poke_2` | yes | yes | patch | P2-wave | undefined method `&` for Integer? |
| 59 | 2202:11 | `Optcarrot::APU::Oscillator#poke_2` | yes | yes | patch | P2-wave | `update_freq` is declared at sig/optcarrot.rbs:408:7 but not defined |
| 60 | 2209:27 | `Optcarrot::APU::Oscillator#poke_3` | yes | yes | patch | P2-wave | undefined method `&` for Integer? |
| 61 | 2210:11 | `Optcarrot::APU::Oscillator#poke_3` | yes | yes | patch | P2-wave | `update_freq` is declared at sig/optcarrot.rbs:408:7 but not defined |
| 62 | 2313:17 | `Optcarrot::APU::Pulse#clock_sweep` | no | yes | patch | P2-wave | undefined method `+` for Integer? |
| 63 | 2316:17 | `Optcarrot::APU::Pulse#clock_sweep` | no | yes | patch | P2-wave | undefined method `+` for Integer? |
| 64 | 2700:7 | `Optcarrot::PPU#initialize` | yes | no | compiler | C-elem | `@output_color` holds Array[Integer]; cannot assign Array[Integer?] |
| 65 | 2702:7 | `Optcarrot::PPU#initialize` | yes | no | compiler | C-init | `reset` is called before `@palette_ram` is assigned on every path |
| 66 | 2691:5 | `Optcarrot::PPU#initialize` | yes | no | compiler | C-init | `initialize` must assign `@palette_ram` on every path |
| 67 | 2828:55 | `Optcarrot::PPU#setup_lut` | yes | no | compiler | C-lut | `Array[nil]` is not supported |
| 68 | 2839:17 | `Optcarrot::PPU#setup_lut` | yes | no | compiler | C-lut | the index must be nil, got Array[Integer] |
| 69 | 2840:55 | `Optcarrot::PPU#setup_lut` | yes | no | compiler | C-lut | `Array[nil]` is not supported |
| 70 | 2833:19 | `Optcarrot::PPU#setup_lut` | yes | no | compiler | C-lut | `map` would build `Array[nil]`, which is not supported |
| 71 | 2843:31 | `Optcarrot::PPU#setup_lut` | yes | no | compiler | C-lut | `uniq!` for nil does not take a block |
| 72 | 2866:17 | `Optcarrot::PPU#nametables=` | yes | no | compiler | C-core | `all?` for Range[Integer] does not take a block |
| 73 | 2866:7 | `Optcarrot::PPU#nametables=` | yes | yes | patch | P2-rbs | must return Symbol as declared at sig/optcarrot.rbs:597:5, got nil |
| 74 | 2871:7 | `Optcarrot::PPU#nametables=` | no | yes | patch | P2-rbs | `setup_lut` returns void; its value cannot be used |
| 75 | 3107:13 | `Optcarrot::PPU#poke_2007` | yes | no | compiler | C-lut | `each` for [Array[[Integer, Integer]]?, Array[[Integer, Array[Array[Integer]], Integer]]?] does not take a block |
| 76 | 3108:13 | `Optcarrot::PPU#poke_2007` | yes | no | compiler | C-lut | `each` for nil does not take a block |
| 77 | 3183:35 | `Optcarrot::PPU#open_sprite` | no | no | compiler | C-elem | undefined method `&` for Integer? |
| 78 | 3192:31 | `Optcarrot::PPU#load_sprite` | no | no | compiler | C-elem | undefined method `&` for Integer? |
| 79 | 3193:23 | `Optcarrot::PPU#load_sprite` | no | no | compiler | C-tuple | `\|\|=` stores Array[[bool, bool, Integer]?] where bool is held |
| 80 | 3200:9 | `Optcarrot::PPU#load_sprite` | no | no | compiler | C-tuple | undefined method `[]=` for [bool, bool, Integer] |
| 81 | 3201:9 | `Optcarrot::PPU#load_sprite` | no | no | compiler | C-tuple | undefined method `[]=` for [bool, bool, Integer] |
| 82 | 3202:9 | `Optcarrot::PPU#load_sprite` | no | no | compiler | C-tuple | undefined method `[]=` for [bool, bool, Integer] |
| 83 | 3231:7 | `Optcarrot::PPU#open_attr` | yes | no | compiler | C-lut | type mismatch: the target holds Integer, got [Integer, Array[Array[Integer]], Integer]? |
| 84 | 3231:17 | `Optcarrot::PPU#open_attr` | yes | no | compiler | C-lut | type mismatch: the target holds Array[Array[Integer]], got nil |
| 85 | 3435:21 | `Optcarrot::PPU#render_pixel` | no | no | compiler | C-andassign | `sprite` is not assigned on every path here, so it may be nil |
| 86 | 3437:36 | `Optcarrot::PPU#render_pixel` | no | no | compiler | C-andassign | `sprite` is not assigned on every path here, so it may be nil |
| 87 | 3438:38 | `Optcarrot::PPU#render_pixel` | no | no | compiler | C-andassign | `sprite` is not assigned on every path here, so it may be nil |
| 88 | 3438:21 | `Optcarrot::PPU#render_pixel` | no | no | compiler | C-andassign | `sprite` is not assigned on every path here, so it may be nil |
| 89 | 3496:7 | `Optcarrot::PPU#debug_logging` | no | yes | patch | P1 | `hclk` holds Integer; cannot assign String |
| 90 | 3497:7 | `Optcarrot::PPU#debug_logging` | no | yes | patch | P1 | `hclk_target` holds Integer; cannot assign String |
| 91 | 3503:7 | `Optcarrot::PPU#run` | yes | no | compiler | C-fiber | `@fiber` is not assigned on every path here, so it may be nil |
| 92 | 3512:57 | `Optcarrot::PPU#run` | yes | no | compiler | C-fiber | `@fiber` is not declared in `class Optcarrot::PPU` |
| 93 | 3517:53 | `Optcarrot::PPU#dispose` | yes | no | compiler | C-fiber | `@fiber` is not declared in `class Optcarrot::PPU` |
| 94 | 3517:68 | `Optcarrot::PPU#dispose` | yes | no | compiler | C-fiber | `@fiber` is not declared in `class Optcarrot::PPU` |
| 95 | 3518:7 | `Optcarrot::PPU#dispose` | yes | no | compiler | C-fiber | `@fiber` is not declared in `class Optcarrot::PPU` |
| 96 | 3522:7 | `Optcarrot::PPU#wait_frame` | yes | no | compiler | C-fiber | uninitialized constant `Fiber`; assign it in top-level code above |
| 97 | 3526:7 | `Optcarrot::PPU#wait_zero_clocks` | yes | no | compiler | C-fiber | uninitialized constant `Fiber`; assign it in top-level code above |
| 98 | 3531:7 | `Optcarrot::PPU#wait_one_clock` | yes | no | compiler | C-fiber | uninitialized constant `Fiber`; assign it in top-level code above |
| 99 | 3536:7 | `Optcarrot::PPU#wait_two_clocks` | yes | no | compiler | C-fiber | uninitialized constant `Fiber`; assign it in top-level code above |
| 100 | 3577:9 | `Optcarrot::PPU#main_loop` | yes | no | compiler | C-core | `step` for Integer does not take a block |
| 101 | 3599:9 | `Optcarrot::PPU#main_loop` | yes | no | compiler | C-core | `step` for Integer does not take a block |
| 102 | 3740:11 | `Optcarrot::PPU#main_loop` | yes | no | compiler | C-core | `step` for Integer does not take a block |
| 103 | 3818:11 | `Optcarrot::PPU#main_loop` | yes | no | compiler | C-core | `step` for Integer does not take a block |
| 104 | 2674:7 | `(class body/top)` | yes | no | compiler | C-core | undefined method `transpose` for Array[Array[Integer]] |
| 105 | 3903:7 | `Optcarrot::Palette#defacto_palette` | yes | no | compiler | C-core | `flat_map` for Array[Array[Float]] does not take a block |
| 106 | 3939:18 | `Optcarrot::Palette#nestopia_palette` | no | yes | patch | P1 | `level1` holds Float; cannot assign Integer |
| 107 | 3942:14 | `Optcarrot::Palette#nestopia_palette` | no | yes | patch | P1 | uninitialized constant `Complex`; assign it in top-level code above |
| 108 | 3954:22 | `Optcarrot::Palette#nestopia_palette` | no | yes | patch | P1 | uninitialized constant `Complex`; assign it in top-level code above |
| 109 | 4088:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 110 | 4089:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 111 | 4090:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 112 | 4091:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 113 | 4092:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 114 | 4093:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 115 | 4094:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 116 | 4095:35 | `Optcarrot::Input#event` | no | yes | patch | P1 | C4: `send` needs a Symbol literal, or a value of a type such as `:a \| :b`, got Symbol |
| 117 | 4183:7 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | `opt` holds Array[String]; cannot assign Hash[Symbol, Array[String]] |
| 118 | 4184:7 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | `opt` holds Array[String]; cannot assign Hash[Symbol, Integer \| bool \| String \| nil] |
| 119 | 4185:13 | `Optcarrot::Config#initialize` | yes | no | compiler | C-core | undefined method `merge` for Hash[Symbol, Integer \| bool \| String \| nil] |
| 120 | 4190:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 121 | 4191:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 122 | 4192:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 123 | 4193:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 124 | 4194:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 125 | 4195:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 126 | 4196:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 127 | 4197:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 128 | 4198:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 129 | 4199:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 130 | 4200:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 131 | 4201:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 132 | 4202:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 133 | 4203:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 134 | 4204:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 135 | 4205:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 136 | 4206:37 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 137 | 4211:35 | `Optcarrot::Config#initialize` | yes | yes | patch | P2-config | type mismatch: `[]` expects Integer, got Symbol |
| 138 | 4157:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and Integer |
| 139 | 4158:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and Integer |
| 140 | 4159:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and Integer |
| 141 | 4161:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and String |
| 142 | 4162:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and String |
| 143 | 4168:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and nil |
| 144 | 4169:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and String |
| 145 | 4170:29 | `(class body/top)` | yes | no | compiler | C-hash | hash values must share one type: bool and Integer |
| 146 | 4269:19 | `Optcarrot::Config::Parser#initialize` | no | no | compiler | C-core | undefined method `tr` for String |
| 147 | 4280:21 | `Optcarrot::Config::Parser#initialize` | no | no | compiler | C-core | undefined method `tr` for String |
| 148 | 4283:21 | `Optcarrot::Config::Parser#initialize` | no | no | compiler | C-core | undefined method `tr` for String |
