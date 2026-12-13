n = ARGV.size
s = n + 0x3fe
p [0x3ff, s].min + 1
p [8, n << 4].max << 2
p [3, n, 2].min, [3, n, 2].max
p [1.5, -2.0].min
p [n + 1.0, 1].max
