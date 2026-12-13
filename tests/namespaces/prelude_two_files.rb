require_relative "require/prelude_a"
require_relative "require/prelude_b"

n = ARGV.size
p slice_a([n + 1, 2, 3, 4]), slice_b([n + 5, 6, 7, 8]), hex_a("f" * (n + 1)), hex_b("0x1f")
