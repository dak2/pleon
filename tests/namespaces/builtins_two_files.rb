require_relative "require/builtins_a"
require_relative "require/builtins_b"

n = ARGV.size
p [n + 5, 3].min, [n + 5, 3].max, (n + 0xff26).to_s(16), (n + 0x77)[4..6]
p Pad.new.to_s(3), Fill.new.to_s(2)
p scan_a(n + 9), scan_b(n + 300)
